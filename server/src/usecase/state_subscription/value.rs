use crate::domain::agent_session::aggregates::{AgentSessionAccess, AgentSessionAvailability};
use crate::usecase::{
    agent_session::{
        AgentSessionHistoryPageDto, AgentSessionItemDto, AgentSessionLifecycleUsecaseError,
        AgentSessionOpeningUsecase,
    },
    provider_dto::AgentSessionProviderDto,
    repository_dto::BranchDto,
    workflow::WorkspaceNodeDetailDto,
    workspace_tree::WorkspaceList,
};

/// Session のタブに配信する AgentSession。
///
/// プロセスが居るか（`availability`）と、利用者が使えるか（`access`）を、1 回の観測から決めた組として持つ。
/// 作るのは [`Self::observed`] だけである。`access` は、渡された `availability` から、試みの記録が決める
/// （`AgentSessionOpeningUsecase::access`）。食い違う 2 つの値を持つ組は、作れない。
/// Session のタブが出すものと、Terminal の扱いは、`access` で決める。
#[derive(Debug, Clone, PartialEq)]
pub struct SessionTabSession {
    item: AgentSessionItemDto,
    availability: AgentSessionAvailability,
    access: AgentSessionAccess<AgentSessionLifecycleUsecaseError>,
}

impl SessionTabSession {
    /// AgentSession `item` と、観測した `availability` から、配信する値を作る。
    pub fn observed(
        item: AgentSessionItemDto,
        availability: AgentSessionAvailability,
        openings: &AgentSessionOpeningUsecase,
    ) -> Self {
        let access = openings.access(&item.id, availability);
        Self {
            item,
            availability,
            access,
        }
    }

    pub fn item(&self) -> &AgentSessionItemDto {
        &self.item
    }

    /// プロセスが居るか。
    pub fn availability(&self) -> AgentSessionAvailability {
        self.availability
    }

    /// 利用者が使えるか。
    pub fn access(&self) -> &AgentSessionAccess<AgentSessionLifecycleUsecaseError> {
        &self.access
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StateValue {
    DaemonInfo(crate::domain::daemon::DaemonInfo),
    Terminal(crate::usecase::terminal_surface::application::TerminalSurfaceStreamItem),
    RepositoryGroupState(bool),
    Workspaces(WorkspaceList),
    /// 全 worktree の実行木の一覧と集約状態。
    ExecutionOverview(
        (
            Vec<crate::domain::workspace_tree::WorkspaceTree>,
            Vec<(String, crate::domain::workflow::WorkflowError)>,
        ),
    ),
    NodeDetail(Option<WorkspaceNodeDetailDto>),
    SessionTab {
        /// AgentSession が無いときは None である。
        session: Option<SessionTabSession>,
        node: Option<Box<(crate::domain::workspace_tree::WorkspaceTreeNode, bool)>>,
    },
    SessionHistory(AgentSessionHistoryPageDto),
    /// Archive 済みの実行。時刻の新しい順に並ぶ。
    ArchivedHistory(Vec<crate::domain::workspace_tree::ArchivedExecution>),
    Providers(Vec<AgentSessionProviderDto>),
    Branches(Vec<BranchDto>),
    /// ブランチと、その worktree があるか。
    BranchStatus(Vec<(crate::domain::git::Branch, bool)>),
    /// 新しい worktree のブランチを作る元にできるブランチと、デフォルトブランチ。
    WorktreeBases(Vec<crate::domain::git::Branch>, Option<String>),
    /// open の Issue の一覧の、先頭から求めた件数までの部分。
    Issues(crate::usecase::fetched::Fetched<crate::domain::git_host::IssuePage>),
    /// Issue の絞り込みの選択肢。
    IssueOptions(crate::usecase::fetched::Fetched<crate::domain::git_host::IssueOptions>),
    /// worktree のブランチの PR。
    PullRequest(crate::usecase::fetched::Fetched<crate::domain::git_host::BranchPullRequest>),
    /// PR の base に選べるブランチ。
    PullRequestBases(crate::domain::git_host::PullRequestBases),
    /// GitHub Actions の job のログの全体。
    CheckLog(crate::usecase::fetched::Fetched<String>),
    NotionTasks(
        crate::usecase::fetched::Fetched<
            crate::domain::notion::NotionTaskPage,
            crate::usecase::notion::error::NotionUsecaseError,
        >,
    ),
    NotionLabelOptions(
        crate::usecase::fetched::Fetched<
            Vec<crate::domain::notion::NotionLabelOption>,
            crate::usecase::notion::error::NotionUsecaseError,
        >,
    ),
    WorkspaceState(
        crate::domain::local_event::StreamVersion,
        Option<crate::domain::workspace_state::WorkspaceState>,
        Vec<crate::usecase::workspace_tree::query_service::SessionNodeResolutionFailureDto>,
        Option<crate::domain::workspace_state::WorkspaceStateError>,
    ),
    Directory(Vec<crate::usecase::directory_query::DirectoryEntryDto>),
    FilteredFiles(crate::domain::code::value_objects::file_list::FilteredFiles),
    FileTab(crate::usecase::code_dto::FileTabViewDto),
    /// worktree の Git の状態と、表示に使う変更の行数。
    SourceControl(
        crate::domain::git::WorktreeStatus,
        crate::domain::git::LineChanges,
    ),
    FileThreads(Vec<crate::domain::comment::Thread>),
    ReviewThreads(Vec<crate::domain::comment::Thread>),
    /// Thread と、その対象の行の差分。差分を読めなかった Thread は、その失敗を持つ。
    ThreadExcerpts(
        Vec<(
            crate::domain::comment::Thread,
            Result<Vec<crate::domain::comment::ExcerptLine>, crate::domain::failure::WorkFailure>,
        )>,
    ),
    WorkflowExecution(Option<crate::domain::workflow::ExecutionTree>),
    /// Node が最後に出した Artifact。Artifact がまだ無いときは None。
    WorkflowOutput(Option<crate::domain::workflow::Artifact>),
    /// Artifact を読もうとした実行木が無い。
    WorkflowOutputTreeNotFound,
    ReviewSessionThreads(Option<Vec<crate::domain::comment::Thread>>),
    ReviewSessionThread(Option<crate::domain::comment::Thread>),
    ReviewSessionThreadHistory(Option<Vec<crate::domain::comment::ReviewHistoryEntry>>),
    /// 目録の定義と、その定義の実行が続いているか。
    Workflows(Vec<(crate::domain::workflow::WorkflowDefinition, bool)>),
    /// 起動する workflow を選ぶための、workflow の名前。
    WorkflowNames(Vec<String>),
    /// 定義と、その定義の Diagnostic。
    Workflow(
        Option<(
            crate::domain::workflow::WorkflowDefinition,
            Vec<crate::domain::workflow::value_objects::diagnostic::DiagnosticItem>,
        )>,
    ),
    Prompts(Vec<crate::domain::workflow::services::prompt_loading::ReferencedPrompt>),
    PromptFile(Option<crate::domain::workflow::services::prompt_loading::ReferencedPrompt>),
    Diagnostics(crate::domain::workflow::value_objects::diagnostic::DiagnosticReport),
    /// worktree のリポジトリの層。サーバがその層を読むかは `RepositoryLayer::usage` が決める。
    RepositoryLayer(crate::domain::workflow::RepositoryLayer),
    /// 登録した Repository の信用。
    RepositoryTrust(crate::domain::workflow::RepositoryTrust),
    DesktopSettings(crate::domain::app_config::AppConfig),
    NotionConfig(Option<crate::usecase::notion::usecase::NotionRepoConfigDto>),
    ProviderAvailability(crate::usecase::agent_session::ProviderAvailabilitySnapshotDto),
    ExternalEditor(crate::usecase::external_editor::dto::ExternalEditorState),
    ReleashBase(Option<String>),
    TerminalStartupCommand(String),
    WorkflowConfig(crate::domain::app_config::value_objects::WorkflowConfig),
    ProviderUsage(Vec<crate::usecase::provider_usage::ProviderUsageDto>),
    ProviderHookHealth(crate::usecase::provider_lifecycle::ProviderHookHealthReadResult),
}
