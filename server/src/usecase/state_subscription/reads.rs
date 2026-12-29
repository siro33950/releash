use super::{SessionTabSession, StateValue};
use crate::domain::{failure::TechnicalFailure, workspace_state::WorkspaceStateRepository};
use crate::usecase::state_subscription::SubscriptionTarget;
use crate::usecase::{
    agent_session::{
        AgentSessionHistoryReadUsecase, AgentSessionHistoryRequest, AgentSessionReadUsecase,
        ProviderAvailabilityUsecase,
    },
    comment::ReviewCommentUsecase,
    git_host::GitHostUsecase,
    git_usecase::GitUsecase,
    provider_dto::AgentSessionProviderDto,
    repository_config_usecase::RepositoryConfigUsecase,
    review_usecase::ReviewUsecase,
    workflow::WorkflowUsecase,
    workspace_tree::WorkspaceListUsecase,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug)]
pub struct StateReadError {
    pub source: StateReadFailure,
    pub message: String,
}

#[derive(Debug)]
pub enum StateReadFailure {
    TerminalSubscriptionEnded,
    Terminal(Box<crate::usecase::terminal_surface::error::UsecaseError>),
    Workflow(Box<crate::domain::workflow::WorkflowError>),
    Session(Box<crate::usecase::agent_session::AgentSessionReadUsecaseError>),
    History(Box<crate::usecase::agent_session::AgentSessionHistoryQueryError>),
    Providers(Box<crate::usecase::agent_session::ProviderAvailabilityUsecaseError>),
    Repository(Box<crate::usecase::repository_error::UsecaseError>),
    RepositoryState(Box<crate::usecase::repository_state::error::RepositoryStateError>),
    GitHost(Box<crate::domain::git_host::GitHostError>),
    Watcher(Box<crate::usecase::watcher::UsecaseError>),
    Subscription(Box<crate::usecase::state_subscription::SubscriptionError>),
    Code(Box<crate::usecase::code_error::CodeUsecaseError>),
    Review(Box<crate::domain::comment::Error>),
    AppConfig(Box<crate::usecase::app_config::error::UsecaseError>),
    Notion(Box<crate::usecase::notion::error::NotionUsecaseError>),
    Editor(Box<crate::domain::external_editor::EditorError>),
    HookHealth(Box<crate::usecase::provider_lifecycle::ProviderHookHealthUsecaseError>),
    Technical(Box<TechnicalFailure>),
    WorkspaceState(Box<crate::domain::workspace_state::WorkspaceStateError>),
}
impl From<crate::usecase::terminal_surface::error::UsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::terminal_surface::error::UsecaseError) -> Self {
        Self::Terminal(Box::new(error))
    }
}
impl From<crate::usecase::code_error::CodeUsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::code_error::CodeUsecaseError) -> Self {
        Self::Code(Box::new(error))
    }
}
impl From<crate::domain::comment::Error> for StateReadFailure {
    fn from(error: crate::domain::comment::Error) -> Self {
        Self::Review(Box::new(error))
    }
}
impl From<crate::usecase::app_config::error::UsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::app_config::error::UsecaseError) -> Self {
        Self::AppConfig(Box::new(error))
    }
}
impl From<crate::usecase::notion::error::NotionUsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::notion::error::NotionUsecaseError) -> Self {
        Self::Notion(Box::new(error))
    }
}
impl From<crate::domain::external_editor::EditorError> for StateReadFailure {
    fn from(error: crate::domain::external_editor::EditorError) -> Self {
        Self::Editor(Box::new(error))
    }
}
impl From<crate::usecase::provider_lifecycle::ProviderHookHealthUsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::provider_lifecycle::ProviderHookHealthUsecaseError) -> Self {
        Self::HookHealth(Box::new(error))
    }
}
impl From<crate::domain::workflow::WorkflowError> for StateReadFailure {
    fn from(error: crate::domain::workflow::WorkflowError) -> Self {
        Self::Workflow(Box::new(error))
    }
}
impl From<crate::usecase::agent_session::AgentSessionReadUsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::agent_session::AgentSessionReadUsecaseError) -> Self {
        Self::Session(Box::new(error))
    }
}
impl From<crate::usecase::agent_session::AgentSessionHistoryQueryError> for StateReadFailure {
    fn from(error: crate::usecase::agent_session::AgentSessionHistoryQueryError) -> Self {
        Self::History(Box::new(error))
    }
}
impl From<crate::usecase::agent_session::ProviderAvailabilityUsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::agent_session::ProviderAvailabilityUsecaseError) -> Self {
        Self::Providers(Box::new(error))
    }
}
impl From<crate::usecase::repository_error::UsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::repository_error::UsecaseError) -> Self {
        Self::Repository(Box::new(error))
    }
}
impl From<crate::usecase::repository_state::error::RepositoryStateError> for StateReadFailure {
    fn from(error: crate::usecase::repository_state::error::RepositoryStateError) -> Self {
        Self::RepositoryState(Box::new(error))
    }
}
impl From<crate::domain::git_host::GitHostError> for StateReadFailure {
    fn from(error: crate::domain::git_host::GitHostError) -> Self {
        Self::GitHost(Box::new(error))
    }
}
impl From<crate::usecase::watcher::UsecaseError> for StateReadFailure {
    fn from(error: crate::usecase::watcher::UsecaseError) -> Self {
        Self::Watcher(Box::new(error))
    }
}
impl From<crate::usecase::state_subscription::SubscriptionError> for StateReadFailure {
    fn from(error: crate::usecase::state_subscription::SubscriptionError) -> Self {
        Self::Subscription(Box::new(error))
    }
}
impl From<TechnicalFailure> for StateReadFailure {
    fn from(error: TechnicalFailure) -> Self {
        Self::Technical(Box::new(error))
    }
}
impl From<crate::domain::workspace_state::WorkspaceStateError> for StateReadFailure {
    fn from(error: crate::domain::workspace_state::WorkspaceStateError) -> Self {
        Self::WorkspaceState(Box::new(error))
    }
}
impl StateReadError {
    pub fn from_error<E: std::fmt::Display>(error: E) -> Self
    where
        StateReadFailure: From<E>,
    {
        let message = error.to_string();
        Self {
            source: error.into(),
            message,
        }
    }
}
fn error<E: std::fmt::Debug>(e: E) -> StateReadError
where
    StateReadFailure: From<E>,
{
    let message = format!("{e:?}");
    StateReadError {
        source: e.into(),
        message,
    }
}

#[derive(Clone)]
pub struct WorkspaceStateReads {
    pub pull_request: Arc<crate::usecase::git_host::PullRequestUsecase>,
    pub daemon: crate::usecase::daemon::DaemonUsecase,
    pub repository: Arc<GitUsecase>,
    pub repository_config: Arc<RepositoryConfigUsecase>,
    pub workflow: Arc<WorkflowUsecase>,
    pub workspaces: Arc<WorkspaceListUsecase>,
    pub sessions: Arc<AgentSessionReadUsecase>,
    /// Session の配信の購読を受けて、AgentSession を使える状態にする。
    pub session_openings: Arc<crate::usecase::agent_session::AgentSessionOpeningUsecase>,
    pub history: Arc<AgentSessionHistoryReadUsecase>,
    pub providers: Arc<ProviderAvailabilityUsecase>,
    pub git_host: Arc<GitHostUsecase>,
    pub workspace_state: Arc<dyn WorkspaceStateRepository>,
    pub review: Arc<ReviewUsecase>,
    pub comments: Arc<ReviewCommentUsecase>,
    pub session_comments: Arc<crate::usecase::comment::SessionReviewUsecase>,
    pub data_dir: PathBuf,
    pub review_comments_dir: PathBuf,
    pub workflows_dir: PathBuf,
    pub app_config: Arc<crate::usecase::app_config::AppConfigUsecase>,
    pub notion: Arc<crate::usecase::notion::usecase::NotionUsecase>,
    pub editor_settings: Arc<dyn crate::domain::external_editor::EditorSettingsGateway>,
    pub editor_scanner: Arc<dyn crate::domain::external_editor::InstalledEditorGateway>,
    pub usage: Arc<crate::usecase::provider_usage::ProviderUsageUsecase>,
    pub hook_health: Arc<crate::usecase::provider_lifecycle::ProviderHookHealthReadUsecase>,
}

impl WorkspaceStateReads {
    pub(crate) async fn read_workspace_state(
        workflow: &WorkflowUsecase,
        repository: &dyn WorkspaceStateRepository,
        name: &str,
        path: &str,
    ) -> Result<StateValue, StateReadError> {
        let (version, state, failures, migration_failure) = workflow
            .load_workspace_state(repository, name, path)
            .await
            .map_err(error)?;
        Ok(StateValue::WorkspaceState(
            version,
            state,
            failures,
            migration_failure,
        ))
    }

    pub async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        use SubscriptionTarget as T;
        match target {
            T::ExecutionOverview => {
                return self
                    .workflow
                    .execution_overview()
                    .await
                    .map(StateValue::ExecutionOverview)
                    .map_err(error);
            }
            T::DaemonInfo => return Ok(StateValue::DaemonInfo(self.daemon.info().await)),
            T::WorkflowExecution(id) => {
                return self
                    .workflow
                    .get_execution_state(id)
                    .await
                    .map(StateValue::WorkflowExecution)
                    .map_err(error)
            }
            T::NodeArtifact(id) => {
                return self
                    .workflow
                    .get_workspace_node_artifact(id)
                    .await
                    .map(StateValue::WorkflowOutput)
                    .map_err(error);
            }
            T::WorkflowOutput(id, node) => {
                return match self.workflow.get_output(id, node).await {
                    Ok(artifact) => Ok(StateValue::WorkflowOutput(artifact)),
                    Err(crate::domain::workflow::WorkflowError::NotFound(_)) => {
                        Ok(StateValue::WorkflowOutputTreeNotFound)
                    }
                    Err(failure) => Err(error(failure)),
                };
            }
            T::ReviewSessionThreads(id, filter) => {
                return self
                    .session_comments
                    .list_session_threads(self.data_dir.clone(), id, filter.clone())
                    .await
                    .map(StateValue::ReviewSessionThreads)
                    .map_err(error);
            }
            T::ReviewWorktreeThreads(path, filter) => {
                return self
                    .session_comments
                    .list_worktree_threads(self.data_dir.clone(), path, filter.clone())
                    .await
                    .map(StateValue::ReviewThreads)
                    .map_err(error);
            }
            T::ReviewSessionThread(id, thread) => {
                return self
                    .session_comments
                    .get_thread(self.data_dir.clone(), id, thread.clone())
                    .await
                    .map(StateValue::ReviewSessionThread)
                    .map_err(error);
            }
            T::ReviewSessionThreadHistory(id, thread) => {
                return self
                    .session_comments
                    .history(self.data_dir.clone(), id, thread.clone())
                    .await
                    .map(StateValue::ReviewSessionThreadHistory)
                    .map_err(error);
            }
            T::SessionTab(id) => {
                let session = self.sessions.get(id).await.map_err(error)?;
                let node = match &session {
                    Some((item, _)) => self
                        .workflow
                        .get_session_node_detail(item)
                        .await
                        .map_err(error)?,
                    None => None,
                };
                let session = session.map(|(item, availability)| {
                    SessionTabSession::observed(item, availability, &self.session_openings)
                });
                return Ok(StateValue::SessionTab {
                    session,
                    node: node.map(Box::new),
                });
            }
            T::SessionHistory(path, count, search) => {
                return self
                    .history
                    .list(AgentSessionHistoryRequest {
                        worktree_path: path.clone(),
                        visible_count: *count,
                        search: search.clone(),
                    })
                    .await
                    .map(StateValue::SessionHistory)
                    .map_err(error)
            }
            T::ArchivedHistory(path, search) => {
                return self
                    .workflow
                    .workspace_tree(path)
                    .await
                    .map(|tree| StateValue::ArchivedHistory(tree.archived_history(search.as_ref())))
                    .map_err(error)
            }
            T::WorkspaceState(name, path) => {
                return Self::read_workspace_state(
                    &self.workflow,
                    self.workspace_state.as_ref(),
                    name,
                    path,
                )
                .await;
            }
            T::RepositoryGroupState(path) => {
                return Ok(StateValue::RepositoryGroupState(
                    crate::usecase::workspace_state::usecase::load_repository_group_state(
                        self.workspace_state.as_ref(),
                        path,
                    )
                    .await
                    .map_err(error)?,
                ));
            }
            T::Workspaces => {
                return Ok(StateValue::Workspaces(
                    self.workspaces.read().await.map_err(error)?,
                ))
            }
            T::NodeDetail(p, id) => {
                return Ok(StateValue::NodeDetail(
                    self.workflow
                        .get_workspace_node_detail(p, id)
                        .await
                        .map_err(error)?,
                ))
            }
            T::Workflows(worktree) => {
                return Ok(StateValue::Workflows(
                    self.workflow
                        .list_workflow_summaries(worktree.as_deref())
                        .await
                        .map_err(error)?,
                ))
            }
            T::WorkflowNames(worktree) => {
                return Ok(StateValue::WorkflowNames(
                    self.workflow
                        .list_workflow_names(worktree)
                        .await
                        .map_err(error)?,
                ))
            }
            T::Workflow(worktree, name) => {
                return Ok(StateValue::Workflow(
                    self.workflow
                        .get_workflow(worktree.as_deref(), name)
                        .await
                        .map_err(error)?,
                ))
            }
            T::Prompts(worktree, kind) => {
                return Ok(StateValue::Prompts(
                    self.workflow
                        .list_prompts(worktree.as_deref(), *kind)
                        .await
                        .map_err(error)?,
                ))
            }
            T::PromptFile(worktree, kind, path) => {
                return Ok(StateValue::PromptFile(
                    self.workflow
                        .get_prompt(worktree.as_deref(), *kind, path)
                        .await
                        .map_err(error)?,
                ))
            }
            T::Diagnostics(worktree) => {
                return Ok(StateValue::Diagnostics(
                    self.workflow
                        .diagnose_all(
                            crate::domain::workflow::WorkflowDiagnosticsTarget::new(
                                None,
                                worktree.clone(),
                            )
                            .map_err(error)?,
                        )
                        .await
                        .map_err(error)?,
                ))
            }
            T::RepositoryLayer(worktree) => {
                return Ok(StateValue::RepositoryLayer(
                    self.workflow
                        .repository_layer(worktree)
                        .await
                        .map_err(error)?,
                ))
            }
            T::CheckLog(path, job) => {
                return Ok(StateValue::CheckLog(
                    self.pull_request.check_log(path, *job).await.map_err(|e| {
                        error(crate::usecase::repository_error::UsecaseError::from(e))
                    })?,
                ))
            }
            T::ProviderUsage => return Ok(StateValue::ProviderUsage(self.usage.snapshot())),
            T::ProviderHookHealth => {
                return Ok(StateValue::ProviderHookHealth(
                    self.hook_health.warnings().await.map_err(error)?,
                ))
            }
            _ => {}
        }
        self.read_blocking(target)
    }

    pub(crate) fn read_blocking(
        &self,
        target: &SubscriptionTarget,
    ) -> Result<StateValue, StateReadError> {
        use SubscriptionTarget as T;
        Ok(match target {
            T::Providers => StateValue::Providers(
                self.providers
                    .available_providers()
                    .map_err(error)?
                    .into_iter()
                    .map(AgentSessionProviderDto::from)
                    .collect(),
            ),
            T::Branches(p, excluded) => StateValue::Branches(
                self.repository
                    .list_branches(p)
                    .map_err(error)?
                    .into_iter()
                    .filter(|branch| branch.is_base_candidate(excluded.as_deref()))
                    .map(Into::into)
                    .collect(),
            ),
            T::Directory(path, directory) => StateValue::Directory(
                self.review
                    .directory_entries(path, directory)
                    .map_err(error)?,
            ),
            T::FilteredFiles(path, filter) => {
                StateValue::FilteredFiles(self.review.filtered_files(path, filter).map_err(error)?)
            }
            T::FileTab(path, file, base) => StateValue::FileTab(
                self.review
                    .get_file_tab_view(path, file, base.as_str())
                    .map_err(error)?,
            ),
            T::SourceControl(path, search) => {
                let scan = self.review.status_scan(path).map_err(error)?;
                StateValue::SourceControl(
                    self.repository
                        .worktree_status(path, scan)
                        .map_err(error)?
                        .searching(search.clone()),
                    self.repository.line_changes(path).map_err(error)?,
                )
            }
            T::FileThreads(path, file) => {
                let threads = self
                    .comments
                    .list_threads(
                        &self.data_dir,
                        path,
                        Some(crate::domain::comment::ReviewThreadFilter {
                            file: Some(file.clone()),
                            ..Default::default()
                        }),
                        crate::domain::comment::Author::human(),
                    )
                    .map_err(error)?;
                StateValue::FileThreads(threads)
            }
            T::ReviewThreads(name, base, requested) => {
                let threads = self
                    .comments
                    .list_threads(
                        &self.data_dir,
                        name,
                        None,
                        crate::domain::comment::Author::human(),
                    )
                    .map_err(error)?;
                StateValue::ThreadExcerpts(
                    self.review
                        .threads_with_excerpts(name, *base, threads, requested),
                )
            }
            T::DesktopSettings => {
                StateValue::DesktopSettings(self.app_config.desktop_settings().map_err(error)?)
            }
            T::Issues(request) => StateValue::Issues(
                self.git_host
                    .issues(request)
                    .ok_or_else(|| error(super::SubscriptionError::UnknownTarget))?,
            ),
            T::IssueOptions(path) => StateValue::IssueOptions(
                self.git_host
                    .issue_options(path)
                    .ok_or_else(|| error(super::SubscriptionError::UnknownTarget))?,
            ),
            T::NotionTasks(request) => StateValue::NotionTasks(
                self.notion
                    .cached_tasks(request)
                    .ok_or_else(|| error(super::SubscriptionError::UnknownTarget))?,
            ),
            T::NotionLabelOptions(path) => StateValue::NotionLabelOptions(
                self.notion
                    .cached_label_options(path)
                    .ok_or_else(|| error(super::SubscriptionError::UnknownTarget))?,
            ),
            T::NotionConfig(p) => {
                StateValue::NotionConfig(self.notion.get_config(p).map_err(error)?)
            }
            T::ProviderAvailability => {
                StateValue::ProviderAvailability(self.providers.snapshot_dto().map_err(error)?)
            }
            T::ExternalEditor => StateValue::ExternalEditor(
                crate::usecase::external_editor::dto::ExternalEditorState {
                    selected: crate::usecase::external_editor::open_usecase::get_external_editor(
                        self.editor_settings.as_ref(),
                    )
                    .map_err(error)?,
                    editors: crate::usecase::external_editor::detect_usecase::detect_editors(
                        self.editor_scanner.as_ref(),
                    )
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                },
            ),
            T::AvailableBranches(path, search) => StateValue::BranchStatus(
                self.repository
                    .list_branches_with_worktree(path)
                    .map_err(error)?
                    .into_iter()
                    .filter(|(branch, has_worktree)| branch.can_create_worktree(*has_worktree))
                    .filter(|(branch, _)| {
                        search
                            .as_ref()
                            .is_none_or(|term| term.matches(&branch.name))
                    })
                    .collect(),
            ),
            T::WorktreeBases(path) => {
                let (branches, default_branch) =
                    self.repository.worktree_bases(path).map_err(error)?;
                StateValue::WorktreeBases(branches, default_branch)
            }
            T::ReleashBase(p) => {
                StateValue::ReleashBase(self.repository_config.get_releash_base(p).map_err(error)?)
            }
            T::RepositoryTrust(p) => {
                StateValue::RepositoryTrust(self.app_config.repository_trust(p).map_err(error)?)
            }
            T::TerminalStartupCommand => StateValue::TerminalStartupCommand(
                self.app_config.terminal_startup_command().map_err(error)?,
            ),
            T::WorkflowConfig => {
                StateValue::WorkflowConfig(self.app_config.get_workflow_config().map_err(error)?)
            }
            T::PullRequest(path) => StateValue::PullRequest(
                self.pull_request
                    .read(path)
                    .map_err(|e| error(crate::usecase::repository_error::UsecaseError::from(e)))?,
            ),
            T::PullRequestBases(path) => StateValue::PullRequestBases(
                self.pull_request
                    .bases(path)
                    .map_err(|e| error(crate::usecase::repository_error::UsecaseError::from(e)))?,
            ),
            T::CheckLog(..) => unreachable!("async reads handled above"),
            T::ExecutionOverview
            | T::DaemonInfo
            | T::WorkflowExecution(_)
            | T::WorkflowOutput(..)
            | T::NodeArtifact(_)
            | T::ReviewSessionThreads(..)
            | T::ReviewWorktreeThreads(..)
            | T::ReviewSessionThread(..)
            | T::ReviewSessionThreadHistory(..)
            | T::Terminal(_)
            | T::Workspaces
            | T::Workflows(_)
            | T::WorkflowNames(_)
            | T::Workflow(..)
            | T::Prompts(..)
            | T::PromptFile(..)
            | T::Diagnostics(_)
            | T::RepositoryLayer(_)
            | T::SessionTab(_)
            | T::SessionHistory(..)
            | T::ArchivedHistory(..)
            | T::NodeDetail(_, _)
            | T::ProviderUsage
            | T::ProviderHookHealth
            | T::WorkspaceState(..)
            | T::RepositoryGroupState(_) => {
                unreachable!("async reads handled above")
            }
        })
    }
}

impl WorkspaceStateReads {
    pub async fn refresh_external_blocking(
        &self,
        target: &SubscriptionTarget,
    ) -> Result<(), StateReadError> {
        match target {
            SubscriptionTarget::Issues(request) => {
                self.repository
                    .get_main_repo_path(&request.repo_path)
                    .map_err(error)?;
                self.git_host.refresh_issues(request).await
            }
            SubscriptionTarget::IssueOptions(path) => {
                self.repository.get_main_repo_path(path).map_err(error)?;
                self.git_host.refresh_issue_options(path).await
            }
            SubscriptionTarget::NotionTasks(request) => self.notion.refresh_tasks(request).await,
            SubscriptionTarget::NotionLabelOptions(path) => {
                self.notion.refresh_label_options(path).await
            }
            SubscriptionTarget::Workspaces => self.workspaces.refresh_pull_requests().await,
            SubscriptionTarget::PullRequest(path) => self
                .pull_request
                .refresh(path)
                .await
                .map_err(|e| error(crate::usecase::repository_error::UsecaseError::from(e)))?,
            _ => {}
        }
        Ok(())
    }
}

#[async_trait::async_trait]
pub trait StateSubscriptionRead: Send + Sync {
    /// path `path` が、登録した Repository の worktree かを確かめる。そうでなければ失敗する。
    ///
    /// worktree を対象に定義と PromptFile の層から読む購読の、初回の読み取りが失敗したときに、購読の開始が呼ぶ。
    /// 失敗したときは、購読も監視も始めない。成功したときは、初回の失敗を配信して購読を始め、
    /// 層の変化で読み直す。
    async fn ensure_managed_worktree(&self, _path: &str) -> Result<(), StateReadError> {
        Err(StateReadError::from_error(
            super::SubscriptionError::UnknownTarget,
        ))
    }
    async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError>;
    async fn refresh_external(&self, _target: &SubscriptionTarget) -> Result<(), StateReadError> {
        Ok(())
    }
    async fn refresh_changed(&self, _target: &SubscriptionTarget) -> Result<(), StateReadError> {
        Ok(())
    }
    fn acquire_external(&self, _target: &SubscriptionTarget) {}
    fn release_external(&self, _target: &SubscriptionTarget) {}
    fn repositories(&self) -> Vec<String>;
    fn watch_paths(
        &self,
    ) -> (
        Vec<String>,
        Vec<(String, crate::domain::failure::WorkFailure)>,
    ) {
        (self.repositories(), vec![])
    }
    fn review_comments_dir(&self) -> String {
        String::new()
    }
    fn workflows_dir(&self) -> String {
        String::new()
    }
}

#[async_trait::async_trait]
impl StateSubscriptionRead for WorkspaceStateReads {
    async fn ensure_managed_worktree(&self, path: &str) -> Result<(), StateReadError> {
        self.workflow
            .resolve_worktree_path(path)
            .await
            .map(|_| ())
            .map_err(error)
    }
    async fn read(&self, target: &SubscriptionTarget) -> Result<StateValue, StateReadError> {
        WorkspaceStateReads::read(self, target).await
    }
    async fn refresh_external(&self, target: &SubscriptionTarget) -> Result<(), StateReadError> {
        self.refresh_external_blocking(target).await
    }
    async fn refresh_changed(&self, target: &SubscriptionTarget) -> Result<(), StateReadError> {
        if let SubscriptionTarget::PullRequest(path) = target {
            self.pull_request
                .refresh_if_needed(path)
                .await
                .map_err(|e| error(crate::usecase::repository_error::UsecaseError::from(e)))?;
        }
        Ok(())
    }
    fn acquire_external(&self, target: &SubscriptionTarget) {
        match target {
            SubscriptionTarget::Issues(request) => self.git_host.acquire_issues(request),
            SubscriptionTarget::IssueOptions(path) => self.git_host.acquire_issue_options(path),
            SubscriptionTarget::NotionTasks(request) => self.notion.acquire_tasks(request),
            SubscriptionTarget::NotionLabelOptions(path) => self.notion.acquire_label_options(path),
            SubscriptionTarget::PullRequest(path) => self.pull_request.acquire(path),
            _ => {}
        }
    }
    fn release_external(&self, target: &SubscriptionTarget) {
        match target {
            SubscriptionTarget::Issues(request) => self.git_host.release_issues(request),
            SubscriptionTarget::IssueOptions(path) => self.git_host.release_issue_options(path),
            SubscriptionTarget::NotionTasks(request) => self.notion.release_tasks(request),
            SubscriptionTarget::NotionLabelOptions(path) => self.notion.release_label_options(path),
            SubscriptionTarget::PullRequest(path) => self.pull_request.release(path),
            _ => {}
        }
    }
    fn repositories(&self) -> Vec<String> {
        self.workspaces.watch_paths().0
    }
    fn watch_paths(
        &self,
    ) -> (
        Vec<String>,
        Vec<(String, crate::domain::failure::WorkFailure)>,
    ) {
        self.workspaces.watch_paths()
    }
    fn review_comments_dir(&self) -> String {
        self.review_comments_dir.to_string_lossy().into_owned()
    }
    fn workflows_dir(&self) -> String {
        self.workflows_dir.to_string_lossy().into_owned()
    }
}

impl std::fmt::Display for StateReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for StateReadError {}

#[cfg(test)]
#[path = "reads_test.rs"]
mod reads_tests;
