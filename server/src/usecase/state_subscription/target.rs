use crate::domain::code::ReviewBase;

use crate::domain::workflow::{ManagedWorktree, PromptKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SubscriptionTarget {
    DaemonInfo,
    Terminal(crate::domain::terminal_surface::TerminalSurfaceOwner),
    Workspaces,
    /// 全 worktree の実行木の一覧と集約状態。
    ExecutionOverview,
    NodeDetail(String, String),
    SessionTab(String),
    /// worktree の Provider の履歴。出す件数を持つ。
    /// 検索語があれば、題か最初の指示が検索語を含む履歴に絞る。
    SessionHistory(
        String,
        usize,
        Option<crate::domain::search_term::SearchTerm>,
    ),
    /// worktree の Archive 済みの Session と Workflow。
    /// 検索語があれば、Session は名前、Workflow はタイトルが検索語を含む行に絞る。
    ArchivedHistory(String, Option<crate::domain::search_term::SearchTerm>),
    Providers,
    Branches(String, Option<String>),
    /// worktree を作れるローカルのブランチ。検索語があれば、名前が検索語を含むブランチに絞る。
    AvailableBranches(String, Option<crate::domain::search_term::SearchTerm>),
    /// 新しい worktree のブランチを作る元にできるブランチと、デフォルトブランチ。
    WorktreeBases(String),
    /// Repository の open の Issue の一覧。絞り込み、開始位置、件数を持つ。
    /// 始めるときと 30 秒ごとに GitHub から取り直す。
    Issues(crate::usecase::git_host::git_host_usecase::IssueListRequest),
    /// Repository の Issue の絞り込みの選択肢。始めるときと 30 秒ごとに GitHub から取り直す。
    IssueOptions(String),
    /// worktree のブランチの PR。30 秒ごとと、変化を受けてブランチの PR の内容が不足するときに GitHub から取り直す。
    PullRequest(String),
    /// worktree のブランチから作る PR の base に選べるブランチ。
    PullRequestBases(String),
    /// worktree の Repository の、失敗した GitHub Actions の job のログ。
    CheckLog(String, crate::domain::git_host::ActionsJobId),
    NotionTasks(crate::usecase::notion::usecase::NotionTaskListRequest),
    /// Repository の Notion の設定で Labels に選んだプロパティと、その選択肢。
    NotionLabelOptions(String),
    WorkspaceState(String, String),
    RepositoryGroupState(String),
    Directory(String, String),
    /// worktree の、条件で絞り込んだファイル一覧。
    FilteredFiles(
        String,
        crate::domain::code::value_objects::file_list::FileFilter,
    ),
    FileTab(String, String, ReviewBase),
    /// worktree の Git の状態。検索語があれば、変更の一覧を、ファイル名が検索語を含む行に絞る。
    SourceControl(String, Option<crate::domain::search_term::SearchTerm>),
    FileThreads(String, String),
    /// worktree の Thread の一覧。差分の比較の基準と、解決済みでも対象の行の差分を添える Thread の ID を持つ。
    ReviewThreads(String, ReviewBase, Vec<String>),
    WorkflowExecution(String),
    WorkflowOutput(String, String),
    NodeArtifact(String),
    ReviewSessionThreads(String, crate::domain::comment::ReviewThreadFilter),
    ReviewWorktreeThreads(String, crate::domain::comment::ReviewWorktreeFilter),
    ReviewSessionThread(String, String),
    ReviewSessionThreadHistory(String, String),
    /// workflow 定義の一覧。対象の worktree を持つ。None は、worktree を対象にせず、利用者の層と builtin から読む。
    Workflows(Option<String>),
    /// worktree で起動する workflow を選ぶための、workflow の名前の一覧。対象の worktree を持つ。
    WorkflowNames(String),
    /// workflow 定義の詳細。対象の worktree と workflow の名前で指す。worktree の None は `Workflows` と同じ。
    Workflow(Option<String>, String),
    /// PromptFile の一覧。対象の worktree と種類で指す。worktree の None は `Workflows` と同じ。
    Prompts(Option<String>, PromptKind),
    /// PromptFile の詳細。対象の worktree、種類、PromptFile のパスで指す。worktree の None は `Workflows` と同じ。
    PromptFile(Option<String>, PromptKind, String),
    /// 定義と PromptFile の診断。対象の worktree を持つ。worktree の None は `Workflows` と同じ。
    Diagnostics(Option<String>),
    /// worktree のリポジトリの層の扱い。worktree を持つ。画面が、信用するかを利用者に尋ねるかを決めるのに使う。
    RepositoryLayer(String),
    /// 登録した Repository の信用。Repository の path を持つ。
    RepositoryTrust(String),
    DesktopSettings,
    NotionConfig(String),
    ProviderAvailability,
    ExternalEditor,
    ReleashBase(String),
    WorkflowConfig,
    TerminalStartupCommand,
    ProviderHookHealth,
    ProviderUsage,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WatchRequirement {
    Git(String),
    Files(String, StateChangeSource),
}

/// 定義と PromptFile の層から読む対象が、変化を受け取るために要る監視を返す。
///
/// `workflows_dir` は利用者の層のディレクトリ、`worktree` は対象の worktree である。
///
/// - 利用者の層のディレクトリを、`StateChangeSource::WorkflowDefinitions` の変化として監視する。
/// - `worktree` があれば、加えて、worktree のリポジトリの層のディレクトリ
///   （`ManagedWorktree::layer_directory_of`）を、`StateChangeSource::RepositoryLayer(worktree)` の変化として
///   監視する。`.releash/` が作られたとき、消えたとき、中のファイルが変わったとき、ブランチを切り替えて
///   ファイルが入れ替わったときに、読み直すためである。`.releash/` が無い間は、`FileWatchGateway::start_tree`
///   が最も近い既存の祖先から監視し、`.releash/` とその祖先の変化だけを知らせる。
///
/// worktree のほかのファイルの変化と、実行や Session の進み（`StateChangeSource::Worktree`）では、
/// `Workflow`、`Prompts`、`PromptFile`、`Diagnostics`、`WorkflowNames`、`RepositoryLayer` の対象を読み直さない。
/// `Workflows` の対象だけは、一覧に実行中の表示を持つので、今と同じに `StateChangeSource::Worktree` でも
/// 読み直す。
fn layer_watches(worktree: Option<&str>, workflows_dir: &str) -> Vec<WatchRequirement> {
    let mut watches = vec![WatchRequirement::Files(
        workflows_dir.into(),
        StateChangeSource::WorkflowDefinitions,
    )];
    if let Some(path) = worktree {
        watches.push(WatchRequirement::Files(
            ManagedWorktree::layer_directory_of(std::path::Path::new(path))
                .to_string_lossy()
                .into_owned(),
            StateChangeSource::RepositoryLayer(path.into()),
        ));
    }
    watches
}

impl SubscriptionTarget {
    pub fn watches(
        &self,
        repositories: &[String],
        history_paths: &[String],
        review_comments_dir: &str,
        workflows_dir: &str,
        hook_health_markers: &str,
    ) -> Vec<WatchRequirement> {
        match self {
            Self::ExecutionOverview => vec![],
            Self::Directory(path, directory) => vec![
                WatchRequirement::Git(path.clone()),
                WatchRequirement::Files(
                    std::path::Path::new(path)
                        .join(directory)
                        .to_string_lossy()
                        .into_owned(),
                    StateChangeSource::Worktree(path.clone()),
                ),
            ],
            Self::FilteredFiles(path, _) | Self::SourceControl(path, _) => vec![
                WatchRequirement::Git(path.clone()),
                WatchRequirement::Files(path.clone(), StateChangeSource::Worktree(path.clone())),
            ],
            Self::FileTab(path, file, _) => vec![
                WatchRequirement::Git(path.clone()),
                WatchRequirement::Files(
                    std::path::Path::new(path)
                        .join(file)
                        .to_string_lossy()
                        .into_owned(),
                    StateChangeSource::Worktree(path.clone()),
                ),
            ],
            Self::Workspaces => repositories
                .iter()
                .cloned()
                .map(WatchRequirement::Git)
                .collect(),
            Self::Branches(path, _)
            | Self::AvailableBranches(path, _)
            | Self::WorktreeBases(path)
            | Self::PullRequest(path)
            | Self::PullRequestBases(path)
            | Self::ReleashBase(path) => {
                vec![WatchRequirement::Git(path.clone())]
            }
            Self::SessionHistory(..) => history_paths
                .iter()
                .cloned()
                .map(|path| WatchRequirement::Files(path, StateChangeSource::ProviderHistory))
                .collect(),
            Self::ReviewThreads(path, ..) => vec![
                WatchRequirement::Git(path.clone()),
                WatchRequirement::Files(path.clone(), StateChangeSource::Worktree(path.clone())),
                WatchRequirement::Files(
                    review_comments_dir.into(),
                    StateChangeSource::ReviewComments(None),
                ),
            ],
            Self::FileThreads(..)
            | Self::ReviewSessionThreads(..)
            | Self::ReviewWorktreeThreads(..)
            | Self::ReviewSessionThread(..)
            | Self::ReviewSessionThreadHistory(..) => vec![WatchRequirement::Files(
                review_comments_dir.into(),
                StateChangeSource::ReviewComments(None),
            )],
            Self::ProviderHookHealth => vec![WatchRequirement::Files(
                hook_health_markers.to_string(),
                StateChangeSource::ProviderHookHealth,
            )],
            _ => self
                .layer_target()
                .map(|path| layer_watches(path, workflows_dir))
                .unwrap_or_default(),
        }
    }

    pub(super) fn layer_target(&self) -> Option<Option<&str>> {
        match self {
            Self::Workflows(path)
            | Self::Workflow(path, _)
            | Self::Prompts(path, _)
            | Self::PromptFile(path, ..)
            | Self::Diagnostics(path) => Some(path.as_deref()),
            Self::WorkflowNames(path) | Self::RepositoryLayer(path) => Some(Some(path)),
            _ => None,
        }
    }

    pub fn external_information(&self) -> bool {
        matches!(
            self,
            Self::Workspaces
                | Self::Issues(_)
                | Self::IssueOptions(_)
                | Self::PullRequest(_)
                | Self::NotionTasks(..)
                | Self::NotionLabelOptions(_)
        )
    }
}

#[cfg(test)]
#[path = "target_test.rs"]
mod target_tests;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StateChangeSource {
    Daemon,
    Repositories,
    Repository(Vec<String>),
    Worktree(String),
    WorkspaceList,
    /// AgentSession を使える状態にする試みの記録の変化。中身は AgentSession の ID。
    SessionOpening(String),
    WorkspaceState(String),
    RepositoryGroupState(String),
    Providers,
    /// worktree のブランチの PR を取り直した。PR の作成と Comment の投稿の後に出す。
    PullRequest(String),
    ProviderHistory,
    /// review comment の変化。`None` は worktree を特定できない外部の書き込み。
    ReviewComments(Option<String>),
    /// 定義と PromptFile の変化。利用者の層のファイルの変化と、Repository の信用の変化で出す。
    WorkflowDefinitions,
    /// worktree のリポジトリの層のファイルの変化。中身は worktree の path。
    /// その worktree を対象に、定義と PromptFile の層から読む対象だけが読み直す。
    RepositoryLayer(String),
    AppConfig,
    NotionConfig(String),
    ProviderHookHealth,
    ProviderUsage,
}

impl SubscriptionTarget {
    pub fn affected_by(&self, change: &StateChangeSource) -> bool {
        if matches!(self, Self::ExecutionOverview) {
            return matches!(
                change,
                StateChangeSource::Worktree(_) | StateChangeSource::WorkspaceList
            );
        }
        use StateChangeSource as C;
        match change {
            C::RepositoryGroupState(path) => {
                matches!(self, Self::RepositoryGroupState(p) if p == path)
            }
            C::Daemon => matches!(self, Self::DaemonInfo),
            C::Repositories => {
                matches!(self, Self::Workspaces | Self::RepositoryTrust(_))
                    || self.layer_target().flatten().is_some()
            }
            C::Repository(paths) => match self {
                Self::Workspaces => true,
                Self::Branches(p, _)
                | Self::AvailableBranches(p, _)
                | Self::WorktreeBases(p)
                | Self::PullRequest(p)
                | Self::PullRequestBases(p)
                | Self::Directory(p, _)
                | Self::FilteredFiles(p, _)
                | Self::SourceControl(p, _)
                | Self::FileTab(p, _, _)
                | Self::ReviewThreads(p, ..)
                | Self::ReleashBase(p) => paths.contains(p),
                _ => false,
            },
            C::Worktree(path) => match self {
                Self::Workspaces
                | Self::SessionTab(_)
                | Self::Workflows(_)
                | Self::WorkflowExecution(_)
                | Self::WorkflowOutput(..)
                | Self::NodeArtifact(_) => true,
                Self::Directory(p, _)
                | Self::FilteredFiles(p, _)
                | Self::SourceControl(p, _)
                | Self::FileTab(p, _, _)
                | Self::ReviewThreads(p, ..)
                | Self::NodeDetail(p, _)
                | Self::SessionHistory(p, ..)
                | Self::ArchivedHistory(p, _) => p == path,
                _ => false,
            },
            C::WorkspaceList => matches!(self, Self::Workspaces | Self::SessionTab(_)),
            C::SessionOpening(id) => matches!(self, Self::SessionTab(i) if i == id),
            C::WorkspaceState(name) => matches!(self, Self::WorkspaceState(n, _) if n == name),
            C::ProviderHistory => matches!(self, Self::SessionHistory(..)),
            C::Providers => matches!(self, Self::Providers | Self::ProviderAvailability),
            C::PullRequest(path) => matches!(self, Self::PullRequest(p) if p == path),
            C::ReviewComments(worktree) => {
                matches!(self, Self::FileThreads(path, _) if worktree.as_ref().is_none_or(|p| p == path))
                    || matches!(
                        self,
                        Self::ReviewSessionThreads(..)
                            | Self::ReviewWorktreeThreads(..)
                            | Self::ReviewSessionThread(..)
                            | Self::ReviewSessionThreadHistory(..)
                    )
                    || matches!(self, Self::ReviewThreads(name, ..) if worktree.as_ref().is_none_or(|w| w == name))
            }
            C::RepositoryLayer(path) => self.layer_target() == Some(Some(path)),
            C::WorkflowDefinitions => {
                self.layer_target().is_some() || matches!(self, Self::RepositoryTrust(_))
            }
            C::NotionConfig(path) => match self {
                Self::NotionTasks(request) => request.path == *path,
                Self::NotionLabelOptions(p) => p == path,
                _ => false,
            },
            C::AppConfig => matches!(
                self,
                Self::DesktopSettings
                    | Self::NotionConfig(_)
                    | Self::ExternalEditor
                    | Self::WorkflowConfig
                    | Self::TerminalStartupCommand
            ),
            C::ProviderUsage => matches!(self, Self::ProviderUsage),
            C::ProviderHookHealth => matches!(self, Self::ProviderHookHealth),
        }
    }
}
