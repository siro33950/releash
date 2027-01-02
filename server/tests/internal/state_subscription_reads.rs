use crate::usecase_workflow_execution_progress_test_helpers::archive_fixture;
use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::platform::{
    ActionsJobId, NewPullRequest, PrCommentText, PullRequest,
};
use releashd::test_support::integration::sessions::test_sessions;
use releashd::test_support::integration::sessions::MemoryHookHealthRepository as MemoryHookHealth;
use releashd::test_support::integration::subscriptions::SubscriptionTarget as T;
use releashd::test_support::integration::workflow::WorkflowDiagnosticsTarget;

use releashd::test_support::integration::subscriptions::Event;

use releashd::test_support::integration::workflow::PassthroughManagedWorktreeGateway;

use releashd::test_support::integration::repository::FsWorktreePathNormalizer;

use releashd::test_support::integration::repository::NotifyRepositoryStateWatcher;

use releashd::test_support::integration::platform::{
    IssueCriteria, IssueOptions, IssuePage, IssueState,
};
use releashd::test_support::integration::repository::DefaultRepositoryScanner;
use releashd::test_support::integration::repository::RepoPathsGateway;
use releashd::test_support::integration::settings::AppConfig;
use releashd::test_support::integration::settings::ReleashConfig;

use releashd::test_support::integration::platform::CacheTtl;
use releashd::test_support::integration::platform::GitHostError;
use releashd::test_support::integration::platform::GitHostProvider;
use releashd::test_support::integration::platform::IssueInfo;
use releashd::test_support::integration::platform::PrStatus;
use releashd::test_support::integration::repository::RepositoryStateRepositoryGateway;
use releashd::test_support::integration::workflow::prompt_PromptKind as PromptKind;
use std::sync::Arc;
async fn start_read(
    usecase: &releashd::test_support::integration::subscriptions::StateSubscriptionUsecase,
    client: &str,
    target: &str,
) -> Result<(), releashd::test_support::integration::subscriptions::StateReadError> {
    let target =
        releashd::test_support::integration::subscriptions::SubscriptionTarget::parse(target)
            .map_err(
                releashd::test_support::integration::subscriptions::StateReadError::from_error,
            )?;
    usecase
        .deps()
        .start_subscription(client, &target, &format!("{client}:{target}"))
        .await
}
use futures_util::StreamExt;
use parking_lot::Mutex;
use releashd::test_support::integration::platform::AgentSessionProviderDto;
use releashd::test_support::integration::platform::GitHostUsecase;
use releashd::test_support::integration::platform::RepoPathsUsecase;
use releashd::test_support::integration::platform::RepositoryStateService;
use releashd::test_support::integration::platform::StateSubscriptionReads;
use releashd::test_support::integration::sessions::AgentSessionAvailability;
use releashd::test_support::integration::sessions::AgentSessionGarbageCollectionOutcome;
use releashd::test_support::integration::sessions::AgentSessionGarbageCollectionPort;
use releashd::test_support::integration::sessions::AgentSessionHistoryCandidateDto;
use releashd::test_support::integration::sessions::AgentSessionHistoryPageDto;
use releashd::test_support::integration::sessions::AgentSessionHistoryQueryError;
use releashd::test_support::integration::sessions::AgentSessionHistoryQueryService;
use releashd::test_support::integration::sessions::AgentSessionHistoryReadUsecase;
use releashd::test_support::integration::sessions::AgentSessionHistoryRequest;
use releashd::test_support::integration::sessions::AgentSessionItemDto;
use releashd::test_support::integration::sessions::AgentSessionLifecycleDto;
use releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError;
use releashd::test_support::integration::sessions::AgentSessionOperationsDto;
use releashd::test_support::integration::sessions::AgentSessionQueryError;
use releashd::test_support::integration::sessions::AgentSessionQueryService;
use releashd::test_support::integration::sessions::AgentSessionReadUsecase;
use releashd::test_support::integration::sessions::AgentSessionTreeLocationDto;
use releashd::test_support::integration::sessions::ProviderAvailabilityUsecase;
use releashd::test_support::integration::subscriptions::StateSubscriptionEvent;
use releashd::test_support::integration::subscriptions::StateSubscriptionRead;
use releashd::test_support::integration::subscriptions::StateSubscriptionUsecase;
use releashd::test_support::integration::subscriptions::StateValue;
use releashd::test_support::integration::subscriptions::SubscriptionTarget;
use releashd::test_support::integration::subscriptions::WorkspaceStateReads;
use releashd::test_support::integration::workspace::WorkspaceListUsecase;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

#[derive(Default)]
struct Sessions {
    item: Mutex<Option<AgentSessionItemDto>>,
    calls: Mutex<Vec<String>>,
}
#[async_trait::async_trait]
impl AgentSessionQueryService for Sessions {
    async fn get(&self, id: &str) -> Result<Option<AgentSessionItemDto>, AgentSessionQueryError> {
        self.calls.lock().push(id.into());
        Ok(self
            .item
            .lock()
            .as_ref()
            .filter(|item| item.id == id)
            .cloned())
    }
}
#[async_trait::async_trait]
impl AgentSessionGarbageCollectionPort for Sessions {
    async fn terminal_availability(
        &self,
        _: &str,
    ) -> Result<
        (
            releashd::test_support::integration::sessions::ManagedPtyPresence,
            AgentSessionAvailability,
        ),
        AgentSessionLifecycleUsecaseError,
    > {
        let item = self.item.lock();
        let Some(item) = item.as_ref() else {
            return Err(AgentSessionLifecycleUsecaseError::NotFound);
        };
        let availability = if item.lifecycle == AgentSessionLifecycleDto::Archived {
            AgentSessionAvailability::Archived
        } else {
            AgentSessionAvailability::Open
        };
        Ok((
            releashd::test_support::integration::sessions::ManagedPtyPresence::Live,
            availability,
        ))
    }
    async fn reconcile_garbage_collection(
        &self,
        _: &str,
        _: &str,
    ) -> Result<AgentSessionGarbageCollectionOutcome, AgentSessionLifecycleUsecaseError> {
        Ok(AgentSessionGarbageCollectionOutcome::Retained)
    }
}
#[async_trait::async_trait]
impl AgentSessionHistoryQueryService for Sessions {
    async fn list(
        &self,
        request: AgentSessionHistoryRequest,
    ) -> Result<AgentSessionHistoryPageDto, AgentSessionHistoryQueryError> {
        self.calls.lock().push(format!(
            "{}:{}",
            request.worktree_path, request.visible_count
        ));
        Ok(AgentSessionHistoryPageDto {
            items: vec![AgentSessionHistoryCandidateDto {
                provider: AgentSessionProviderDto::Codex,
                provider_session_id: "history-session".into(),
                label: "history".into(),
                updated_at_ms: 10,
            }],
            has_more: true,
        })
    }
}

#[derive(Default)]
struct Issues {
    calls: AtomicUsize,
    own_runtime: AtomicBool,
    pull_request: Mutex<Option<PullRequest>>,
    pull_request_calls: Mutex<Vec<u64>>,
    pr_status: Mutex<Option<PrStatus>>,
    detail_gate: Mutex<Option<Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>,
    log_calls: Mutex<Vec<(String, ActionsJobId)>>,
}
#[async_trait::async_trait]
impl GitHostProvider for Issues {
    async fn fetch_pull_request(&self, _: &str, number: u64) -> Result<PullRequest, GitHostError> {
        self.pull_request_calls.lock().push(number);
        let gate = self.detail_gate.lock().clone();
        if let Some(gate) = gate {
            gate.0.notify_one();
            gate.1.notified().await;
        }
        Ok(self.pull_request.lock().clone().unwrap())
    }
    async fn create_pull_request(
        &self,
        _: &str,
        _: &str,
        _: &NewPullRequest,
    ) -> Result<(), GitHostError> {
        panic!("unused")
    }
    async fn post_pull_request_comment(
        &self,
        _: &str,
        _: u64,
        _: &PrCommentText,
    ) -> Result<(), GitHostError> {
        panic!("unused")
    }
    async fn fetch_check_log(&self, path: &str, job: ActionsJobId) -> Result<String, GitHostError> {
        self.log_calls.lock().push((path.into(), job));
        Ok("job output".into())
    }

    async fn fetch_pr_status(&self, _: &str) -> Result<PrStatus, GitHostError> {
        if let Some(status) = self.pr_status.lock().clone() {
            return Ok(status);
        }
        Ok(PrStatus {
            open_prs: self
                .pull_request
                .lock()
                .as_ref()
                .map(|pr| ("main".into(), pr.info.clone()))
                .into_iter()
                .collect(),
            completed_prs: vec![],
        })
    }
    async fn fetch_issue_options(&self, _: &str) -> Result<IssueOptions, GitHostError> {
        Ok(IssueOptions::new(vec!["bug".into()], vec![]))
    }
    async fn fetch_issue(&self, _: &str, _: u64) -> Result<Option<IssueInfo>, GitHostError> {
        panic!("unused")
    }
    async fn list_open_issues(
        &self,
        _: &str,
        _: &IssueCriteria,
        _: std::num::NonZeroUsize,
    ) -> Result<IssuePage, GitHostError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.own_runtime.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        Ok(IssuePage {
            next_cursor: None,
            issues: vec![issue(1)],
            has_more: false,
        })
    }
}
fn issue(number: u64) -> IssueInfo {
    IssueInfo {
        number,
        title: "issue".into(),
        state: IssueState::Open,
        url: "https://example.test/issue".into(),
        author: releashd::test_support::integration::platform::PrAuthor {
            login: "author".into(),
        },
        created_at: String::new(),
        updated_at: String::new(),
        labels: vec![],
        assignees: vec![],
        body: String::new(),
        milestone: None,
    }
}

struct NoHookHealthFailures;
#[async_trait::async_trait]
impl releashd::test_support::integration::providers::ProviderHookHealthFailureQuery
    for NoHookHealthFailures
{
    async fn list(
        &self,
        _: usize,
    ) -> Result<
        Vec<
            Result<
                releashd::test_support::integration::providers::ProviderHookHealthFailureObservation,
                releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError,
            >,
        >,
        releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError,
    >{
        Ok(vec![])
    }
}

pub(crate) struct Fixture {
    pub(crate) reads: WorkspaceStateReads,
    pub(crate) repository_state: Arc<RepositoryStateService>,
    pub(crate) subscriptions: StateSubscriptionUsecase,
    pub(crate) config: Arc<AppConfig>,
    pub(crate) path: String,
    issues: Arc<Issues>,
    sessions: Arc<Sessions>,
    _directory: tempfile::TempDir,
}
impl Fixture {
    pub(crate) fn new() -> Self {
        Self::with_git_host(None)
    }

    fn with_git_host(provider: Option<Arc<dyn GitHostProvider>>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("repo").to_str().unwrap().to_string();
        let git = git2::Repository::init(&path).unwrap();
        crate::test_support_git::create_initial_commit(&git);
        let commit = git.head().unwrap().peel_to_commit().unwrap();
        git.branch("feature", &commit, false).unwrap();
        let subscriptions = StateSubscriptionUsecase::new(
            vec![path.clone()],
            releashd::test_support::integration::subscriptions::read_driver(),
        );
        let publisher = subscriptions.clone();
        let repository = Arc::new(
            releashd::test_support::integration::platform::build_repository_usecase()
                .with_state_publisher(publisher.clone()),
        );
        let config_mutation = Arc::new(parking_lot::Mutex::new(()));
        let config = Arc::new(AppConfig::new(
            ReleashConfig::default(),
            root.join("config.toml"),
        ));
        let repo_paths_gateway = Arc::new(RepoPathsGateway::new(
            Arc::new(parking_lot::RwLock::new(vec![path.clone()])),
            config.clone(),
        ));
        let repositories = Arc::new(RepoPathsUsecase::new(
            repo_paths_gateway.clone(),
            repo_paths_gateway,
            publisher.clone(),
            config_mutation.clone(),
        ));
        let repository_config = Arc::new(
            releashd::test_support::integration::settings::RepositoryConfigUsecase::new(
                config.clone(),
                Arc::new(
                    releashd::test_support::integration::repository::GitGateway::new(
                        config.clone(),
                    ),
                ),
                config_mutation.clone(),
            )
            .with_state_publisher(publisher.clone()),
        );
        let repository_state = Arc::new(RepositoryStateService::new(
            Arc::new(RepositoryStateRepositoryGateway::new(repository.clone())),
            Arc::new(DefaultRepositoryScanner::new(
                repository.clone(),
                repository_config.clone(),
            )),
            publisher.clone(),
            Arc::new(NotifyRepositoryStateWatcher::new(repository.clone())),
            Arc::new(
                releashd::test_support::integration::platform::RepositoryScanWorkerRuntime::new(),
            ),
            Arc::new(FsWorktreePathNormalizer),
            releashd::test_support::integration::platform::start(
                releashd::test_support::integration::platform::test_retrying(),
                Arc::new(
                    releashd::test_support::integration::platform::RepositoryScanWorkerRuntime::new(
                    ),
                ),
                releashd::test_support::integration::platform::delays(
                    releashd::test_support::integration::platform::DEBOUNCE,
                ),
            ),
        ));

        let workflows_dir = root.join("workflows");
        std::fs::create_dir_all(workflows_dir.join("instructions")).unwrap();
        std::fs::write(
            workflows_dir.join("fixture.yml"),
            "\ndescription: fixture workflow\nnodes:\n  main:\n    session:\n      provider: claude\n      prompts:\n        user: [instructions/fixture-instruction.md]\n",
        )
        .unwrap();
        std::fs::write(workflows_dir.join("broken.yml"), "name: [").unwrap();
        std::fs::write(
            workflows_dir
                .join("instructions")
                .join("fixture-instruction.md"),
            "# fixture instruction\n",
        )
        .unwrap();
        let (workflow, local_event_store) =
            releashd::test_support::integration::platform::build_workflow_usecase_and_store(
                root.join("data"),
                Some(workflows_dir.clone()),
            );
        let workflow = Arc::new(workflow);
        let issues = Arc::new(Issues::default());
        let provider = provider.unwrap_or_else(|| issues.clone());
        let git_host = Arc::new(
            GitHostUsecase::new(
                provider.clone(),
                Arc::new(
                    releashd::test_support::integration::platform::LatestPrStatuses::default(),
                ),
            )
            .with_state_publisher(publisher.clone()),
        );
        let workspaces = Arc::new(WorkspaceListUsecase::new(
            repositories.clone(),
            repository.clone(),
            repository_state.clone(),
            workflow.clone(),
            git_host.clone(),
        ));
        let sessions = Arc::new(Sessions::default());
        let providers = Arc::new(
            ProviderAvailabilityUsecase::initialize(
                Arc::new(
                    releashd::test_support::integration::sessions::FakeProviderExecutableConfigRepository::default(),
                ),
                Arc::new(
                    releashd::test_support::integration::sessions::FakeProviderExecutableProbeGateway::default(),
                ),
                config_mutation.clone(),
            )
            .unwrap()
            .with_state_publisher(publisher.clone()),
        );
        let comments = Arc::new(
            releashd::test_support::integration::platform::build_review_comment_usecase()
                .with_subscriptions(subscriptions.clone()),
        );
        let session_comments = Arc::new(releashd::test_support::integration::platform::SessionReviewUsecase::new(
            releashd::test_support::integration::platform::ReviewContextUsecase::new(
                Arc::new(releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(local_event_store.clone())),
                Arc::new(releashd::test_support::integration::workflow::StoredWorkspaceWorktreePathQuery::new(root.join("data"), Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()))),
            ), comments.clone(),
        ));
        let reads = WorkspaceStateReads { session_openings:super::usecase_agent_session_agent_session_lifecycle::session_openings(subscriptions.clone()),
            pull_request: Arc::new(releashd::test_support::integration::platform::pull_request_with_provider(config.clone(), git_host.clone(), provider)),
            daemon: releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
                releashd::test_support::integration::daemon::serving(),
            ),
            repository,
            repository_config,
            workflow,
            workspaces,
            git_host,
            sessions: Arc::new(AgentSessionReadUsecase::new(
                std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
                sessions.clone(),
                sessions.clone(),
            )),
            history: Arc::new(AgentSessionHistoryReadUsecase::new(sessions.clone())),
            providers,
            workspace_state: Arc::new(
                releashd::test_support::integration::platform::workspace_state_store(
                    root.join("workspace"),
                ),
            ),
            review: Arc::new(releashd::test_support::integration::platform::ReviewUsecase::new(
                repository_state.clone(),
                Arc::new(releashd::test_support::integration::platform::build_code_usecase()),
            )),
            comments,
            session_comments,
            data_dir: root.to_path_buf(),
            review_comments_dir: releashd::test_support::integration::platform::state_dir(&root),
            workflows_dir: workflows_dir.clone(),
            app_config: Arc::new(
                releashd::test_support::integration::settings::AppConfigUsecase::new(config.clone(), config_mutation.clone())
                    .with_state_publisher(publisher.clone()),
            ),
            notion: Arc::new(
                releashd::test_support::integration::platform::NotionUsecase::new(
                    config.clone(),
                    config.clone(),
                    Arc::new(releashd::test_support::integration::platform::NotionApiGatewayImpl::new(
                        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
                    )),
                    config_mutation.clone(),
                )
                .with_state_publisher(publisher.clone()),
            ),
            editor_settings: Arc::new(
                releashd::test_support::integration::platform::EditorSettingsConfigGateway::new(
                    config.clone(),
                ),
            ),
            editor_scanner: Arc::new(
                releashd::test_support::integration::platform::MacInstalledEditorGateway,
            ),
            usage: {
                use releashd::test_support::integration::provider_usage::*;
                let model = Arc::new(ProviderUsageReadModel::default());
                Arc::new(ProviderUsageUsecase::new(Arc::new(LocalProviderUsageSource {
                    claude_account: root.join(".claude.json"), codex_home: root.join(".codex"),
                }), model.clone(), model, Arc::new(releashd::test_support::integration::provider_usage::CodexUsageObservationStore::default()), Arc::new(SystemProviderUsageClock), publisher.clone()))
            },
            hook_health: Arc::new(
                releashd::test_support::integration::providers::ProviderHookHealthReadUsecase::new(
                    Arc::new(
                        releashd::test_support::integration::providers::ProviderHookHealthUsecase::new(
                            Arc::new(MemoryHookHealth::default()),
                        )
                        .with_state_publisher(publisher.clone()),
                    ),
                    Arc::new(NoHookHealthFailures),
                ),
            ),
        };
        Self {
            subscriptions: subscriptions.with_reads(
                Arc::new(reads.clone()),
                None,
                vec![],
                String::new(),
            ),
            reads,
            repository_state,
            config,
            path,
            issues,
            sessions,
            _directory: directory,
        }
    }

    pub(crate) fn list_issues_in_own_runtime(&self) {
        self.issues.own_runtime.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
pub async fn test_状態読取_対象ごとに振り分けて定義の一覧と本文と診断を返す() {
    // Given
    use SubscriptionTarget as T;
    let fixture = Fixture::new();
    let r = &fixture.reads;
    let p = &fixture.path;
    let branch = releashd::test_support::integration::repository::get_current_branch(p).unwrap();
    let workspace = releashd::test_support::integration::platform::WorkspaceState {
        version: 1,
        panes: None,
        tabs: Some(
            releashd::test_support::integration::platform::WorkspaceTabsState { editors: vec![] },
        ),
        layout: Some(
            releashd::test_support::integration::platform::WorkspaceLayoutState {
                center_tab: "agent".into(),
                active_view: "git".into(),
                left_nav_collapsed: true,
                right_collapsed: false,
                right_bottom_collapsed: false,
            },
        ),
    };
    releashd::test_support::integration::platform::save_workspace_state(
        r.workspace_state.as_ref(),
        None,
        "repo",
        workspace.clone(),
    )
    .await
    .unwrap();
    r.workspaces.refresh().await;
    let cases = vec![
        (
            T::Workspaces,
            StateValue::Workspaces(r.workspaces.read().await.unwrap()),
        ),
        (
            T::NodeDetail(p.clone(), "missing".into()),
            StateValue::NodeDetail(None),
        ),
        (
            T::SessionHistory(p.clone(), 120, None),
            StateValue::SessionHistory(AgentSessionHistoryPageDto {
                items: vec![AgentSessionHistoryCandidateDto {
                    provider: AgentSessionProviderDto::Codex,
                    provider_session_id: "history-session".into(),
                    label: "history".into(),
                    updated_at_ms: 10,
                }],
                has_more: true,
            }),
        ),
        (
            T::Providers,
            StateValue::Providers(vec![
                AgentSessionProviderDto::Claude,
                AgentSessionProviderDto::Codex,
            ]),
        ),
        (
            T::Branches(p.clone(), Some("feature".into())),
            StateValue::Branches(vec![
                releashd::test_support::integration::platform::BranchDto {
                    name: branch.clone(),
                    is_remote: false,
                },
            ]),
        ),
        (
            T::AvailableBranches(
                p.clone(),
                releashd::test_support::integration::repository::SearchTerm::new("FEAT"),
            ),
            StateValue::BranchStatus(vec![(
                releashd::test_support::integration::repository::Branch::local("feature"),
                false,
            )]),
        ),
        (
            T::WorktreeBases(p.clone()),
            StateValue::WorktreeBases(
                {
                    let mut names = vec!["feature".to_string(), branch.clone()];
                    names.sort();
                    names
                        .into_iter()
                        .map(releashd::test_support::integration::repository::Branch::local)
                        .collect()
                },
                Some(branch.clone()),
            ),
        ),
        (
            T::IssueOptions(p.clone()),
            StateValue::IssueOptions(
                releashd::test_support::integration::platform::Fetched::ready(IssueOptions::new(
                    vec!["bug".into()],
                    vec![],
                )),
            ),
        ),
        (
            T::from_parts("issues", &[p, "100"]).unwrap(),
            StateValue::Issues(
                releashd::test_support::integration::platform::Fetched::ready(IssuePage {
                    next_cursor: None,
                    has_more: false,
                    issues: vec![issue(1)],
                }),
            ),
        ),
        (
            T::WorkspaceState("repo".into(), p.clone()),
            StateValue::WorkspaceState(
                releashd::test_support::integration::platform::StreamVersion::new(1).unwrap(),
                Some(workspace.initialize_panes()),
                Vec::new(),
                None,
            ),
        ),
        (
            T::Workflows(None),
            StateValue::Workflows(r.workflow.list_workflow_summaries(None).await.unwrap()),
        ),
        (
            T::WorkflowNames(p.clone()),
            StateValue::WorkflowNames(r.workflow.list_workflow_names(p).await.unwrap()),
        ),
        (
            T::Workflow(None, "fixture".into()),
            StateValue::Workflow(r.workflow.get_workflow(None, "fixture").await.unwrap()),
        ),
        (
            T::PromptFile(
                None,
                PromptKind::System,
                "prompts/policies/coding.md".into(),
            ),
            StateValue::PromptFile(
                r.workflow
                    .get_prompt(None, PromptKind::System, "prompts/policies/coding.md")
                    .await
                    .unwrap(),
            ),
        ),
        (
            T::Prompts(None, PromptKind::User),
            StateValue::Prompts(
                r.workflow
                    .list_prompts(None, PromptKind::User)
                    .await
                    .unwrap(),
            ),
        ),
        (
            T::Diagnostics(None),
            StateValue::Diagnostics(
                r.workflow
                    .diagnose_all(WorkflowDiagnosticsTarget::AppliedConfigDirectory)
                    .await
                    .unwrap(),
            ),
        ),
    ];
    // When
    let mut actual = Vec::new();
    for (target, expected) in cases {
        if matches!(target, T::Issues(_) | T::IssueOptions(_)) {
            r.acquire_external(&target);
            r.refresh_external_blocking(&target).await.unwrap();
        }
        let value = r
            .read(&target)
            .await
            .unwrap_or_else(|error| panic!("{target}: {error}"));
        actual.push((target, value, expected));
    }
    // Then
    for (target, value, expected) in actual {
        assert_eq!(value, expected, "{target}");
        match value {
            StateValue::Workflows(workflows) => {
                assert!(workflows
                    .iter()
                    .any(|workflow| workflow.0.entry().name() == "fixture"))
            }
            StateValue::Workflow(workflow) => {
                let (definition, diagnostics) = workflow.unwrap();
                assert_eq!(definition.content().unwrap().name, "fixture");
                assert!(diagnostics.is_empty());
            }
            StateValue::Diagnostics(report) => {
                assert!(report.workflows.iter().any(|w| w.name == "broken"))
            }
            _ => {}
        }
    }
    assert_eq!(*fixture.sessions.calls.lock(), [format!("{p}:120")]);
    assert_eq!(fixture.issues.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
pub async fn test_issue購読_条件ごとに取り直し解放後は読めない() {
    // Given
    let fixture = Fixture::new();
    let filtered = T::from_parts("issues", &[&fixture.path, "100", "search=issue"]).unwrap();
    let unfiltered = T::from_parts("issues", &[&fixture.path, "100"]).unwrap();
    fixture.reads.acquire_external(&filtered);
    fixture.reads.acquire_external(&unfiltered);
    let mut calls = Vec::new();
    // When
    for target in [&filtered, &filtered, &unfiltered] {
        fixture
            .reads
            .refresh_external_blocking(target)
            .await
            .unwrap();
        calls.push(fixture.issues.calls.load(Ordering::SeqCst));
    }
    let listed = fixture.reads.read(&filtered).await.unwrap();
    // Then
    assert_eq!(calls, [1, 2, 3]);
    fixture.reads.release_external(&filtered);
    assert!(fixture.reads.read(&filtered).await.is_err());
    assert!(fixture.reads.read(&unfiltered).await.is_ok());
    assert_eq!(
        listed,
        StateValue::Issues(
            releashd::test_support::integration::platform::Fetched::ready(IssuePage {
                next_cursor: None,
                has_more: false,
                issues: vec![issue(1)]
            },),
        )
    );
}

#[tokio::test]
pub async fn test_設定購読_初期値と保存後の値を既存のproto内容で配信する() {
    use releashd::test_support::integration::subscriptions::PublishedState;
    use releashd::test_support::integration::wire::{from_message, state_payload::Value as W};
    use serde_json::json;

    // Given
    let fixture = Fixture::new();
    for (target, before, after) in [
        (
            "desktop-settings",
            json!({"startMinimized":false,"crashReporting":true,"performanceTelemetry":true,"autoLaunch":false}),
            json!({"startMinimized":true,"crashReporting":true,"performanceTelemetry":true,"autoLaunch":false}),
        ),
        (
            "workflow-config",
            json!({"approval_auto_approve":false}),
            json!({"approval_auto_approve":true}),
        ),
        (
            "terminal-startup-command",
            json!(""),
            json!("printf '準備完了\\n'"),
        ),
    ] {
        let mut stream = Box::pin(fixture.subscriptions.open(target.into()).unwrap());
        assert!(matches!(
            stream.next().await,
            Some(StateSubscriptionEvent::Ready)
        ));
        start_read(&fixture.subscriptions, target, target)
            .await
            .unwrap();

        for (index, expected) in [before, after].into_iter().enumerate() {
            // When
            let event = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
                .await
                .unwrap_or_else(|_| {
                    panic!("waiting for {target} = {expected}, received {index} values")
                })
                .unwrap();
            let value = match event {
                StateSubscriptionEvent::Item(_, Event::Snapshot(_, value)) if index == 0 => value,
                StateSubscriptionEvent::Item(_, Event::Change(_, _, value)) if index == 1 => value,
                _ => panic!("settings snapshot or change"),
            };
            let PublishedState::Value(value) = value.as_ref() else {
                panic!("settings payload");
            };
            let actual = match value.value.as_ref().unwrap() {
                W::DesktopSettings(value) => {
                    from_message("releash.client.v1.DesktopSettings", value).unwrap()
                }
                W::WorkflowConfig(value) => {
                    from_message("releash.client.v1.WorkflowSection", value).unwrap()
                }
                W::TerminalStartupCommand(value) => json!(value.value.as_ref().unwrap()),
                other => panic!("unexpected payload: {other:?}"),
            };

            // Then
            assert_eq!(actual, expected, "{target}");
            if index == 0 {
                assert!(matches!(
                    stream.next().await,
                    Some(StateSubscriptionEvent::Item(_, Event::Bookmark(_)))
                ));
                match target {
                    "desktop-settings" => {
                        fixture.reads.app_config.update_app_settings(true).unwrap()
                    }
                    "workflow-config" => fixture
                        .reads
                        .app_config
                        .update_workflow_config(
                            releashd::test_support::integration::settings::WorkflowConfigInput {
                                approval_auto_approve: true,
                            },
                        )
                        .unwrap(),
                    "terminal-startup-command" => fixture
                        .reads
                        .app_config
                        .update_terminal_startup_command("printf '準備完了\\n'".into())
                        .unwrap(),
                    _ => unreachable!(),
                }
            }
        }
        fixture.subscriptions.close_client(target);
    }
}

#[tokio::test]
async fn test_状態読取_読めないファイルの詳細と全体の診断が一致する() {
    // Given
    let fixture = Fixture::new();
    std::fs::write(
        fixture._directory.path().join("workflows/unreadable.yml"),
        [0xff],
    )
    .unwrap();
    // When
    let detail = fixture
        .reads
        .read(&SubscriptionTarget::Workflow(None, "unreadable".into()))
        .await
        .unwrap();
    let all = fixture
        .reads
        .read(&SubscriptionTarget::Diagnostics(None))
        .await
        .unwrap();
    // Then
    let StateValue::Workflow(Some((definition, items))) = detail else {
        panic!("missing workflow");
    };
    let StateValue::Diagnostics(report) = all else {
        panic!("missing diagnostics");
    };
    assert!(definition.content().is_err());
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].code(), "WFS001");
    assert_eq!(
        items[0].file.as_ref().unwrap().relative_path(),
        "unreadable.yml"
    );
    assert!(report.items.contains(&items[0]));
}

#[tokio::test]
pub async fn test_状態読取_壊れた定義もファイルを配信する() {
    use releashd::test_support::integration::{subscriptions::payload, wire};
    // Given
    let fixture = Fixture::new();
    // When
    let value = fixture
        .reads
        .read(&SubscriptionTarget::Workflow(None, "broken".into()))
        .await
        .unwrap();
    let message = payload(&value).unwrap();
    // Then
    let Some(wire::state_payload::Value::Workflow(value)) = message.value else {
        panic!("unexpected state");
    };
    let detail = value.value.unwrap();
    assert_eq!(detail.files[0].path, "broken.yml");
    assert!(detail.nodes.unwrap().items.is_empty());
    assert_eq!(detail.diagnostics[0].code.as_deref(), Some("WFS001"));
}

#[tokio::test]
pub async fn test_状態読取_存在しない定義を空の詳細として配信する() {
    use releashd::test_support::integration::{subscriptions::payload, wire};
    // Given
    let fixture = Fixture::new();
    // When
    let value = fixture
        .reads
        .read(&SubscriptionTarget::Workflow(None, "missing".into()))
        .await
        .unwrap();
    let message = payload(&value).unwrap();
    // Then
    assert!(
        matches!(message.value, Some(wire::state_payload::Value::Workflow(value)) if value.value.is_none())
    );
}

#[tokio::test(start_paused = true)]
pub async fn test_issue定期更新_変更と失敗と回復を同じ購読へ届ける() {
    use releashd::test_support::integration::platform::{Fetched, WorkFailure};
    use releashd::test_support::integration::platform::{
        GhCommandOutput, GhCommandRunner, GitHubGitHostGateway,
    };
    use releashd::test_support::integration::subscriptions::same;

    #[derive(Default)]
    struct Gh(AtomicUsize);

    #[async_trait::async_trait]
    impl GhCommandRunner for Gh {
        async fn output_with_timeout(
            &self,
            args: &[&str],
            _: &str,
            _: std::time::Duration,
        ) -> GhCommandOutput {
            assert!(args.starts_with(&["api", "graphql", "--hostname", "github.com"]));
            let number = self.0.fetch_add(1, Ordering::SeqCst) + 1;
            if number == 3 {
                return GhCommandOutput::SpawnFailed("issues offline".into());
            }
            GhCommandOutput::Success(
                serde_json::json!({"has_more":false,"issues":[{
                    "number": number, "title": "issue", "state": "OPEN",
                    "url": "https://example.test/issue", "author": {"login": "author"},
                    "createdAt": "", "updatedAt": "", "labels": [], "assignees": [],
                    "body": "", "milestone": null
                }]})
                .to_string(),
            )
        }
    }

    // Given
    let gh = Arc::new(Gh::default());
    let fixture = Fixture::with_git_host(Some(Arc::new(GitHubGitHostGateway::with_runner(
        gh.clone(),
    ))));
    git2::Repository::open(&fixture.path)
        .unwrap()
        .remote("origin", "https://github.com/owner/repo.git")
        .unwrap();
    let mut stream = Box::pin(fixture.subscriptions.open("client".into()).unwrap());
    stream.next().await;
    let target = T::from_parts("issues", &[&fixture.path, "100"])
        .unwrap()
        .to_string();
    start_read(&fixture.subscriptions, "client", &target)
        .await
        .unwrap();
    let page = |number| IssuePage {
        next_cursor: None,
        has_more: false,
        issues: vec![issue(number)],
    };
    let Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, initial))) = stream.next().await
    else {
        panic!("Issue の初回配信がない");
    };
    assert!(same(&initial, StateValue::Issues(Fetched::ready(page(1)))));
    let failure = WorkFailure::from_error(&GitHostError::External(
        "gh spawn failed: issues offline".into(),
    ));
    for (error, expected) in [(None, 2), (Some(failure), 2), (None, 4)] {
        // When
        let change = tokio::time::timeout(CacheTtl::EXTERNAL_INFORMATION.duration() * 2, async {
            while let Some(event) = stream.next().await {
                if let StateSubscriptionEvent::Item(id, Event::Change(_, _, value)) = event {
                    assert_eq!(id, format!("client:{target}"));
                    return value;
                }
            }
            panic!("Issue の配信前に購読が終了した");
        })
        .await
        .unwrap_or_else(|_| {
            panic!(
                "waiting for issue {expected}, gh calls: {}",
                gh.0.load(Ordering::SeqCst)
            )
        });
        // Then
        assert!(same(
            &change,
            StateValue::Issues(Fetched {
                value: Some(page(expected)),
                error
            })
        ));
    }
    assert_eq!(gh.0.load(Ordering::SeqCst), 4);
}

#[tokio::test]
pub async fn test_sessionタブ購読_背景処理の注意状態の発生と解消を同じ購読へ配信する() {
    use releashd::test_support::integration::platform::{
        Failure, FailureKey, FailureRecordStore, FailureRecordingUsecase, TechnicalFailureNature,
        WorkFailure,
    };
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::sessions::{
        AgentSessionTreeLocation, LocalAgentSessionQueryService, LocalAgentSessionRepository,
    };
    use releashd::test_support::integration::workflow::AgentSessionActivity;
    use releashd::test_support::integration::workspace::WorkspaceIdentity;

    // Given
    let fixture = Fixture::new();
    let archive = archive_fixture();
    let sessions = test_sessions(
        Arc::new(LocalAgentSessionRepository::new(archive.store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    );
    sessions
        .create(
            "session-tab",
            WorkspaceIdentity::new(&fixture.path),
            &fixture.path,
            ProviderKind::Codex,
            AgentSessionTreeLocation::session_tree_root("session-tab").unwrap(),
            "create-session-tab",
        )
        .await
        .unwrap();
    sessions
        .observe_activity(
            "session-tab",
            AgentSessionActivity::AwaitingInstruction,
            "idle-session-tab",
        )
        .await
        .unwrap();
    let item = LocalAgentSessionQueryService::new(archive.store.clone())
        .get("session-tab")
        .await
        .unwrap()
        .unwrap();
    *fixture.sessions.item.lock() = Some(item.clone());
    let failures = Arc::new(FailureRecordStore::default());
    let mut reads = fixture.reads.clone();
    reads.workflow = Arc::new(
        releashd::test_support::integration::platform::build_workflow_services_with_gateways(
            failures.clone(),
            Arc::new(PassthroughManagedWorktreeGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorSettingsGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorLauncherGateway),
            releashd::test_support::integration::workspace::ExecutionReads::new(
                archive.store.clone(),
            ),
            None,
            None,
            releashd::test_support::integration::workflow::builtin_directory(),
        ),
    );
    let subscriptions = fixture.subscriptions.with_reads(
        Arc::new(StateSubscriptionReads(reads.clone())),
        None,
        vec![],
        String::new(),
    );
    let recording = FailureRecordingUsecase::new(failures, Some(subscriptions.clone()));
    let target = SubscriptionTarget::SessionTab(item.id);
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    stream.next().await;
    start_read(&subscriptions, "client", &target.to_string())
        .await
        .unwrap();
    let initial = reads.read(&target).await.unwrap();
    assert!(
        matches!(&initial, StateValue::SessionTab { node: Some(node), .. } if node.0.status_classification.as_public_str() == "idle")
    );
    assert!(
        matches!(stream.next().await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if releashd::test_support::integration::subscriptions::same(&value, initial))
    );
    stream.next().await;

    // When / Then
    let key = FailureKey::new("workflow_recovery", &item.tree_location.node_execution_id);
    for expected_classification in ["attention", "idle"] {
        if expected_classification == "attention" {
            recording.observed(
                &key,
                WorkFailure {
                    kind: Failure::Technical(TechnicalFailureNature::Other),
                    message: "session start failed".into(),
                },
            );
        } else {
            recording.resolved(&key);
        }
        let expected = reads.read(&target).await.unwrap();
        assert!(
            matches!(&expected, StateValue::SessionTab { node: Some(node), .. } if node.0.status_classification.as_public_str() == expected_classification)
        );
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "waiting for {target} to report {expected_classification}, no change received"
                )
            });
        assert!(
            matches!(event, Some(StateSubscriptionEvent::Item(id, Event::Change(_, _, value))) if id == format!("client:{target}") && releashd::test_support::integration::subscriptions::same(&value, expected))
        );
    }
}

#[tokio::test]
pub async fn test_sessionタブ購読_実行木と子の背景失敗を子の購読へ配信し一覧と一致する() {
    use releashd::test_support::integration::platform::{
        Failure, FailureKey, FailureRecordStore, FailureRecordingUsecase, TechnicalFailureNature,
        WorkFailure,
    };
    use releashd::test_support::integration::sessions::LocalAgentSessionQueryService;
    use releashd::test_support::integration::workflow::AgentSessionActivity;

    // Given
    let fixture = Fixture::new();
    let (_directory, store, parent, child) =
        crate::adaptor_gateway_workspace_tree_repository::sequence_fixture(
            &fixture.path,
            AgentSessionActivity::AwaitingInstruction,
        )
        .await;
    releashd::test_support::integration::workflow::append_single_fact(
        &store,
        &parent,
        &releashd::test_support::integration::workflow::NodeFact::ExecutionCompleted,
        9000,
    )
    .await
    .unwrap();
    let item = LocalAgentSessionQueryService::new(store.clone())
        .get("child-session")
        .await
        .unwrap()
        .unwrap();
    *fixture.sessions.item.lock() = Some(item.clone());
    let failures = Arc::new(FailureRecordStore::default());
    let mut reads = fixture.reads.clone();
    reads.workflow = Arc::new(
        releashd::test_support::integration::platform::build_workflow_services_with_gateways(
            failures.clone(),
            Arc::new(PassthroughManagedWorktreeGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorSettingsGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorLauncherGateway),
            releashd::test_support::integration::workspace::ExecutionReads::new(store.clone()),
            None,
            None,
            releashd::test_support::integration::workflow::builtin_directory(),
        ),
    );
    let subscriptions = fixture.subscriptions.with_reads(
        Arc::new(StateSubscriptionReads(reads.clone())),
        None,
        vec![],
        String::new(),
    );
    let recording = FailureRecordingUsecase::new(failures, Some(subscriptions.clone()));
    let target = SubscriptionTarget::SessionTab(item.id);
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    stream.next().await;
    start_read(&subscriptions, "client", &target.to_string())
        .await
        .unwrap();
    let initial = reads.read(&target).await.unwrap();
    assert!(
        matches!(&initial, StateValue::SessionTab { node: Some(node), .. } if node.0.status_classification.as_public_str() == "idle")
    );
    assert!(
        matches!(stream.next().await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if releashd::test_support::integration::subscriptions::same(&value, initial))
    );
    stream.next().await;

    // When / Then
    for failed_target in [child.node_execution_id.as_str(), parent.tree_id.as_str()] {
        let key = FailureKey::new("workflow_recovery", failed_target);
        for expected_classification in ["attention", "idle"] {
            if expected_classification == "attention" {
                recording.observed(
                    &key,
                    WorkFailure {
                        kind: Failure::Technical(TechnicalFailureNature::Other),
                        message: "session start failed".into(),
                    },
                );
            } else {
                recording.resolved(&key);
            }
            let expected = reads.read(&target).await.unwrap();
            assert!(
                matches!(&expected, StateValue::SessionTab { node: Some(node), .. } if node.0.status_classification.as_public_str() == expected_classification)
            );
            let list = reads
                .workflow
                .retained_workspace_trees(&[reads
                    .workflow
                    .resolve_worktree_path(&fixture.path)
                    .await
                    .unwrap()])
                .await
                .pop()
                .unwrap()
                .value
                .unwrap();
            let listed = list
                .nodes()
                .iter()
                .find(|node| {
                    node.node_execution_id.as_deref() == Some(child.node_execution_id.as_str())
                })
                .unwrap();
            assert_eq!(
                listed.status_classification.as_public_str(),
                expected_classification
            );
            if let StateValue::SessionTab {
                node: Some(detail), ..
            } = &expected
            {
                assert_eq!(detail.0.error_reason, listed.failure_reason());
            }
            let event = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
                .await
                .unwrap_or_else(|_| panic!("waiting for {target} to report {expected_classification}, no change received"));
            assert!(
                matches!(event, Some(StateSubscriptionEvent::Item(id, Event::Change(_, _, value))) if id == format!("client:{target}") && releashd::test_support::integration::subscriptions::same(&value, expected))
            );
        }
    }
}

#[tokio::test]
pub async fn test_workspace購読の値_reactが配置を省略して保存した後もswiftの配置を含む() {
    use releashd::test_support::integration::platform::{
        save_workspace_state, PaneLayout, PaneTab, PaneTabKind, WorkspaceLayoutState,
        WorkspaceState, WorkspaceTabsState,
    };
    // Given
    let fixture = Fixture::new();
    let reads = &fixture.reads;
    let key = &fixture.path;
    let panes = PaneLayout::pane(
        "pane".into(),
        vec![PaneTab {
            agent_session_id: None,
            node_id: None,
            id: "workflow".into(),
            kind: PaneTabKind::Command,
        }],
        Some("workflow".into()),
    )
    .unwrap();
    let state = WorkspaceState {
        panes: Some(panes),
        version: 1,
        tabs: Some(WorkspaceTabsState { editors: vec![] }),
        layout: Some(WorkspaceLayoutState {
            center_tab: "agent".into(),
            active_view: "git".into(),
            left_nav_collapsed: false,
            right_collapsed: false,
            right_bottom_collapsed: false,
        }),
    };
    save_workspace_state(
        reads.workspace_state.as_ref(),
        Some(&fixture.subscriptions),
        key,
        state.clone(),
    )
    .await
    .unwrap();
    let mut react = state.clone();
    react.panes = None;
    react.layout.as_mut().unwrap().left_nav_collapsed = true;
    // When
    save_workspace_state(
        reads.workspace_state.as_ref(),
        Some(&fixture.subscriptions),
        key,
        react.clone(),
    )
    .await
    .unwrap();
    let actual = reads
        .read(&T::WorkspaceState(key.clone(), key.clone()))
        .await
        .unwrap();
    // Then
    react.panes = state.panes;
    assert_eq!(
        actual,
        StateValue::WorkspaceState(
            releashd::test_support::integration::platform::StreamVersion::new(2).unwrap(),
            Some(react),
            Vec::new(),
            None
        )
    );
}

#[tokio::test]
pub async fn test_sessionタブ購読_idだけでavailabilityと操作可否を配り不在も扱う() {
    // Given
    let fixture = Fixture::new();
    let reads = StateSubscriptionReads(fixture.reads.clone());
    let item = AgentSessionItemDto {
        id: "session".into(),
        workspace_identity: fixture.path.clone(),
        worktree_path: fixture.path.clone(),
        workspace_worktree_path: fixture.path.clone(),
        provider: AgentSessionProviderDto::Codex,
        tree_location: AgentSessionTreeLocationDto {
            tree_id: "tree".into(),
            node_execution_id: "node".into(),
        },
        lifecycle: AgentSessionLifecycleDto::Open,
        provider_session_id: None,
        transcript_ref: None,
        operations: AgentSessionOperationsDto {
            can_archive: false,
            can_restore: false,
            can_delete: false,
        },
        terminal_presence: Some("live".into()),
    };
    *fixture.sessions.item.lock() = Some(item.clone());
    // When / Then
    let value = reads.read(&T::SessionTab("session".into())).await.unwrap();
    let StateValue::SessionTab {
        session: Some(session),
        node: None,
    } = value
    else {
        panic!("missing session")
    };
    assert_eq!(session.item(), &item.clone());
    assert_eq!(session.availability(), AgentSessionAvailability::Open);
    assert_eq!(
        session.access(),
        &releashd::test_support::integration::sessions::AgentSessionAccess::Ready
    );
    let mut archived = item;
    archived.lifecycle = AgentSessionLifecycleDto::Archived;
    *fixture.sessions.item.lock() = Some(archived.clone());
    let value = reads.read(&T::SessionTab("session".into())).await.unwrap();
    let StateValue::SessionTab {
        session: Some(session),
        node: None,
    } = value
    else {
        panic!("missing session")
    };
    assert_eq!(session.item(), &archived);
    assert_eq!(session.availability(), AgentSessionAvailability::Archived);
    assert_eq!(
        session.access(),
        &releashd::test_support::integration::sessions::AgentSessionAccess::Archived
    );
    *fixture.sessions.item.lock() = None;
    assert_eq!(
        reads.read(&T::SessionTab("session".into())).await.unwrap(),
        StateValue::SessionTab {
            session: None,
            node: None
        }
    );
    assert_eq!(
        *fixture.sessions.calls.lock(),
        vec!["session", "session", "session"]
    );
}

#[tokio::test]
pub async fn test_保存済み会話タブの購読_旧参照を解決し一部の取得失敗でも配置と参照を保持する() {
    use releashd::test_support::integration::platform::{
        save_workspace_state, PaneLayout, PaneTab, PaneTabKind, WorkspaceLayoutState,
        WorkspaceState, WorkspaceTabsState,
    };
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::sessions::{
        AgentSessionTreeLocation, LocalAgentSessionRepository,
    };
    use releashd::test_support::integration::workspace::WorkspaceIdentity;
    // Given
    let fixture = Fixture::new();
    let archive = archive_fixture();
    let sessions = test_sessions(
        Arc::new(LocalAgentSessionRepository::new(archive.store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    );
    for id in ["ready", "broken", "broken-root", "broken-root-alias"] {
        sessions
            .create(
                id,
                WorkspaceIdentity::new(&fixture.path),
                &fixture.path,
                ProviderKind::Codex,
                AgentSessionTreeLocation::session_tree_root(id).unwrap(),
                &format!("create-{id}"),
            )
            .await
            .unwrap();
    }
    use releashd::test_support::integration::workspace::{
        SqliteWorkspaceTreeRepository, WorkspaceTreeRepository,
    };
    let tree = SqliteWorkspaceTreeRepository::new(
        archive.store.clone(),
        std::sync::Arc::new(FailureRecordStore::default()),
    )
    .load_trees(&[WorkspaceIdentity::new(&fixture.path)])
    .await
    .remove(0)
    .unwrap();
    let ready_node = tree
        .nodes()
        .iter()
        .find(|node| node.session.current() == Some("ready"))
        .unwrap()
        .id
        .clone();
    let broken_root_alias = tree
        .nodes()
        .iter()
        .find(|node| node.session.current() == Some("broken-root-alias"))
        .unwrap()
        .id
        .clone();
    let broken_node = tree
        .nodes()
        .iter()
        .find(|node| node.session.current() == Some("broken"))
        .unwrap()
        .id
        .clone();
    releashd::test_support::integration::workflow::seed_workflow_session_facts(
        &archive.store,
        releashd::test_support::integration::workflow::WorkflowSessionFactSeed {
            workflow_name: "non-session-root",
            request: "test",
            worktree_path: &fixture.path,
            provider: ProviderKind::Codex,
            workflow_execution_id: "00000000-0000-4000-8000-000000002063",
            node_execution_id: "workflow-session",
            session_id: "other-agent",
            initial_instruction_admitted: false,
        },
    )
    .await
    .unwrap();
    sessions
        .create(
            "unrelated",
            WorkspaceIdentity::new("/other"),
            "/other",
            ProviderKind::Codex,
            AgentSessionTreeLocation::session_tree_root("unrelated").unwrap(),
            "create-unrelated",
        )
        .await
        .unwrap();
    use releashd::test_support::integration::workflow::{
        append_single_fact, ExecutionTreeLaunch, NodeDefinition, NodeFact, NodeFactMeta,
        NodeKindName, SessionAttachedFact, StartedFact, TreeRootFact, WorkflowDefinitionContent,
    };
    let child_tree = SqliteWorkspaceTreeRepository::new(
        archive.store.clone(),
        std::sync::Arc::new(FailureRecordStore::default()),
    )
    .load_trees(&[WorkspaceIdentity::new(&fixture.path)])
    .await
    .remove(0)
    .unwrap();
    let broken_child_alias = child_tree
        .nodes()
        .iter()
        .find(|node| node.node_execution_id.as_deref() == Some("workflow-session"))
        .unwrap()
        .id
        .clone();
    let public = "00000000-0000-4000-8000-000000002090";
    let first = NodeFactMeta {
        tree_id: public.into(),
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "00000000-0000-4000-8000-000000002091".into(),
        )
        .unwrap(),
        node_name: "main".into(),
        kind: NodeKindName::Session,
        parent_id: None,
        attempt: 1,
    };
    let next = NodeFactMeta {
        node_execution_id: releashd::test_support::integration::workflow::NodeExecutionId::new(
            "00000000-0000-4000-8000-000000002092".into(),
        )
        .unwrap(),
        attempt: 2,
        ..first.clone()
    };
    let attach = |id: &str| {
        NodeFact::SessionAttached(SessionAttachedFact {
            session_id: id.into(),
            provider_session_id: None,
            transcript_ref: None,
            initial_instruction_admitted: false,
        })
    };
    let definition = WorkflowDefinitionContent {
        entry: "main".into(),
        nodes: vec![NodeDefinition {
            name: "main".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
    .load(&mut releashd::test_support::integration::workflow::new_definition_id)
    .unwrap();
    let root_id = definition.entry().clone();
    for (meta, fact) in [
        (
            &first,
            NodeFact::Started(StartedFact {
                definition_id: root_id.clone(),
                root: Some(Box::new(TreeRootFact {
                    repository_root: None,
                    workspace_identity: fixture.path.clone(),
                    worktree_path: fixture.path.clone(),
                    request: String::new(),
                    workflow_name: "main".into(),
                    definition: Some(definition),
                    launched_as: ExecutionTreeLaunch::Workflow,
                })),
                parent: None,
                inheritance: Default::default(),
            }),
        ),
        (&first, attach("first-agent")),
        (&first, NodeFact::RetryRequested),
        (
            &next,
            NodeFact::Started(StartedFact {
                definition_id: root_id,
                root: None,
                parent: None,
                inheritance: Default::default(),
            }),
        ),
        (&next, attach("next-agent")),
    ] {
        append_single_fact(&archive.store, meta, &fact, 1000)
            .await
            .unwrap();
    }
    let connection =
        rusqlite::Connection::open(archive.directory.path().join("local-event-store.sqlite3"))
            .unwrap();
    let original_root: String = connection.query_row(
        "SELECT detail FROM node_events WHERE node_execution_id = 'broken-root-alias' AND event_type = 'started'", [], |row| row.get(0),
    ).unwrap();
    connection.execute("UPDATE node_events SET detail = 'broken' WHERE node_execution_id = 'broken' AND event_type = 'session_attached'", []).unwrap();
    connection.execute("UPDATE node_events SET detail = 'broken' WHERE node_execution_id = 'broken-root' AND event_type = 'started'", []).unwrap();
    connection.execute("UPDATE node_events SET detail = 'broken' WHERE node_execution_id = 'unrelated' AND event_type = 'started'", []).unwrap();
    connection.execute("UPDATE node_events SET detail = '{}' WHERE node_execution_id = 'broken-root-alias' AND event_type = 'started'", []).unwrap();
    connection.execute("UPDATE node_events SET detail = 'broken' WHERE node_execution_id = 'workflow-session' AND event_type = 'started'", []).unwrap();
    let panes = PaneLayout::pane(
        "pane".into(),
        [
            broken_child_alias.as_str(),
            public,
            first.node_execution_id.as_str(),
            ready_node.as_str(),
            broken_node.as_str(),
            "missing",
            "broken-root",
            broken_root_alias.as_str(),
            "00000000-0000-4000-8000-000000002063",
        ]
        .into_iter()
        .map(|id| PaneTab {
            id: id.into(),
            kind: PaneTabKind::Session,
            node_id: Some(id.into()),
            agent_session_id: None,
        })
        .collect(),
        Some(ready_node.clone()),
    )
    .unwrap();
    let state = WorkspaceState {
        panes: Some(panes),
        version: 1,
        tabs: Some(WorkspaceTabsState {
            editors: Vec::new(),
        }),
        layout: Some(WorkspaceLayoutState {
            center_tab: "agent".into(),
            active_view: "git".into(),
            left_nav_collapsed: false,
            right_collapsed: false,
            right_bottom_collapsed: false,
        }),
    };
    let mut reads = fixture.reads.clone();
    reads.workflow = Arc::new(
        releashd::test_support::integration::platform::build_workflow_services_with_gateways(
            Arc::new(releashd::test_support::integration::platform::FailureRecordStore::default()),
            Arc::new(PassthroughManagedWorktreeGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorSettingsGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorLauncherGateway),
            releashd::test_support::integration::workspace::ExecutionReads::new(
                archive.store.clone(),
            ),
            None,
            None,
            releashd::test_support::integration::workflow::builtin_directory(),
        ),
    );
    save_workspace_state(
        reads.workspace_state.as_ref(),
        None,
        &fixture.path,
        state.clone(),
    )
    .await
    .unwrap();
    // When
    let actual = reads
        .read(&T::WorkspaceState(
            fixture.path.clone(),
            fixture.path.clone(),
        ))
        .await
        .unwrap();
    // Then
    let StateValue::WorkspaceState(_, Some(actual), failures, None) = actual else {
        panic!("Missing workspace state")
    };
    let mut expected = state;
    expected.panes.as_mut().unwrap().resolve_legacy_sessions(
        &[
            (ready_node.clone(), "ready".into()),
            (public.into(), "next-agent".into()),
            (first.node_execution_id.to_string(), "first-agent".into()),
        ]
        .into(),
    );
    assert_eq!(actual, expected);
    let query = releashd::test_support::integration::workspace::SqliteWorkspaceQueryService::new(
        archive.store.clone(),
    );
    use releashd::test_support::integration::workspace::WorkspaceQueryService;
    let mut individual_failures = Vec::new();
    for (id, fails) in [
        (broken_child_alias.as_str(), true),
        (broken_node.as_str(), true),
        ("broken-root", true),
        (broken_root_alias.as_str(), true),
        ("00000000-0000-4000-8000-000000002063", false),
        ("missing", false),
    ] {
        let resolution = query
            .resolve_session_nodes(&WorkspaceIdentity::new(&fixture.path), &[id.into()])
            .await;
        assert_eq!(
            resolution.failures.len(),
            usize::from(fails),
            "reference {id}"
        );
        if fails {
            assert_eq!(resolution.failures[0].reference_id, id);
        }
        individual_failures.extend(
            resolution
                .failures
                .into_iter()
                .map(|failure| failure.failure.message),
        );
    }
    individual_failures.sort();
    let mut messages: Vec<_> = failures
        .iter()
        .map(|failure| failure.failure.message.clone())
        .collect();
    messages.sort();
    assert_eq!(failures.len(), 4, "{messages:?}");
    assert_eq!(messages, individual_failures);
    // When: a structurally valid header with an empty workspace is also corrupt.
    connection.execute(
        "UPDATE node_events SET detail = json_set(?1, '$.root.worktreePath', '') WHERE node_execution_id = 'broken-root-alias' AND event_type = 'started'", [&original_root],
    ).unwrap();
    let query = releashd::test_support::integration::workspace::SqliteWorkspaceQueryService::new(
        archive.store.clone(),
    );
    let resolution = query
        .resolve_session_nodes(&WorkspaceIdentity::new(&fixture.path), &[broken_root_alias])
        .await;
    // Then
    assert!(resolution.sessions.is_empty());
    assert_eq!(resolution.failures.len(), 1);
}

#[tokio::test]
pub async fn test_状態読取_baseの保存と自動への復帰を購読値に反映する() {
    // Given
    let fixture = Fixture::new();
    let target = SubscriptionTarget::ReleashBase(fixture.path.clone());
    for base in [Some("selected-base"), None] {
        // When
        fixture
            .reads
            .repository_config
            .set_releash_base(&fixture.path, base)
            .unwrap();
        let value = fixture.reads.read(&target).await.unwrap();
        // Then
        assert!(matches!(value, StateValue::ReleashBase(actual) if actual.as_deref() == base));
    }
}

#[tokio::test]
async fn test_状態読取_builtinと同名の利用者ファイルをbuiltinではない一覧として配信する() {
    use releashd::test_support::integration::{client_protocol::wire, subscriptions::payload};
    // Given
    let fixture = Fixture::new();
    let dir = &fixture.reads.workflows_dir;
    let name = "simple".to_owned();
    std::fs::write(
        dir.join(format!("{name}.yml")),
        format!("\ndescription: user workflow\nnodes:\n  main: {{command: {{run: 'true'}}}}\n"),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("prompts/policies")).unwrap();
    std::fs::write(dir.join("prompts/policies/coding.md"), "# User coding").unwrap();
    // When
    let workflows = payload(
        &fixture
            .reads
            .read(&SubscriptionTarget::Workflows(None))
            .await
            .unwrap(),
    )
    .unwrap();
    let prompts = payload(
        &fixture
            .reads
            .read(&SubscriptionTarget::Prompts(None, PromptKind::System))
            .await
            .unwrap(),
    )
    .unwrap();
    // Then
    let Some(wire::state_payload::Value::Workflows(workflows)) = workflows.value else {
        panic!("workflows payload");
    };
    let row = workflows
        .items
        .iter()
        .find(|row| {
            row.name.as_deref() == Some(&name) && row.origin() == wire::DefinitionOrigin::User
        })
        .unwrap();
    assert_eq!(row.origin(), wire::DefinitionOrigin::User);
    assert_eq!(row.description.as_deref(), Some("user workflow"));
    let Some(wire::state_payload::Value::Prompts(prompts)) = prompts.value else {
        panic!("prompts payload");
    };
    let row = prompts
        .items
        .iter()
        .find(|row| {
            row.path == "prompts/policies/coding.md" && row.origin() == wire::DefinitionOrigin::User
        })
        .unwrap();
    assert_eq!(row.origin(), wire::DefinitionOrigin::User);
    let builtin = wire::OriginFile {
        origin: wire::DefinitionOrigin::Builtin as i32,
        path: "prompts/policies/coding.md".into(),
    };
    assert_eq!(row.hidden_files.as_slice(), std::slice::from_ref(&builtin));
    let user = wire::OriginFile {
        origin: wire::DefinitionOrigin::User as i32,
        path: "simple.yml".into(),
    };
    let hidden = workflows
        .items
        .iter()
        .find(|row| {
            row.name.as_deref() == Some("simple") && row.origin() == wire::DefinitionOrigin::Builtin
        })
        .unwrap();
    assert_eq!(hidden.hidden_by, std::slice::from_ref(&user));
    let report = payload(
        &fixture
            .reads
            .read(&SubscriptionTarget::Diagnostics(None))
            .await
            .unwrap(),
    )
    .unwrap();
    let Some(wire::state_payload::Value::Diagnostics(report)) = report.value else {
        panic!("diagnostics payload")
    };
    let hidden = report
        .workflows
        .iter()
        .find(|row| row.name == "simple" && row.origin() == wire::DefinitionOrigin::Builtin)
        .unwrap();
    assert_eq!(hidden.hidden_by, [user]);
    let prompt = report
        .prompts
        .iter()
        .find(|row| row.path == builtin.path && row.kind == "system")
        .unwrap();
    assert_eq!(
        prompt.hidden_files.as_slice(),
        std::slice::from_ref(&builtin)
    );
}

#[tokio::test]
async fn test_workspace状態購読_sessionタブ追加を設定未保存のまま配信する() {
    use releashd::test_support::integration::{
        platform::{save_workspace_state, WorkspaceState},
        subscriptions::PublishedState,
        wire,
    };
    // Given
    let fixture = Fixture::new();
    let target = T::WorkspaceState(fixture.path.clone(), fixture.path.clone());
    let mut stream = Box::pin(fixture.subscriptions.open("client".into()).unwrap());
    stream.next().await.unwrap();
    start_read(&fixture.subscriptions, "client", &target.to_string())
        .await
        .unwrap();
    stream.next().await.unwrap();
    stream.next().await.unwrap();
    let mut expected = WorkspaceState::default();
    expected.add_session_tab("session", "node", None, &[]);
    // When
    save_workspace_state(
        fixture.reads.workspace_state.as_ref(),
        Some(&fixture.subscriptions),
        &fixture.path,
        expected.clone(),
    )
    .await
    .unwrap();
    let event = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
        .await
        .expect("waiting for workspace change after adding session, no event received")
        .unwrap();
    // Then
    let StateSubscriptionEvent::Item(id, Event::Change(_, _, value)) = event else {
        panic!("workspace change")
    };
    assert_eq!(id, format!("client:{target}"));
    let version = releashd::test_support::integration::platform::StreamVersion::new(1).unwrap();
    assert!(releashd::test_support::integration::subscriptions::same(
        &value,
        StateValue::WorkspaceState(version, Some(expected.clone()), vec![], None)
    ));
    let PublishedState::Value(payload) = value.as_ref() else {
        panic!("workspace state read failure")
    };
    let Some(wire::state_payload::Value::WorkspaceState(value)) = &payload.value else {
        panic!("workspace state payload")
    };
    let actual = value.value.clone().unwrap();
    assert!(actual.tabs.is_none());
    assert!(actual.layout.is_none());
    assert_eq!(WorkspaceState::try_from(actual).unwrap(), expected);
}

#[tokio::test]
async fn test_実行木概要購読_全worktreeの失敗と解消をworkspace_list通知で配信する() {
    use releashd::test_support::integration::platform::{
        Failure, FailureKey, FailureRecordStore, FailureRecordingUsecase, TechnicalFailureNature,
        WorkFailure,
    };
    use releashd::test_support::integration::providers::ProviderKind;
    use releashd::test_support::integration::sessions::{
        AgentSessionTreeLocation, LocalAgentSessionRepository,
    };
    use releashd::test_support::integration::workflow::AgentSessionActivity;
    use releashd::test_support::integration::workspace::WorkspaceIdentity;

    // Given
    let fixture = Fixture::new();
    let archive = archive_fixture();
    let sessions = test_sessions(
        Arc::new(LocalAgentSessionRepository::new(archive.store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    );
    for (id, workspace) in [
        ("session-tab", fixture.path.as_str()),
        ("other-session", "/other-worktree"),
    ] {
        sessions
            .create(
                id,
                WorkspaceIdentity::new(workspace),
                workspace,
                ProviderKind::Codex,
                AgentSessionTreeLocation::session_tree_root(id).unwrap(),
                &format!("create-{id}"),
            )
            .await
            .unwrap();
        sessions
            .observe_activity(
                id,
                AgentSessionActivity::AwaitingInstruction,
                &format!("idle-{id}"),
            )
            .await
            .unwrap();
    }
    let failures = Arc::new(FailureRecordStore::default());
    let mut reads = fixture.reads.clone();
    reads.workflow = Arc::new(
        releashd::test_support::integration::platform::build_workflow_services_with_gateways(
            failures.clone(),
            Arc::new(PassthroughManagedWorktreeGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorSettingsGateway),
            Arc::new(releashd::test_support::integration::workflow::NoopEditorLauncherGateway),
            releashd::test_support::integration::workspace::ExecutionReads::new(
                archive.store.clone(),
            ),
            None,
            None,
            releashd::test_support::integration::workflow::builtin_directory(),
        ),
    );
    let subscriptions = fixture.subscriptions.with_reads(
        Arc::new(StateSubscriptionReads(reads.clone())),
        None,
        vec![],
        String::new(),
    );
    let recording = FailureRecordingUsecase::new(failures, Some(subscriptions.clone()));
    let target = SubscriptionTarget::ExecutionOverview;
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    stream.next().await;
    start_read(&subscriptions, "client", &target.to_string())
        .await
        .unwrap();
    let initial = reads.read(&target).await.unwrap();
    assert!(
        matches!(&initial, StateValue::ExecutionOverview((trees, failures)) if failures.is_empty() && trees.len() == 2 && trees.iter().all(|tree| tree.visible().roots()[0].node().status_classification.as_public_str() == "idle"))
    );
    assert!(
        matches!(stream.next().await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if releashd::test_support::integration::subscriptions::same(&value, initial))
    );
    stream.next().await;

    // When / Then
    let key = FailureKey::new("workflow_recovery", "session-tab");
    for expected_classification in ["attention", "idle"] {
        if expected_classification == "attention" {
            recording.observed(
                &key,
                WorkFailure {
                    kind: Failure::Technical(TechnicalFailureNature::Other),
                    message: "session start failed".into(),
                },
            );
        } else {
            recording.resolved(&key);
        }
        let expected = reads.read(&target).await.unwrap();
        assert!(
            matches!(&expected, StateValue::ExecutionOverview((trees, failures)) if failures.is_empty() && trees.len() == 2 && trees.iter().find(|tree| tree.nodes().iter().any(|node| node.session.current() == Some("session-tab"))).unwrap().visible().roots()[0].node().status_classification.as_public_str() == expected_classification)
        );
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "waiting for execution overview {expected_classification}, no change received"
                )
            });
        assert!(
            matches!(event, Some(StateSubscriptionEvent::Item(id, Event::Change(_, _, value))) if id == format!("client:{target}") && releashd::test_support::integration::subscriptions::same(&value, expected))
        );
    }
}

#[tokio::test]
async fn test_checkログ_本番の読み取り経路でログを返す() {
    // Given
    let fixture = Fixture::new();
    let reads = StateSubscriptionReads(fixture.reads.clone());
    // When
    let value = reads
        .read(&T::CheckLog(fixture.path.clone(), ActionsJobId(7)))
        .await
        .unwrap();
    // Then
    assert!(
        matches!(value, StateValue::CheckLog(value) if value.value.as_deref() == Some("job output") && value.error.is_none())
    );
    assert_eq!(
        *fixture.issues.log_calls.lock(),
        [(fixture.path.clone(), ActionsJobId(7))]
    );
}

#[tokio::test]
async fn test_pr購読解放_最後の購読終了後に完了した取得結果を保持しない() {
    // Given
    use releashd::test_support::integration::platform::{PrInfo, PrState};
    let fixture = Fixture::new();
    let git = git2::Repository::open(&fixture.path).unwrap();
    let commit = git.head().unwrap().peel_to_commit().unwrap();
    if git.head().unwrap().shorthand().unwrap() != "main" {
        git.branch("main", &commit, true).unwrap();
        git.set_head("refs/heads/main").unwrap();
    }
    *fixture.issues.pull_request.lock() = Some(PullRequest {
        info: PrInfo {
            number: 42,
            url: "url".into(),
            state: PrState::Open,
            draft: false,
        },
        title: "title".into(),
        body: "body".into(),
        checks: Default::default(),
        conversation: Default::default(),
    });
    let reads = Arc::new(StateSubscriptionReads(fixture.reads.clone()));
    let target = T::PullRequest(fixture.path.clone());
    let subscriptions =
        fixture
            .subscriptions
            .with_reads(reads.clone(), None, vec![], String::new());
    let _first = subscriptions.open("first".into()).unwrap();
    let _second = subscriptions.open("second".into()).unwrap();
    start_read(&subscriptions, "first", &target.to_string())
        .await
        .unwrap();
    start_read(&subscriptions, "second", &target.to_string())
        .await
        .unwrap();
    subscriptions
        .deps()
        .stop_subscription(&format!("first:{target}"))
        .await
        .unwrap();
    assert!(
        matches!(reads.read(&target).await.unwrap(), StateValue::PullRequest(value) if value.value.is_some())
    );
    // When
    let gate = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    *fixture.issues.detail_gate.lock() = Some(gate.clone());
    let refresh = tokio::spawn({
        let reads = reads.clone();
        let target = target.clone();
        async move { reads.refresh_external(&target).await }
    });
    tokio::time::timeout(std::time::Duration::from_secs(2), gate.0.notified())
        .await
        .unwrap_or_else(|_| {
            panic!(
                "waiting for PR detail request to enter gate, requests: {:?}",
                fixture.issues.pull_request_calls.lock()
            )
        });
    subscriptions
        .deps()
        .stop_subscription(&format!("second:{target}"))
        .await
        .unwrap();
    gate.1.notify_one();
    tokio::time::timeout(std::time::Duration::from_secs(2), refresh)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "waiting for PR refresh after last unsubscribe, gate released, requests: {:?}",
                fixture.issues.pull_request_calls.lock()
            )
        })
        .unwrap()
        .unwrap();
    // Then
    assert!(
        matches!(reads.read(&target).await.unwrap(), StateValue::PullRequest(value) if value.value.is_none() && value.error.is_none())
    );
}

#[tokio::test]
async fn test_pr購読_ブランチ変更後の内容を周期を待たずに配信する() {
    use releashd::test_support::integration::client_protocol::wire;
    use releashd::test_support::integration::platform::{PrInfo, PrState};
    use releashd::test_support::integration::subscriptions::{PublishedState, StateChangeSource};

    // Given
    let fixture = Fixture::new();
    let git = git2::Repository::open(&fixture.path).unwrap();
    let branch = git.head().unwrap().shorthand().unwrap().to_string();
    let old = PullRequest {
        info: PrInfo {
            number: 1,
            url: "old".into(),
            state: PrState::Open,
            draft: false,
        },
        title: "old title".into(),
        body: "old body".into(),
        checks: Default::default(),
        conversation: Default::default(),
    };
    let next = PullRequest {
        info: PrInfo {
            number: 2,
            url: "next".into(),
            ..old.info.clone()
        },
        title: "next title".into(),
        body: "next body".into(),
        ..old.clone()
    };
    *fixture.issues.pr_status.lock() = Some(PrStatus {
        open_prs: vec![
            (branch, old.info.clone()),
            ("feature".into(), next.info.clone()),
        ],
        completed_prs: vec![],
    });
    *fixture.issues.pull_request.lock() = Some(old);
    let subscriptions = fixture.subscriptions.with_reads(
        Arc::new(StateSubscriptionReads(fixture.reads.clone())),
        None,
        vec![],
        String::new(),
    );
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    let target = T::PullRequest(fixture.path.clone());
    start_read(&subscriptions, "client", &target.to_string())
        .await
        .unwrap();

    // When
    *fixture.issues.pull_request.lock() = Some(next.clone());
    fixture.issues.pull_request_calls.lock().clear();
    git.set_head("refs/heads/feature").unwrap();
    subscriptions.notify(StateChangeSource::Repository(vec![fixture.path.clone()]));

    // Then
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while let Some(event) = stream.next().await {
            if let StateSubscriptionEvent::Item(id, Event::Change(_, _, value)) = event {
                assert_eq!(id, format!("client:{target}"));
                let PublishedState::Value(value) = value.as_ref() else {
                    panic!("PR の読み取りに失敗した");
                };
                let Some(wire::state_payload::Value::PullRequest(snapshot)) = &value.value else {
                    panic!("PR の配信ではない");
                };
                let Some(wire::pull_request_snapshot::BranchPullRequest::Present(pr)) =
                    &snapshot.branch_pull_request
                else {
                    panic!("ブランチの PR の内容がない");
                };
                assert_eq!(
                    (pr.number, &pr.title, &pr.body),
                    (next.info.number, &next.title, &next.body)
                );
                return;
            }
        }
        panic!("PR の配信前に購読が終了した");
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "waiting for PR {}, requests: {:?}",
            next.info.number,
            fixture.issues.pull_request_calls.lock()
        )
    });
    assert_eq!(fixture.issues.pull_request_calls.lock().last(), Some(&2));
}

#[tokio::test(start_paused = true)]
async fn test_pr購読_github側のcheckの変化を操作なしで次の周期に配信する() {
    use releashd::test_support::integration::client_protocol::wire;
    use releashd::test_support::integration::platform::{
        Check, CheckBucket, Checks, PrInfo, PrState,
    };
    use releashd::test_support::integration::subscriptions::PublishedState;

    // Given
    let fixture = Fixture::new();
    let git = git2::Repository::open(&fixture.path).unwrap();
    let branch = git.head().unwrap().shorthand().unwrap().to_string();
    let check = |name: &str, bucket| Check {
        name: name.into(),
        bucket,
        started_at: Some(1),
        completed_at: None,
        job: None,
    };
    let passed: Vec<_> = (1..=7)
        .map(|i| check(&format!("passed {i}"), CheckBucket::Pass))
        .collect();
    let running = PullRequest {
        info: PrInfo {
            number: 2128,
            url: "url".into(),
            state: PrState::Open,
            draft: false,
        },
        title: "title".into(),
        body: "body".into(),
        checks: Checks::new(
            [
                passed.clone(),
                vec![check("running check", CheckBucket::Pending)],
            ]
            .concat(),
        ),
        conversation: Default::default(),
    };
    *fixture.issues.pr_status.lock() = Some(PrStatus {
        open_prs: vec![(branch, running.info.clone())],
        completed_prs: vec![],
    });
    *fixture.issues.pull_request.lock() = Some(running.clone());
    let subscriptions = fixture.subscriptions.with_reads(
        Arc::new(StateSubscriptionReads(fixture.reads.clone())),
        None,
        vec![],
        String::new(),
    );
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    let target = T::PullRequest(fixture.path.clone());
    start_read(&subscriptions, "client", &target.to_string())
        .await
        .unwrap();
    let started = tokio::time::Instant::now();

    // When
    *fixture.issues.pull_request.lock() = Some(PullRequest {
        checks: Checks::new([passed, vec![check("running check", CheckBucket::Pass)]].concat()),
        ..running
    });

    // Then
    let mut last = None;
    let checks = tokio::time::timeout(CacheTtl::EXTERNAL_INFORMATION.duration() * 2, async {
        while let Some(event) = stream.next().await {
            let StateSubscriptionEvent::Item(_, Event::Change(_, _, value)) = event else {
                continue;
            };
            let PublishedState::Value(value) = value.as_ref() else {
                panic!("PR の読み取りに失敗した");
            };
            let Some(wire::state_payload::Value::PullRequest(snapshot)) = &value.value else {
                continue;
            };
            let Some(wire::pull_request_snapshot::BranchPullRequest::Present(pr)) =
                &snapshot.branch_pull_request
            else {
                continue;
            };
            let checks = pr.checks.clone().unwrap();
            last = Some((checks.passed, checks.pending));
            if checks.passed == 8 {
                return checks;
            }
        }
        panic!("PR の配信前に購読が終了した");
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for 8 passed checks, last (passed, pending): {last:?}"));
    assert!(started.elapsed() >= CacheTtl::EXTERNAL_INFORMATION.duration());
    assert_eq!(checks.pending, 0);
    assert!(checks.listed.is_empty());
    assert_eq!(
        checks
            .passed_names
            .iter()
            .filter(|name| name.as_str() == "running check")
            .count(),
        1
    );
}

#[tokio::test]
async fn test_層の監視_登録済みの作業ツリーだけを許可する() {
    use releashd::test_support::integration::platform::{
        build_repository_usecase, build_workflow_usecase_and_store,
    };
    use releashd::test_support::integration::workflow::ConfiguredWorktreeGateway;
    // Given
    let fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    let (mut workflow, _store) =
        build_workflow_usecase_and_store(outside.path().join("data"), None);
    workflow.test_replace_managed_worktree_gateway(Arc::new(ConfiguredWorktreeGateway::new(
        Arc::new(build_repository_usecase()),
        vec![fixture.path.clone()],
    )));
    let mut reads = fixture.reads;
    reads.workflow = Arc::new(workflow);
    let gateway = StateSubscriptionReads(reads);
    // When / Then
    gateway
        .ensure_managed_worktree(&fixture.path)
        .await
        .unwrap();
    assert!(gateway
        .ensure_managed_worktree(outside.path().to_str().unwrap())
        .await
        .is_err());
}
