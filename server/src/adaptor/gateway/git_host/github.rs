use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

use crate::domain::git_host::{
    ActionsJobId, Checks, GitHostError, GitHostProvider, IssueCriteria, IssueInfo, IssueLabel,
    IssueOptions, IssuePage, IssueState, Milestone, NewPullRequest, PrAuthor, PrCommentText,
    PrConversation, PrInfo, PrState, PrStatus, PullRequest,
};

use super::discovery::is_github_repository;

pub const GH_TIMEOUT: Duration = Duration::from_secs(10);

pub struct GitHubGitHostGateway {
    runner: Arc<dyn GhCommandRunner>,
}

impl GitHubGitHostGateway {
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_runner(runner: Arc<dyn GhCommandRunner>) -> Self {
        Self { runner }
    }
}

impl Default for GitHubGitHostGateway {
    fn default() -> Self {
        Self {
            runner: Arc::new(SystemGhCommandRunner::default()),
        }
    }
}

#[async_trait::async_trait]
pub trait GhCommandRunner: Send + Sync {
    async fn output(&self, args: &[&str], repo_path: &str) -> GhCommandOutput {
        self.output_with_timeout(args, repo_path, GH_TIMEOUT).await
    }
    async fn output_with_timeout(
        &self,
        args: &[&str],
        repo_path: &str,
        timeout: Duration,
    ) -> GhCommandOutput;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GhCommandOutput {
    Success(String),
    SpawnFailed(String),
    NonZero { status: String, stderr: String },
    Timeout,
    Stopped(crate::common::operation_context::OperationStopped),
    InvalidUtf8,
}

#[derive(Default)]
pub struct SystemGhCommandRunner {
    #[cfg(any(test, feature = "test-support"))]
    program: Option<std::path::PathBuf>,
}

#[async_trait::async_trait]
impl GhCommandRunner for SystemGhCommandRunner {
    async fn output_with_timeout(
        &self,
        args: &[&str],
        repo_path: &str,
        timeout: Duration,
    ) -> GhCommandOutput {
        let program = std::path::Path::new("gh");
        #[cfg(any(test, feature = "test-support"))]
        let program = self.program.as_deref().unwrap_or(program);
        let mut command = tokio::process::Command::new(program);
        command.args(args).current_dir(repo_path);
        match crate::common::operation_context::timeout(timeout, async {
            crate::infrastructure::process::output::output(command, Vec::new()).await
        })
        .await
        {
            Ok(Ok(output))
                if output.status.success()
                    || (args.starts_with(&["pr", "checks"])
                        && matches!(output.status.code(), Some(1 | 8))
                        && serde_json::from_slice::<Vec<serde_json::Value>>(&output.stdout)
                            .is_ok()) =>
            {
                String::from_utf8(output.stdout)
                    .map(GhCommandOutput::Success)
                    .unwrap_or(GhCommandOutput::InvalidUtf8)
            }
            Ok(Ok(output))
                if args.starts_with(&["pr", "checks"])
                    && output.status.code() == Some(1)
                    && output.stdout.is_empty()
                    && String::from_utf8_lossy(&output.stderr)
                        .trim_end()
                        .strip_prefix("no checks reported on the '")
                        .and_then(|branch| branch.strip_suffix("' branch"))
                        .is_some() =>
            {
                GhCommandOutput::Success("[]".into())
            }
            Ok(Ok(output)) => GhCommandOutput::NonZero {
                status: output.status.to_string(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Ok(Err(crate::infrastructure::process::output::ProcessError::Stopped(
                crate::common::operation_context::OperationStopped::Expired,
            )))
            | Err(crate::common::operation_context::OperationStopped::Expired) => {
                GhCommandOutput::Timeout
            }
            Ok(Err(crate::infrastructure::process::output::ProcessError::Stopped(error)))
            | Err(error) => GhCommandOutput::Stopped(error),
            Ok(Err(crate::infrastructure::process::output::ProcessError::Io(error))) => {
                GhCommandOutput::SpawnFailed(error.to_string())
            }
        }
    }
}

#[async_trait::async_trait]

impl GitHostProvider for GitHubGitHostGateway {
    async fn fetch_pr_status(&self, repo_path: &str) -> Result<PrStatus, GitHostError> {
        if !is_github_repository(repo_path).map_err(GitHostError::from)? {
            return Ok(PrStatus::default());
        }

        self.fetch_github_prs(repo_path).await
    }

    async fn list_open_issues(
        &self,
        repo_path: &str,
        criteria: &IssueCriteria,
        count: std::num::NonZeroUsize,
    ) -> Result<IssuePage, GitHostError> {
        if !is_github_repository(repo_path)? {
            return Ok(IssuePage::default());
        }
        if criteria.title.is_some() || !criteria.labels.is_empty() || criteria.milestone.is_some() {
            return self.search_issues(repo_path, criteria, count.get()).await;
        }
        let mut cursor = criteria.cursor.clone();
        let mut issues = Vec::new();
        loop {
            let size = (count.get() - issues.len()).min(100);
            let output =
                run_gh_issue_list(self.runner.as_ref(), repo_path, size, cursor.as_deref()).await?;
            let page = parse_gh_issue_list_output(&output)?;
            if page.has_more
                && (page.issues.is_empty()
                    || page.cursor.as_deref().is_none_or(str::is_empty)
                    || page.cursor == cursor)
            {
                return Err(GitHostError::External(
                    "GitHub issue cursor is missing or repeated".into(),
                ));
            }
            issues.extend(page.issues.into_iter().map(IssueInfo::from));
            if !page.has_more || issues.len() >= count.get() {
                return Ok(IssuePage {
                    issues,
                    has_more: page.has_more,
                    next_cursor: page.cursor.filter(|_| page.has_more),
                });
            }
            cursor = page.cursor;
        }
    }

    async fn fetch_issue(
        &self,
        repo_path: &str,
        number: u64,
    ) -> Result<Option<IssueInfo>, GitHostError> {
        if !is_github_repository(repo_path)? {
            return Ok(None);
        }
        let repository = "repos/{owner}/{repo}";
        let endpoint = format!("{repository}/issues/{number}");
        let args = ["api", &endpoint, "--hostname", "github.com"];
        let result = gh_output(self.runner.output(&args, repo_path)).await?;
        if matches!(&result, GhCommandOutput::NonZero { stderr, .. } if stderr.contains("(HTTP 404)") || stderr.contains("(HTTP 410)"))
        {
            return Ok(None);
        }
        let issue: GhIssueInfo =
            super::pull_request::decode(&gh_stdout(result, &args, repo_path)?)?;
        if issue.pull_request.is_some() || issue.number != number {
            return Ok(None);
        }
        #[derive(Deserialize)]
        struct Repository {
            url: String,
        }
        let output = run_gh_with_timeout(
            self.runner.as_ref(),
            &["api", repository, "--hostname", "github.com"],
            repo_path,
        )
        .await?;
        let current: Repository = super::pull_request::decode(&output)?;
        if !issue
            .url
            .eq_ignore_ascii_case(&format!("{}/issues/{number}", current.url))
        {
            return Ok(None);
        }
        Ok(Some(issue.into()))
    }

    async fn fetch_issue_options(&self, repo_path: &str) -> Result<IssueOptions, GitHostError> {
        if !is_github_repository(repo_path)? {
            return Ok(IssueOptions::new(vec![], vec![]));
        }
        let labels = self
            .fetch_pages::<GhIssueLabel>(repo_path, "repos/{owner}/{repo}/labels?per_page=100")
            .await?;
        let milestones = self
            .fetch_pages::<GhMilestone>(
                repo_path,
                "repos/{owner}/{repo}/milestones?state=open&per_page=100",
            )
            .await?;
        Ok(IssueOptions::new(
            labels.into_iter().map(|label| label.name).collect(),
            milestones
                .into_iter()
                .map(|milestone| milestone.title)
                .collect(),
        ))
    }

    async fn fetch_pull_request(
        &self,
        repo_path: &str,
        number: u64,
    ) -> Result<PullRequest, GitHostError> {
        use super::pull_request::{decode, Comment, Detail, GhCheck, Review};
        let number = number.to_string();
        let detail: Detail = decode(
            &run_gh_with_timeout(
                self.runner.as_ref(),
                &[
                    "pr",
                    "view",
                    &number,
                    "--json",
                    "number,url,state,isDraft,title,body",
                ],
                repo_path,
            )
            .await?,
        )?;
        let checks: Vec<GhCheck> = decode(
            &run_gh_with_timeout(
                self.runner.as_ref(),
                &[
                    "pr",
                    "checks",
                    &number,
                    "--json",
                    "name,bucket,startedAt,completedAt,link",
                ],
                repo_path,
            )
            .await?,
        )?;
        let comments = self
            .fetch_pages::<Comment>(
                repo_path,
                &format!("repos/{{owner}}/{{repo}}/issues/{number}/comments"),
            )
            .await?
            .into_iter()
            .map(Comment::into_comment)
            .collect::<Result<_, _>>()?;
        let reviews = self
            .fetch_pages::<Review>(
                repo_path,
                &format!("repos/{{owner}}/{{repo}}/pulls/{number}/reviews"),
            )
            .await?
            .into_iter()
            .map(Review::into_comment)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect();
        Ok(PullRequest {
            info: detail.info()?,
            title: detail.title,
            body: detail.body,
            checks: Checks::new(
                checks
                    .into_iter()
                    .map(GhCheck::into_check)
                    .collect::<Result<_, _>>()?,
            ),
            conversation: PrConversation::new(comments, reviews),
        })
    }

    async fn create_pull_request(
        &self,
        repo_path: &str,
        head: &str,
        new: &NewPullRequest,
    ) -> Result<(), GitHostError> {
        let mut args = vec![
            "pr",
            "create",
            "--head",
            head,
            "--base",
            new.base(),
            "--title",
            new.title(),
            "--body",
            new.body(),
        ];
        if new.draft() {
            args.push("--draft");
        }
        run_gh_with_timeout(self.runner.as_ref(), &args, repo_path)
            .await
            .map(|_| ())
    }

    async fn post_pull_request_comment(
        &self,
        repo_path: &str,
        number: u64,
        text: &PrCommentText,
    ) -> Result<(), GitHostError> {
        run_gh_with_timeout(
            self.runner.as_ref(),
            &[
                "pr",
                "comment",
                &number.to_string(),
                "--body",
                text.as_str(),
            ],
            repo_path,
        )
        .await
        .map(|_| ())
    }

    async fn fetch_check_log(
        &self,
        repo_path: &str,
        job: ActionsJobId,
    ) -> Result<String, GitHostError> {
        run_gh_with_timeout(
            self.runner.as_ref(),
            &["run", "view", "--job", &job.0.to_string(), "--log"],
            repo_path,
        )
        .await
    }
}

impl GitHubGitHostGateway {
    async fn search_issues(
        &self,
        repo_path: &str,
        criteria: &IssueCriteria,
        count: usize,
    ) -> Result<IssuePage, GitHostError> {
        let query = issue_query(criteria);
        let mut issues = Vec::new();
        let mut position = SearchPosition::parse(criteria.cursor.as_deref())?;
        let mut seen = std::collections::HashSet::new();
        loop {
            let page = position.page;
            let search = match &position.boundary {
                Some(date) => format!("{query} created:<={date}"),
                None => query.clone(),
            };
            let encoded =
                url::form_urlencoded::byte_serialize(search.as_bytes()).collect::<String>();
            let endpoint = format!("search/issues?q=repo:{{owner}}/{{repo}}+{encoded}&sort=created&order=desc&per_page=100&page={page}");
            let output = run_gh_with_timeout(
                self.runner.as_ref(),
                &["api", &endpoint, "--hostname", "github.com"],
                repo_path,
            )
            .await?;
            let result: IssueSearch = super::pull_request::decode(&output)?;
            if result.incomplete_results {
                return Err(GitHostError::External(
                    "GitHub issue search is incomplete".into(),
                ));
            }
            let more_pages = page * 100 < result.total_count;
            if result.items.is_empty() && more_pages {
                return Err(GitHostError::External(
                    "GitHub issue search returned an empty page".into(),
                ));
            }
            for item in result.items.into_iter().skip(position.skip) {
                if !seen.insert(item.number) || position.excluded.contains(&item.number) {
                    position.skip += 1;
                    continue;
                }
                if issues.len() == count {
                    return Ok(IssuePage {
                        issues,
                        has_more: true,
                        next_cursor: Some(position.encode()?),
                    });
                }
                position.skip += 1;
                if position.last.as_deref() != Some(&item.created_at) {
                    position.last = Some(item.created_at.clone());
                    position.same_second.clear();
                }
                position.same_second.push(item.number);
                issues.push(IssueInfo::from(item));
            }
            if !more_pages {
                return Ok(IssuePage {
                    issues,
                    has_more: false,
                    next_cursor: None,
                });
            }
            position.advance()?;
            if issues.len() == count {
                return Ok(IssuePage {
                    issues,
                    has_more: true,
                    next_cursor: Some(position.encode()?),
                });
            }
        }
    }

    async fn fetch_pages<T: serde::de::DeserializeOwned>(
        &self,
        repo_path: &str,
        endpoint: &str,
    ) -> Result<Vec<T>, GitHostError> {
        let pages: Vec<Vec<T>> = super::pull_request::decode(
            &run_gh_with_timeout(
                self.runner.as_ref(),
                &["api", endpoint, "--paginate", "--slurp"],
                repo_path,
            )
            .await?,
        )?;
        Ok(pages.into_iter().flatten().collect())
    }

    async fn fetch_github_prs(&self, repo_path: &str) -> Result<PrStatus, GitHostError> {
        let open_prs = detect_prs(self.runner.as_ref(), repo_path, "open", PrState::Open).await?;
        let merged = detect_prs(self.runner.as_ref(), repo_path, "merged", PrState::Merged).await?;
        let closed = detect_prs(self.runner.as_ref(), repo_path, "closed", PrState::Closed).await?;
        let completed_prs = merged.into_iter().chain(closed).collect();
        Ok(PrStatus {
            open_prs,
            completed_prs,
        })
    }
}

async fn detect_prs(
    runner: &dyn GhCommandRunner,
    repo_path: &str,
    state: &str,
    pr_state: PrState,
) -> Result<Vec<(String, PrInfo)>, GitHostError> {
    let output = run_gh_with_timeout(
        runner,
        &[
            "pr",
            "list",
            "--state",
            state,
            "--json",
            "headRefName,number,url,isDraft",
            "--limit",
            "100",
        ],
        repo_path,
    )
    .await?;
    parse_gh_pr_list_output(&output, pr_state)
}

#[derive(Debug, Deserialize)]
struct GraphIssuePage {
    has_more: bool,
    cursor: Option<String>,
    issues: Vec<GhIssueInfo>,
}

async fn run_gh_issue_list(
    runner: &dyn GhCommandRunner,
    repo_path: &str,
    size: usize,
    cursor: Option<&str>,
) -> Result<String, GitHostError> {
    let size = format!("size={size}");
    let after = cursor.map(|value| format!("after={value}"));
    let mut args = vec![
        "api", "graphql", "--hostname", "github.com",
        "-F", "owner={owner}", "-F", "name={repo}", "-F", &size,
        "-f", "query=query($owner:String!,$name:String!,$size:Int!,$after:String){repository(owner:$owner,name:$name){issues(first:$size,after:$after,states:[OPEN],orderBy:{field:CREATED_AT,direction:DESC}){pageInfo{hasNextPage endCursor} nodes{number title state url author{login} createdAt updatedAt labels(first:100){nodes{name color}} assignees(first:100){nodes{login}} body milestone{title}}}}}",
        "--jq", ".data.repository.issues | {has_more:.pageInfo.hasNextPage,cursor:.pageInfo.endCursor,issues:[.nodes[] | .labels = .labels.nodes | .assignees = .assignees.nodes]}",
    ];
    if let Some(after) = &after {
        args.extend(["-f", after.as_str()]);
    }
    run_gh_with_timeout(runner, &args, repo_path).await
}

async fn run_gh_with_timeout(
    runner: &dyn GhCommandRunner,
    args: &[&str],
    repo_path: &str,
) -> Result<String, GitHostError> {
    gh_stdout(
        gh_output(runner.output(args, repo_path)).await?,
        args,
        repo_path,
    )
}

async fn gh_output(
    operation: impl std::future::Future<Output = GhCommandOutput>,
) -> Result<GhCommandOutput, GitHostError> {
    crate::common::operation_context::wait(&crate::common::operation_context::current(), operation)
        .await
        .map_err(GitHostError::from)
}

fn gh_stdout(
    output: GhCommandOutput,
    args: &[&str],
    repo_path: &str,
) -> Result<String, GitHostError> {
    let result = match output {
        GhCommandOutput::Success(stdout) => return Ok(stdout),
        GhCommandOutput::Stopped(error) => return Err(GitHostError::from(error)),
        GhCommandOutput::Timeout => {
            return Err(GitHostError::Technical(
                crate::common::operation_context::OperationStopped::Expired.into(),
            ))
        }
        GhCommandOutput::SpawnFailed(error) => format!("gh spawn failed: {error}"),
        GhCommandOutput::NonZero { status, stderr } => {
            format!(
                "gh exit {status} for `gh {}` in {repo_path}: {stderr}",
                args.join(" ")
            )
        }
        GhCommandOutput::InvalidUtf8 => {
            format!("gh output is not UTF-8 for `gh {}`", args.join(" "))
        }
    };
    Err(GitHostError::External(result))
}

fn parse_gh_pr_items(json_str: &str) -> Result<Vec<serde_json::Value>, GitHostError> {
    serde_json::from_str(json_str)
        .map_err(|error| GitHostError::External(format!("gh pr list output is invalid: {error}")))
}

fn parse_gh_pr_list_output(
    json_str: &str,
    state: PrState,
) -> Result<Vec<(String, PrInfo)>, GitHostError> {
    let mut map = Vec::new();
    for item in parse_gh_pr_items(json_str)? {
        let head_ref = item.get("headRefName").and_then(|v| v.as_str());
        let number = item.get("number").and_then(|v| v.as_u64());
        let url = item.get("url").and_then(|v| v.as_str());
        if let (Some(branch), Some(num), Some(u)) = (head_ref, number, url) {
            map.push((
                branch.to_string(),
                PrInfo {
                    number: num,
                    url: u.to_string(),
                    state,
                    draft: item
                        .get("isDraft")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                },
            ));
        }
    }
    Ok(map)
}

fn parse_gh_issue_list_output(json_str: &str) -> Result<GraphIssuePage, GitHostError> {
    serde_json::from_str(json_str).map_err(|error| {
        GitHostError::External(format!(
            "gh issue list output is invalid (stdout_bytes={}): {error}",
            json_str.len()
        ))
    })
}

#[derive(Debug, Deserialize)]
struct GhPrAuthor {
    login: String,
}

impl From<GhPrAuthor> for PrAuthor {
    fn from(author: GhPrAuthor) -> Self {
        Self {
            login: author.login,
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhMilestone {
    title: String,
}

impl From<GhMilestone> for Milestone {
    fn from(milestone: GhMilestone) -> Self {
        Self {
            title: milestone.title,
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhIssueLabel {
    name: String,
    color: String,
}

impl From<GhIssueLabel> for IssueLabel {
    fn from(label: GhIssueLabel) -> Self {
        Self {
            name: label.name,
            color: label.color,
        }
    }
}

fn issue_query(criteria: &IssueCriteria) -> String {
    fn quoted(value: &str) -> String {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
    let mut terms = vec!["is:issue is:open".to_owned()];
    if let Some(title) = &criteria.title {
        terms.push(format!("{} in:title", quoted(title.as_str())));
    }
    for label in &criteria.labels {
        terms.push(format!("label:{}", quoted(label)));
    }
    if let Some(name) = &criteria.milestone {
        terms.push(format!("milestone:{}", quoted(name)));
    }
    terms.join(" ")
}

#[derive(serde::Serialize, Deserialize, Default)]
struct SearchPosition {
    page: usize,
    skip: usize,
    boundary: Option<String>,
    excluded: Vec<u64>,
    last: Option<String>,
    same_second: Vec<u64>,
}

impl SearchPosition {
    fn parse(cursor: Option<&str>) -> Result<Self, GitHostError> {
        let Some(cursor) = cursor else {
            return Ok(Self {
                page: 1,
                ..Self::default()
            });
        };
        let position: Self = super::pull_request::decode(cursor)?;
        if !(1..=10).contains(&position.page)
            || position.skip >= 100
            || position.excluded.len() > 1000
            || position.same_second.len() > 1000
            || [position.boundary.as_ref(), position.last.as_ref()]
                .into_iter()
                .flatten()
                .any(|date| {
                    time::OffsetDateTime::parse(
                        date,
                        &time::format_description::well_known::Rfc3339,
                    )
                    .is_err()
                })
        {
            return Err(GitHostError::External(
                "Invalid GitHub search cursor".into(),
            ));
        }
        Ok(position)
    }

    fn encode(&self) -> Result<String, GitHostError> {
        serde_json::to_string(self).map_err(|error| GitHostError::External(error.to_string()))
    }

    fn advance(&mut self) -> Result<(), GitHostError> {
        self.skip = 0;
        if self.page < 10 {
            self.page += 1;
        } else {
            // 検索の上限は 1,000 件。同じ秒に作られた未表示の Issue も次の検索に含める。
            if self.boundary == self.last {
                return Err(GitHostError::External(
                    "GitHub issue search cannot advance past the creation time".into(),
                ));
            }
            self.boundary.clone_from(&self.last);
            self.excluded = std::mem::take(&mut self.same_second);
            self.page = 1;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct IssueSearch {
    total_count: usize,
    incomplete_results: bool,
    items: Vec<GhIssueInfo>,
}

#[derive(Debug, Deserialize)]
enum GhIssueState {
    #[serde(rename = "OPEN", alias = "open")]
    Open,
    #[serde(rename = "CLOSED", alias = "closed")]
    Closed,
}

#[derive(Debug, Deserialize)]
struct GhIssueInfo {
    number: u64,
    title: String,
    state: GhIssueState,
    url: String,
    html_url: Option<String>,
    pull_request: Option<serde::de::IgnoredAny>,
    #[serde(alias = "user")]
    author: Option<GhPrAuthor>,
    #[serde(alias = "createdAt")]
    created_at: String,
    #[serde(alias = "updatedAt")]
    updated_at: String,
    #[serde(default)]
    labels: Vec<GhIssueLabel>,
    #[serde(default)]
    assignees: Vec<GhPrAuthor>,
    body: Option<String>,
    #[serde(default)]
    milestone: Option<GhMilestone>,
}

impl From<GhIssueInfo> for IssueInfo {
    fn from(issue: GhIssueInfo) -> Self {
        Self {
            number: issue.number,
            title: issue.title,
            state: match issue.state {
                GhIssueState::Open => IssueState::Open,
                GhIssueState::Closed => IssueState::Closed,
            },
            url: issue.html_url.unwrap_or(issue.url),
            author: issue.author.map(Into::into).unwrap_or_else(|| PrAuthor {
                login: "ghost".into(),
            }),
            created_at: issue.created_at,
            updated_at: issue.updated_at,
            labels: issue.labels.into_iter().map(Into::into).collect(),
            assignees: issue.assignees.into_iter().map(Into::into).collect(),
            body: issue.body.unwrap_or_default(),
            milestone: issue.milestone.map(Into::into),
        }
    }
}

#[cfg(test)]
#[path = "github_test.rs"]
mod github_tests;

#[cfg(feature = "test-support")]
impl SystemGhCommandRunner {
    pub fn test_new(program: Option<std::path::PathBuf>) -> Self {
        Self { program }
    }
}
