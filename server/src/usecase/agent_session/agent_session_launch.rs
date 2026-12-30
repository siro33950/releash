use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use futures_util::future::{BoxFuture, FutureExt, Shared};
use tokio::sync::{watch, Mutex, OwnedMutexGuard};

use crate::domain::agent_session::aggregates::{
    AgentSessionTreeLocation, ManagedPtyPresence, ResolvedProviderExecutable,
};
use crate::domain::agent_session::repository::VersionedAgentSession;
use crate::domain::agent_session::{
    AgentSessionHistoryGateway, AgentSessionHistoryGatewayError, InitialSessionLaunch,
    ProviderAgentLaunchGateway, ProviderAgentTerminalGateway, ProviderAgentTerminalGatewayError,
    ProviderAvailabilityReader, ProviderLaunchTarget, ProviderSessionLaunch,
};
use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderKind, ProviderLifecycleScope, ProviderLifecycleSlotId,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::provider_lifecycle::{
    ProviderHookHealthUsecase, ProviderLifecycleUsecase, ProviderLifecycleUsecaseError,
};

use super::{AgentSessionCreateRequest, AgentSessionUsecase, AgentSessionUsecaseError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionLaunchRequest {
    pub workspace: WorkspaceIdentity,
    pub worktree_path: String,
    pub provider: ProviderKind,
    pub rows: u16,
    pub cols: u16,
    pub caller_request_id: String,
    /// Session のタブを開く pane の ID。指定が無ければ `None`。
    pub pane: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionHistoryResumeRequest {
    pub workspace: WorkspaceIdentity,
    pub worktree_path: String,
    pub provider: ProviderKind,
    pub provider_session_id: String,
    pub rows: u16,
    pub cols: u16,
    pub caller_request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionHistoryResumeOutcome {
    Open(VersionedAgentSession),
    Paused(VersionedAgentSession),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionLaunchUsecaseError {
    Technical(crate::domain::failure::TechnicalFailure),
    Store(crate::domain::failure::StorageFailure),
    ProviderUnavailable,
    InvalidInput,
    Conflict(crate::domain::failure::StorageFailure),
    StorageUnavailable,
    Launch(crate::domain::agent_session::ProviderAgentLaunchGatewayError),
    Terminal(crate::domain::agent_session::ProviderAgentTerminalGatewayError),
    Corrupt,
    /// 履歴から選んだ会話の再開で、後始末か、起こしたことの記録が失敗した。中身は再開の手順の失敗そのもの。
    Resume(super::AgentSessionLifecycleUsecaseError),
}

impl AgentSessionLaunchUsecaseError {
    pub(crate) fn technical_failure(&self) -> Option<&crate::domain::failure::TechnicalFailure> {
        match self {
            Self::Resume(error) => error.technical_failure(),
            Self::Technical(failure)
            | Self::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(failure),
            )
            | Self::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(failure),
            ) => Some(failure),
            Self::Store(_)
            | Self::ProviderUnavailable
            | Self::InvalidInput
            | Self::Conflict(_)
            | Self::StorageUnavailable
            | Self::Corrupt
            | Self::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::InvalidInput,
            )
            | Self::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::NotFound(_)
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::InvalidOperation(
                    _,
                )
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::StaleAttachment
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::OwnerConflict,
            ) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartedExecutionTreeRegistrationError {
    Store(crate::domain::failure::StorageFailure),
    Unavailable,
    Corrupt,
}

pub trait WorktreeMutationAdmission: Send + Sync {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        crate::domain::workflow::WorkflowError,
    >;
}

#[async_trait::async_trait]
pub trait StartedExecutionTreeRegistrar: Send + Sync {
    async fn register_started_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), StartedExecutionTreeRegistrationError>;
}

pub trait AgentSessionLaunchExecutionTrees:
    StartedExecutionTreeRegistrar + WorktreeMutationAdmission
{
}
impl<T: StartedExecutionTreeRegistrar + WorktreeMutationAdmission> AgentSessionLaunchExecutionTrees
    for T
{
}

/// プロセスが居ない Session を起こす手順（[`AgentSessionExecutionTreeLifecycle::resume_session`]）で、
/// 実行木の usecase が行ったこと。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionResumeOutcome {
    /// 実行木は何もしていない（`SessionResumeOwner::AgentSession`）。呼び出し元が、AgentSession に起こさせる。
    LeftToAgentSession,
    /// 実行木が、同じ会話で起こした。
    ConversationResumed,
    /// 実行木が、Session をいま使っている NodeExecution を、新しい attempt `restarted` に置き換えた。
    /// 新しい attempt の起動は、失敗を記録していない。
    AttemptRestarted {
        restarted: crate::domain::workflow::NodeExecutionId,
    },
    /// 実行木が、Session をいま使っている NodeExecution を、新しい attempt に置き換えたが、新しい attempt の
    /// 起動を終えられなかったか、起動の失敗を記録した。`failure` は、その失敗である。
    AttemptNotStarted {
        failure: crate::domain::workflow::WorkflowError,
    },
}

/// AgentSession の usecase が使う、実行木の usecase（`WorkflowRuntimeUsecase`）の口。
///
/// usecase の構造体を trait で抽象化したものである（docs/architecture/USECASE.md「DI への組み込み」）。
/// 実行木の usecase は AgentSession の usecase を使うので、逆向きに構造体を直接持てないためである。
#[async_trait::async_trait]
pub trait AgentSessionExecutionTreeLifecycle: WorktreeMutationAdmission {
    async fn lock_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, crate::domain::workflow::WorkflowError>;

    async fn restore_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), crate::domain::workflow::WorkflowError>;

    /// 実行木 `tree_id` の、プロセスが居ない Session `session_id` を起こす。
    ///
    /// 手順を組み立てるのは実行木の usecase である（`WorkflowRuntimeUsecase::resume_session`）。
    /// 実行木は、操作を受け付ける時点で、その Session をいま使っている NodeExecution を引く。
    /// その NodeExecution について、同じ会話で起こすか、新しい attempt を作るかを決める。
    /// どちらもできないときは、実行木の失敗を返す。失敗で返るのは、新しい attempt に置き換える前の失敗だけである。
    /// 返すのは、実行木が行ったことである。`LeftToAgentSession` のときは、実行木は何もしていない。
    /// 呼び出し元が、AgentSession に起こさせる。`AttemptRestarted` は、実行木が、新しい attempt の起動の失敗を
    /// 記録していないときだけ返る。新しい attempt に置き換えた後で、起動を終えられなかったときと、起動の失敗を
    /// 記録したときは、その失敗を入れた `AttemptNotStarted` を返す。
    /// 新しい attempt に置き換えたときは、置き換えた Session の停止を記録し終えてから戻る。
    async fn resume_session(
        &self,
        tree_id: &str,
        session_id: &str,
    ) -> Result<SessionResumeOutcome, crate::domain::workflow::WorkflowError>;

    /// 実行木 `tree_id` の Session が、会話が始まる前の異常終了で止まったことを知らせる。
    /// `exit` は、その Session の AgentSession が下した判定である。
    ///
    /// 実行木の usecase は、その Session をいま使っている NodeExecution を、待機の後で起動し直す
    /// （`WorkflowRuntimeUsecase::restart_after_abnormal_exit`）。起動し直すかは実行木が決める。
    /// 待機と起動し直しは別の task で進み、この呼び出しはそれを待たない。実行木の操作の排他と、
    /// Session の操作の排他を持ったまま呼んでよい。
    /// 起動し直さないと決めたことと、起動し直しの失敗は、呼び出し元に返さない。失敗は task が記録する。
    /// 失敗で返るのは、起動し直しを頼めなかった失敗だけである。実行木の usecase に届かなかったときが、
    /// これに当たる。
    fn schedule_restart_after_abnormal_exit(
        &self,
        tree_id: &str,
        exit: crate::domain::agent_session::aggregates::AbnormalExitBeforeConversation,
    ) -> Result<(), crate::domain::workflow::WorkflowError>;
}

#[derive(Clone)]
pub struct ProviderAgentRuntime {
    pub(super) availability: Arc<dyn ProviderAvailabilityReader>,
    pub(super) launch_gateway: Arc<dyn ProviderAgentLaunchGateway>,
    pub(super) terminal: Arc<dyn ProviderAgentTerminalGateway>,
}

impl ProviderAgentRuntime {
    pub fn new(
        availability: Arc<dyn ProviderAvailabilityReader>,
        launch_gateway: Arc<dyn ProviderAgentLaunchGateway>,
        terminal: Arc<dyn ProviderAgentTerminalGateway>,
    ) -> Self {
        Self {
            availability,
            launch_gateway,
            terminal,
        }
    }
}

impl std::fmt::Display for AgentSessionLaunchUsecaseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Terminal(error) => error.fmt(formatter),
            _ => write!(formatter, "{self:?}"),
        }
    }
}

impl std::error::Error for AgentSessionLaunchUsecaseError {}

impl From<ProviderLifecycleUsecaseError> for AgentSessionLaunchUsecaseError {
    fn from(error: ProviderLifecycleUsecaseError) -> Self {
        map_lifecycle_error(error)
    }
}

type StandaloneLaunchOutcome = Result<String, AgentSessionLaunchUsecaseError>;
type SharedStandaloneLaunch = Shared<BoxFuture<'static, StandaloneLaunchOutcome>>;

const COMPLETED_STANDALONE_LAUNCH_CAPACITY: usize = 128;

fn issue_agent_session_id(
    caller_request_id: &str,
) -> Result<String, AgentSessionLaunchUsecaseError> {
    if caller_request_id.trim().is_empty() {
        return Err(AgentSessionLaunchUsecaseError::InvalidInput);
    }
    crate::domain::agent_session::launch_resource_id("agent-session", caller_request_id)
        .ok_or(AgentSessionLaunchUsecaseError::InvalidInput)
}

fn issue_lifecycle_slot_id(
    caller_request_id: &str,
) -> Result<ProviderLifecycleSlotId, AgentSessionLaunchUsecaseError> {
    let id = crate::domain::agent_session::launch_resource_id("provider-slot", caller_request_id)
        .ok_or(AgentSessionLaunchUsecaseError::InvalidInput)?;
    ProviderLifecycleSlotId::new(id).map_err(|_| AgentSessionLaunchUsecaseError::Corrupt)
}

#[derive(Default)]
struct StandaloneLaunchRequestRegistry {
    in_flight: HashMap<String, SharedStandaloneLaunch>,
    completed: HashMap<String, StandaloneLaunchOutcome>,
    completion_order: VecDeque<String>,
}

impl StandaloneLaunchRequestRegistry {
    fn recall_completed(&mut self, caller_request_id: &str) -> Option<StandaloneLaunchOutcome> {
        let outcome = self.completed.get(caller_request_id).cloned()?;
        if let Some(position) = self
            .completion_order
            .iter()
            .position(|id| id == caller_request_id)
        {
            if let Some(id) = self.completion_order.remove(position) {
                self.completion_order.push_back(id);
            }
        }
        Some(outcome)
    }

    fn record_completed(&mut self, caller_request_id: String, outcome: StandaloneLaunchOutcome) {
        self.in_flight.remove(&caller_request_id);
        if self
            .completed
            .insert(caller_request_id.clone(), outcome)
            .is_some()
        {
            return;
        }
        self.completion_order.push_back(caller_request_id);
        while self.completion_order.len() > COMPLETED_STANDALONE_LAUNCH_CAPACITY {
            if let Some(evicted) = self.completion_order.pop_front() {
                self.completed.remove(&evicted);
            }
        }
    }
}

pub struct AgentSessionLaunchUsecase {
    session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
    performance: Arc<dyn crate::usecase::telemetry::PerformanceOutput>,
    workspace_trees: Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
    sessions: Arc<AgentSessionUsecase>,
    lifecycle: Arc<ProviderLifecycleUsecase>,
    availability: Arc<dyn ProviderAvailabilityReader>,
    launch_gateway: Arc<dyn ProviderAgentLaunchGateway>,
    terminal: Arc<dyn ProviderAgentTerminalGateway>,
    history: Arc<dyn AgentSessionHistoryGateway>,
    hook_health: Arc<ProviderHookHealthUsecase>,
    execution_trees: Arc<dyn AgentSessionLaunchExecutionTrees>,
    worktrees: Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
    standalone_requests: Mutex<StandaloneLaunchRequestRegistry>,
    pending_workflow_launches: Mutex<HashMap<String, PreparedAgentSessionLaunch>>,
    activated_workflow_launches: Arc<Mutex<HashMap<String, WorkflowLaunchActivation>>>,
    activated: tokio::sync::mpsc::UnboundedSender<LaunchRetention>,
    hook_health_tasks: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>,
}

#[derive(Clone)]
enum WorkflowLaunchActivation {
    Activating(watch::Receiver<bool>),
    Activated(Box<VersionedAgentSession>),
}

struct PreparedAgentSessionLaunch {
    durable: DurableAgentSessionLaunch,
    prepared: crate::domain::agent_session::PreparedProviderLaunch,
    rows: u16,
    cols: u16,
    caller_request_id: String,
    pane: Option<String>,
    /// 起動する Session が後を継ぐ Session。workflow の Node の起動だけが持つ
    /// （`NodeSessionLaunch::succeeded_sessions`）。
    succeeded_sessions: Vec<String>,
}

struct DurableAgentSessionLaunch {
    operation: OwnedMutexGuard<()>,
    created: VersionedAgentSession,
    /// workflow の Node の AgentSession を作ったときに、その AgentSession が作った、用意した Session の値。
    prepared_node: Option<crate::domain::workflow::PreparedNodeSession>,
    armed: ArmedProviderLifecycle,
    executable: ResolvedProviderExecutable,
}

pub struct LaunchRetention {
    launches: Arc<Mutex<HashMap<String, WorkflowLaunchActivation>>>,
    session: String,
}

impl LaunchRetention {
    pub(crate) async fn expire(self) {
        let mut launches = self.launches.lock().await;
        if matches!(
            launches.get(&self.session),
            Some(WorkflowLaunchActivation::Activated(_))
        ) {
            launches.remove(&self.session);
        }
    }
}

impl AgentSessionLaunchUsecase {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        performance: Arc<dyn crate::usecase::telemetry::PerformanceOutput>,
        sessions: Arc<AgentSessionUsecase>,
        lifecycle: Arc<ProviderLifecycleUsecase>,
        provider_runtime: ProviderAgentRuntime,
        history: Arc<dyn AgentSessionHistoryGateway>,
        hook_health: Arc<ProviderHookHealthUsecase>,
        execution_trees: Arc<dyn AgentSessionLaunchExecutionTrees>,
        retention: tokio::sync::mpsc::UnboundedSender<LaunchRetention>,
        workspace_trees: Arc<dyn crate::domain::workspace_tree::WorkspaceTreeRepository>,
        session_tabs: crate::usecase::workspace_state::session_tabs::SessionTabsUsecase,
        worktrees: Arc<dyn crate::domain::workflow::IsolatedWorktreeService>,
    ) -> Self {
        let ProviderAgentRuntime {
            availability,
            launch_gateway,
            terminal,
        } = provider_runtime;
        Self {
            session_tabs,
            workspace_trees,
            activated: retention,
            performance,
            sessions,
            lifecycle,
            availability,
            launch_gateway,
            terminal,
            history,
            hook_health,
            execution_trees,
            worktrees,
            standalone_requests: Mutex::new(StandaloneLaunchRequestRegistry::default()),
            pending_workflow_launches: Mutex::new(HashMap::new()),
            activated_workflow_launches: Arc::new(Mutex::new(HashMap::new())),
            hook_health_tasks: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub async fn launch_standalone_selection(
        self: Arc<Self>,
        request: AgentSessionLaunchRequest,
    ) -> Result<
        (String, crate::domain::workspace_tree::WorkspaceTreeNode),
        AgentSessionLaunchUsecaseError,
    > {
        let id = self.clone().launch_standalone_idempotent(request).await?;
        let session = self
            .sessions
            .find(&id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        let node = self
            .workspace_trees
            .load_node_by_session_id(session.session().workspace(), &id)
            .await
            .map_err(|error| match error {
                crate::domain::local_event::LocalEventQueryError::Technical(error) => {
                    AgentSessionLaunchUsecaseError::Technical(error)
                }
                error => AgentSessionLaunchUsecaseError::Store(error.into()),
            })?
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        Ok((id, node))
    }

    pub async fn resume_history_selection(
        self: &Arc<Self>,
        request: AgentSessionHistoryResumeRequest,
    ) -> Result<
        (String, crate::domain::workspace_tree::WorkspaceTreeNode),
        AgentSessionLaunchUsecaseError,
    > {
        let session = match self.resume_history(request).await? {
            AgentSessionHistoryResumeOutcome::Open(session)
            | AgentSessionHistoryResumeOutcome::Paused(session) => session,
        };
        let id = session.session().id();
        let node = self
            .workspace_trees
            .load_node_by_session_id(session.session().workspace(), id)
            .await
            .map_err(|error| match error {
                crate::domain::local_event::LocalEventQueryError::Technical(error) => {
                    AgentSessionLaunchUsecaseError::Technical(error)
                }
                error => AgentSessionLaunchUsecaseError::Store(error.into()),
            })?
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        Ok((id.to_string(), node))
    }

    pub async fn launch_standalone_idempotent(
        self: Arc<Self>,
        request: AgentSessionLaunchRequest,
    ) -> StandaloneLaunchOutcome {
        let caller_request_id = request.caller_request_id.clone();
        let shared = {
            let mut registry = self.standalone_requests.lock().await;
            if let Some(outcome) = registry.recall_completed(&caller_request_id) {
                return outcome;
            }
            if let Some(shared) = registry.in_flight.get(&caller_request_id) {
                shared.clone()
            } else {
                let usecase = Arc::clone(&self);
                let request_id = caller_request_id.clone();
                let task = tokio::spawn(async move {
                    let outcome =
                        match std::panic::AssertUnwindSafe(usecase.launch_standalone(request))
                            .catch_unwind()
                            .await
                        {
                            Ok(result) => result.map(|created| created.session().id().to_string()),
                            Err(_) => Err(AgentSessionLaunchUsecaseError::Corrupt),
                        };
                    usecase
                        .standalone_requests
                        .lock()
                        .await
                        .record_completed(request_id, outcome.clone());
                    outcome
                });
                let shared = async move {
                    task.await
                        .unwrap_or(Err(AgentSessionLaunchUsecaseError::Corrupt))
                }
                .boxed()
                .shared();
                registry.in_flight.insert(caller_request_id, shared.clone());
                shared
            }
        };
        shared.await
    }

    pub async fn launch_standalone(
        &self,
        request: AgentSessionLaunchRequest,
    ) -> Result<VersionedAgentSession, AgentSessionLaunchUsecaseError> {
        let _workspace = self
            .execution_trees
            .begin_worktree_mutation(request.workspace.as_str())
            .map_err(|error| AgentSessionLaunchUsecaseError::Conflict(error.into()))?;
        let _worktree = self
            .execution_trees
            .begin_worktree_mutation(&request.worktree_path)
            .map_err(|error| AgentSessionLaunchUsecaseError::Conflict(error.into()))?;
        let agent_session_id = issue_agent_session_id(&request.caller_request_id)?;
        let tree_location = AgentSessionTreeLocation::session_tree_root(&agent_session_id)
            .map_err(|_| AgentSessionLaunchUsecaseError::InvalidInput)?;
        let pending = self
            .prepare_new_session(
                agent_session_id,
                request,
                tree_location,
                Default::default(),
                InitialSessionLaunch::New,
            )
            .await?;
        self.spawn_prepared(pending).await
    }

    /// 起動した workflow の Node の AgentSession について、取り消しのために持っている起動の記録を手放す。
    ///
    /// [`Self::activate_workflow_node`] が成功した後に呼ぶ。手放した後は、[`Self::rollback_workflow_node`] が
    /// この起動を取り消しの対象にしない。記録が既に無いときは、何もしない。保持の期限で手放された後か、
    /// 取り消しが引き取った後である。どちらでも、手放す記録は残っていないので、失敗は無い。
    pub async fn release_activated_workflow_node(&self, agent_session_id: &str) {
        LaunchRetention {
            launches: self.activated_workflow_launches.clone(),
            session: agent_session_id.to_string(),
        }
        .expire()
        .await;
    }

    async fn remove_abandoned_workflow_activation(&self, agent_session_id: &str) {
        let mut launches = self.activated_workflow_launches.lock().await;
        if matches!(
            launches.get(agent_session_id),
            Some(WorkflowLaunchActivation::Activating(_))
        ) {
            launches.remove(agent_session_id);
        }
    }

    /// 実行木が作った起動 `node_launch` から、workflow の Node の AgentSession を作り、起動の用意をする。
    ///
    /// 受け取るのは、実行木が作った起動の値（`NodeSessionLaunch`）そのものである。宛先の NodeExecution と、
    /// 最初の指示は、その値から読む。呼び出し元は、宛先と指示の組み合わせを変えられない。
    /// Session の定義の model と権限は、AgentSession を作るときに渡す。最初の起動も、会話の再開と同じく、
    /// AgentSession が持つ値（`AgentSession::initial_launch`）で行う。
    ///
    /// 返すのは、作った AgentSession が、最初の指示を受け付ける前に作った、用意した Session の値
    /// （`AgentSession::prepared_node_session`）である。実行木は、この値で接続を記録する。
    pub async fn prepare_workflow_node(
        &self,
        node_launch: &crate::domain::workflow::NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, AgentSessionLaunchUsecaseError> {
        let node_execution_id = node_launch.node_execution_id().as_str();
        let tree_location = AgentSessionTreeLocation::workflow_node(
            node_launch.execution_tree_id().as_str(),
            node_execution_id,
        )
        .map_err(|_| AgentSessionLaunchUsecaseError::InvalidInput)?;
        let caller_request_id = format!("workflow-node-launch-{node_execution_id}");
        let agent_session_id = issue_agent_session_id(&caller_request_id)?;
        let launch = InitialSessionLaunch::new_with_initial_instruction(
            node_launch.initial_instruction().to_owned(),
        )
        .map_err(|_| AgentSessionLaunchUsecaseError::InvalidInput)?;
        let mut pending = self
            .prepare_new_session(
                agent_session_id.clone(),
                AgentSessionLaunchRequest {
                    workspace: WorkspaceIdentity::new(node_launch.workspace_worktree_path()),
                    worktree_path: node_launch.worktree_path().to_owned(),
                    provider: node_launch.provider(),
                    rows: crate::usecase::agent_session::RESUMED_TERMINAL_ROWS,
                    cols: crate::usecase::agent_session::RESUMED_TERMINAL_COLS,
                    caller_request_id,
                    pane: None,
                },
                tree_location,
                crate::domain::agent_session::ProviderLaunchOptions::new(
                    node_launch.model().map(str::to_owned),
                    node_launch.permission(),
                    node_launch.system_prompt().map(str::to_owned),
                ),
                launch,
            )
            .await?;
        pending.succeeded_sessions = node_launch.succeeded_sessions().to_vec();
        let prepared_node = pending
            .durable
            .prepared_node
            .clone()
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        if self
            .pending_workflow_launches
            .lock()
            .await
            .insert(agent_session_id, pending)
            .is_some()
        {
            return Err(AgentSessionLaunchUsecaseError::Corrupt);
        }
        Ok(prepared_node)
    }

    /// 用意した AgentSession `agent_session_id` を、NodeExecution `node_execution_id` の Session として起動する。
    ///
    /// 起動してよいかは、用意した AgentSession が決める（`AgentSession::authorize_workflow_activation`）。
    /// `node_execution_id` が、用意したときの NodeExecution でなければ、プロセスを起こさずに
    /// `InvalidInput` で失敗する。用意した起動は残る。
    pub async fn activate_workflow_node(
        &self,
        agent_session_id: &str,
        node_execution_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionLaunchUsecaseError> {
        let (completion_tx, completion_rx) = watch::channel(false);
        {
            let mut launches = self.activated_workflow_launches.lock().await;
            if launches.contains_key(agent_session_id) {
                return Err(AgentSessionLaunchUsecaseError::Corrupt);
            }
            launches.insert(
                agent_session_id.to_string(),
                WorkflowLaunchActivation::Activating(completion_rx),
            );
        }
        let pending = {
            let mut pending = self.pending_workflow_launches.lock().await;
            let authorized = pending.get(agent_session_id).is_some_and(|pending| {
                pending
                    .durable
                    .created
                    .session()
                    .authorize_workflow_activation(node_execution_id)
                    .is_ok()
            });
            authorized
                .then(|| pending.remove(agent_session_id))
                .flatten()
        };
        let pending = match pending {
            Some(pending) => pending,
            None => {
                self.activated_workflow_launches
                    .lock()
                    .await
                    .remove(agent_session_id);
                let _ = completion_tx.send(true);
                return Err(AgentSessionLaunchUsecaseError::InvalidInput);
            }
        };
        let activated = match self.spawn_prepared(pending).await {
            Ok(activated) => activated,
            Err(error) => {
                self.activated_workflow_launches
                    .lock()
                    .await
                    .remove(agent_session_id);
                let _ = completion_tx.send(true);
                return Err(error);
            }
        };
        self.activated_workflow_launches.lock().await.insert(
            agent_session_id.to_string(),
            WorkflowLaunchActivation::Activated(Box::new(activated.clone())),
        );
        let _ = completion_tx.send(true);
        let _ = self.activated.send(LaunchRetention {
            launches: self.activated_workflow_launches.clone(),
            session: agent_session_id.to_string(),
        });
        Ok(activated)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn test_has_activated_launch(&self, session: &str) -> bool {
        matches!(
            self.activated_workflow_launches.lock().await.get(session),
            Some(WorkflowLaunchActivation::Activated(_))
        )
    }

    async fn prepare_new_session(
        &self,
        agent_session_id: String,
        request: AgentSessionLaunchRequest,
        tree_location: AgentSessionTreeLocation,
        launch_options: crate::domain::agent_session::ProviderLaunchOptions,
        launch: InitialSessionLaunch,
    ) -> Result<PreparedAgentSessionLaunch, AgentSessionLaunchUsecaseError> {
        let availability_and_lock = self.performance.start_terminal_launch_phase(
            crate::usecase::telemetry::TerminalLaunch::AvailabilityAndLock,
        );
        let executable = self
            .availability
            .resolved_executable(request.provider)
            .ok_or(AgentSessionLaunchUsecaseError::ProviderUnavailable)?;
        let operation = self
            .sessions
            .lock_operation(&agent_session_id)
            .await
            .map_err(map_session_error)?;
        availability_and_lock.finish();
        let slot_id = issue_lifecycle_slot_id(&request.caller_request_id)?;
        let scope = ProviderLifecycleScope::new(&agent_session_id)
            .map_err(|_| AgentSessionLaunchUsecaseError::Corrupt)?;
        let durable_create = self.performance.start_terminal_launch_phase(
            crate::usecase::telemetry::TerminalLaunch::DurableCreateCommit,
        );
        let create_result = self
            .lifecycle
            .arm_with_commit(slot_id, request.provider, scope, |lifecycle_events| async {
                self.sessions
                    .create_with_lifecycle_events(
                        AgentSessionCreateRequest {
                            agent_session_id: agent_session_id.clone(),
                            workspace: request.workspace.clone(),
                            worktree_path: request.worktree_path.clone(),
                            provider: request.provider,
                            launch_options,
                            tree_location,
                            admit_initial_instruction: launch.initial_instruction().is_some(),
                        },
                        lifecycle_events,
                        &request.caller_request_id,
                    )
                    .await
                    .map_err(map_session_error)
            })
            .await;
        durable_create.finish();
        let (armed, (created, prepared_node)) = create_result?;
        if let Err(error) = self.register_created_tree(&created).await {
            self.rollback_failed_new_launch_preserving_cause(
                &created,
                &armed,
                &request.caller_request_id,
            )
            .await;
            return Err(error);
        }
        let launch = created.session().initial_launch(launch);
        let durable = DurableAgentSessionLaunch {
            operation,
            created,
            prepared_node,
            armed,
            executable,
        };
        self.prepare_newly_created(
            durable,
            request.rows,
            request.cols,
            &request.caller_request_id,
            launch,
            request.pane,
        )
        .await
    }

    async fn register_created_tree(
        &self,
        created: &VersionedAgentSession,
    ) -> Result<(), AgentSessionLaunchUsecaseError> {
        self.execution_trees
            .register_started_execution_tree(created.session().tree_location().tree_id())
            .await
            .map_err(map_execution_tree_registration_error)
    }

    /// 用意した AgentSession `agent_session_id` の起動を取り消し、Terminal と起動の記録を片付ける。
    ///
    /// 取り消す対象は、この usecase が起動の記録を持つ AgentSession である。用意しただけの起動と、
    /// 起動した後でまだ手放していない起動（[`Self::release_activated_workflow_node`]）である。
    /// NodeExecution に接続する前の workflow の AgentSession は、まだ保存されておらず、起動の記録にだけ在る。
    /// 起動の記録が無ければ、取り消す対象が無いので、`InvalidInput` で失敗する。保存されている workflow の
    /// AgentSession は、どれも NodeExecution に接続済みで、用意した起動ではないので、ここでは読まない。
    /// 対象の起動を取り消してよいかは、その AgentSession が決める
    /// （`AgentSession::authorize_workflow_launch_rollback`）。ここでは決めない。
    /// `node_execution_id` が、用意したときの NodeExecution でなければ、何も片付けずに `InvalidInput` で
    /// 失敗し、起動の記録は残る。
    pub async fn rollback_workflow_node(
        &self,
        agent_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), AgentSessionLaunchUsecaseError> {
        let authorize = |session: &VersionedAgentSession| {
            session
                .session()
                .authorize_workflow_launch_rollback(node_execution_id)
                .map(|_| ())
                .map_err(|_| AgentSessionLaunchUsecaseError::InvalidInput)
        };
        let pending = {
            let mut launches = self.pending_workflow_launches.lock().await;
            if let Some(pending) = launches.get(agent_session_id) {
                authorize(&pending.durable.created)?;
            }
            launches.remove(agent_session_id)
        };
        let activated = loop {
            let activation = {
                let mut launches = self.activated_workflow_launches.lock().await;
                match launches.get(agent_session_id).cloned() {
                    Some(WorkflowLaunchActivation::Activated(session)) => {
                        authorize(&session)?;
                        launches.remove(agent_session_id);
                        break Some(*session);
                    }
                    Some(WorkflowLaunchActivation::Activating(completion)) if pending.is_none() => {
                        Some(completion)
                    }
                    Some(WorkflowLaunchActivation::Activating(_)) | None => {
                        launches.remove(agent_session_id);
                        break None;
                    }
                }
            };
            if let Some(activation) = activation {
                if !wait_for_activation(activation).await {
                    self.remove_abandoned_workflow_activation(agent_session_id)
                        .await;
                    break None;
                }
            }
        };
        let session = match (pending, activated) {
            (Some(pending), _) => pending.durable.created.clone(),
            (None, Some(activated)) => activated,
            (None, None) => return Err(AgentSessionLaunchUsecaseError::InvalidInput),
        };

        let terminal_result = self
            .terminal
            .delete(&session.session().terminal_surface_owner())
            .map_err(AgentSessionLaunchUsecaseError::Terminal);
        let lifecycle_result = ProviderLifecycleScope::new(agent_session_id)
            .map_err(|_| AgentSessionLaunchUsecaseError::Corrupt);
        let lifecycle_result = match lifecycle_result {
            Ok(scope) => self
                .lifecycle
                .release_scope(&scope)
                .await
                .map(|_| ())
                .map_err(map_lifecycle_error),
            Err(error) => Err(error),
        };
        let launch_result = self
            .launch_gateway
            .cleanup(agent_session_id)
            .map_err(AgentSessionLaunchUsecaseError::Launch);
        terminal_result?;
        lifecycle_result?;
        launch_result?;
        Ok(())
    }

    async fn prepare_newly_created(
        &self,
        durable: DurableAgentSessionLaunch,
        rows: u16,
        cols: u16,
        caller_request_id: &str,
        launch: ProviderSessionLaunch,
        pane: Option<String>,
    ) -> Result<PreparedAgentSessionLaunch, AgentSessionLaunchUsecaseError> {
        let launch_file_materialize = self.performance.start_terminal_launch_phase(
            crate::usecase::telemetry::TerminalLaunch::LaunchFileMaterialize,
        );
        let prepared = match ProviderLaunchTarget::new(&durable.armed, durable.created.session())
            .map_err(|_| AgentSessionLaunchUsecaseError::Corrupt)
            .and_then(|target| {
                self.launch_gateway
                    .prepare(&target, durable.executable.clone(), launch)
                    .map_err(AgentSessionLaunchUsecaseError::Launch)
            }) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.rollback_failed_new_launch_preserving_cause(
                    &durable.created,
                    &durable.armed,
                    caller_request_id,
                )
                .await;
                return Err(error);
            }
        };
        launch_file_materialize.finish();
        Ok(PreparedAgentSessionLaunch {
            durable,
            prepared,
            rows,
            cols,
            caller_request_id: caller_request_id.to_string(),
            pane,
            succeeded_sessions: Vec::new(),
        })
    }

    async fn spawn_prepared(
        &self,
        pending: PreparedAgentSessionLaunch,
    ) -> Result<VersionedAgentSession, AgentSessionLaunchUsecaseError> {
        let PreparedAgentSessionLaunch {
            durable,
            prepared,
            rows,
            cols,
            caller_request_id,
            pane,
            succeeded_sessions,
        } = pending;
        let DurableAgentSessionLaunch {
            operation: _operation,
            created,
            prepared_node: _,
            armed,
            executable: _,
        } = durable;
        let initial_hook_warning = prepared.initial_hook_warning();
        if let Err(error) = self
            .spawn_session_with_tab(
                &created,
                prepared,
                rows,
                cols,
                pane.as_deref(),
                &succeeded_sessions,
            )
            .await
        {
            self.rollback_failed_new_launch_preserving_cause(&created, &armed, &caller_request_id)
                .await;
            return Err(error);
        }
        self.record_hook_launch(
            created.session().provider(),
            armed.slot_id().as_str(),
            initial_hook_warning,
            &caller_request_id,
        );
        Ok(created)
    }

    /// Session のプロセスを起動し、その Session のタブを保存する。`pane` は、タブを開く pane の ID である。
    ///
    /// `succeeded_sessions` は、起動する Session が後を継いだ attempt の Session である。そのうち、AgentSession を
    /// 使える状態にする試みの記録が在る Session（`AgentSessionUsecase::opening_predecessors`）を、タブを
    /// 継がせる候補として、タブ配置に渡す。記録が在る Session のタブは、停止の事実を預かられて残っているか、
    /// できなかったことを出している。候補のタブをどうするかは、タブ配置が決める
    /// （`WorkspaceState::add_session_tab`）。タブを足すことと、継がせることは、1 回の配置の保存で行う。
    /// プロセスを起動し、配置を保存できたら、候補の後を継ぐ Session が起動したことを、試みの記録に知らせる
    /// （`AgentSessionUsecase::successor_started`）。記録は、起動の事実だけを受け取る。タブ配置が何を
    /// 変えたかは、受け取らない。
    /// 候補を選んだ時点が、境である。選んだときに試みの記録が無かった Session は、タブ配置にも、試みの記録にも
    /// 渡さない。その Session で、選んだ後に始まった試みは、後を継ぐ Session が起動した後に始まった試みと
    /// 同じに扱う。その試みは、利用者が Node 面でその Session を選んだときと同じ結末で終わる。
    async fn spawn_session_with_tab(
        &self,
        created: &VersionedAgentSession,
        prepared: crate::domain::agent_session::PreparedProviderLaunch,
        rows: u16,
        cols: u16,
        pane: Option<&str>,
        succeeded_sessions: &[String],
    ) -> Result<(), AgentSessionLaunchUsecaseError> {
        self.terminal
            .spawn(
                created.session().terminal_surface_owner(),
                created.session().worktree_path(),
                prepared,
                rows,
                cols,
            )
            .inspect_err(|error| record_terminal_spawn_failure(created.session().id(), error))
            .map_err(AgentSessionLaunchUsecaseError::Terminal)?;
        let predecessors = self.sessions.opening_predecessors(succeeded_sessions);
        self.session_tabs
            .add_session(created.session(), pane, &predecessors)
            .await
            .map_err(map_tab_error)?;
        self.sessions.successor_started(&predecessors);
        Ok(())
    }

    pub async fn resume_history(
        &self,
        request: AgentSessionHistoryResumeRequest,
    ) -> Result<AgentSessionHistoryResumeOutcome, AgentSessionLaunchUsecaseError> {
        let _workspace = self
            .execution_trees
            .begin_worktree_mutation(request.workspace.as_str())
            .map_err(|error| AgentSessionLaunchUsecaseError::Conflict(error.into()))?;
        let _worktree = self
            .execution_trees
            .begin_worktree_mutation(&request.worktree_path)
            .map_err(|error| AgentSessionLaunchUsecaseError::Conflict(error.into()))?;
        if request.provider_session_id.trim().is_empty() {
            return Err(AgentSessionLaunchUsecaseError::InvalidInput);
        }
        let agent_session_id = issue_agent_session_id(&request.caller_request_id)?;
        let candidates = self
            .history
            .list_metadata(request.provider, &request.worktree_path, 201)
            .await
            .map_err(|error| match error {
                AgentSessionHistoryGatewayError::Conflict => AgentSessionLaunchUsecaseError::Conflict(
                    crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict.into(),
                ),
                AgentSessionHistoryGatewayError::ProviderSessionAlreadyOwned { agent_session_id } => {
                    AgentSessionLaunchUsecaseError::Conflict(
                        crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id }.into(),
                    )
                }
                AgentSessionHistoryGatewayError::InvalidRequest => {
                    AgentSessionLaunchUsecaseError::InvalidInput
                }
                AgentSessionHistoryGatewayError::Technical(error) => {
                    AgentSessionLaunchUsecaseError::Technical(error)
                }
                AgentSessionHistoryGatewayError::Store(kind) => {
                    AgentSessionLaunchUsecaseError::Store(kind)
                }
                AgentSessionHistoryGatewayError::Corrupt => AgentSessionLaunchUsecaseError::Corrupt,
            })?;
        if !candidates.iter().any(|candidate| {
            candidate.provider_session_id == request.provider_session_id
                && candidate.worktree_path == request.worktree_path
        }) {
            return Err(AgentSessionLaunchUsecaseError::InvalidInput);
        }
        // provider を起動できないときは、AgentSession を作る前に失敗する。
        self.availability
            .resolved_executable(request.provider)
            .ok_or(AgentSessionLaunchUsecaseError::ProviderUnavailable)?;
        // 作業場所を観測できないときも、AgentSession を作る前に失敗する。
        let worktree_exists = self
            .worktrees
            .exists(&request.worktree_path)
            .await
            .map_err(AgentSessionLaunchUsecaseError::Technical)?;
        let _operation = self
            .sessions
            .lock_operation(&agent_session_id)
            .await
            .map_err(map_session_error)?;
        let tree_location = AgentSessionTreeLocation::session_tree_root(&agent_session_id)
            .map_err(|_| AgentSessionLaunchUsecaseError::InvalidInput)?;
        let create_result = self
            .sessions
            .create(
                &agent_session_id,
                request.workspace.clone(),
                &request.worktree_path,
                request.provider,
                tree_location,
                &request.caller_request_id,
            )
            .await
            .map_err(map_session_error);
        let created = create_result?;
        if let Err(error) = self.register_created_tree(&created).await {
            self.rollback_failed_history_registration_preserving_cause(
                &created,
                &request.caller_request_id,
            )
            .await;
            return Err(error);
        }
        let associated = self
            .sessions
            .associate_provider_session(
                &agent_session_id,
                &request.provider_session_id,
                None,
                &format!("{}.associate", request.caller_request_id),
            )
            .await
            .map_err(map_session_error)?;
        if let Err(error) = self
            .session_tabs
            .add_session(associated.session(), None, &[])
            .await
        {
            log::warn!("failed to save the Session tab after history resume: {error:?}");
            return self.pause_history_resume(&request, &agent_session_id).await;
        }
        // 同じ会話でプロセスを起こせるかを AgentSession に確かめてから、起動を準備する。
        let Ok(resume) = associated.session().resume_launch(worktree_exists) else {
            return self.pause_history_resume(&request, &agent_session_id).await;
        };
        // 起こして結果を記録する手順は、Terminal を開いたときの再開と同じものを通す。
        let slot_id = issue_lifecycle_slot_id(&request.caller_request_id)?;
        let resumed = super::authorized_resume::AuthorizedResumeLaunch {
            sessions: &self.sessions,
            lifecycle: &self.lifecycle,
            launch_gateway: &*self.launch_gateway,
            availability: &*self.availability,
            terminal: &*self.terminal,
            hook_health: &self.hook_health,
        }
        .run(
            &resume,
            slot_id,
            request.rows,
            request.cols,
            &format!("{}.resumed", request.caller_request_id),
        )
        .await;
        // プロセスを起こせなかったときは、Session を一時停止にして返す。後始末か記録が失敗したときは、
        // その失敗を返す。
        if let super::authorized_resume::AuthorizedResumeOutcome::NotSpawned(error) =
            resumed.map_err(AgentSessionLaunchUsecaseError::Resume)?
        {
            if let super::AgentSessionLifecycleUsecaseError::Terminal(error) = &error {
                record_terminal_spawn_failure(&agent_session_id, error);
            }
            return self.pause_history_resume(&request, &agent_session_id).await;
        }
        let resumed = self
            .sessions
            .find(&agent_session_id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        Ok(AgentSessionHistoryResumeOutcome::Open(resumed))
    }

    async fn rollback_failed_history_registration_preserving_cause(
        &self,
        created: &VersionedAgentSession,
        caller_request_id: &str,
    ) {
        let session_result = self
            .sessions
            .garbage_collect(
                created.session().id(),
                ManagedPtyPresence::ConfirmedAbsent,
                &format!("{caller_request_id}.rollback"),
            )
            .await
            .map_err(map_session_error);
        if let Err(rollback_error) = session_result {
            log::warn!(
                "failed to roll back AgentSession history resume after execution tree registration failure: {rollback_error:?}"
            );
        }
    }

    async fn pause_history_resume(
        &self,
        request: &AgentSessionHistoryResumeRequest,
        agent_session_id: &str,
    ) -> Result<AgentSessionHistoryResumeOutcome, AgentSessionLaunchUsecaseError> {
        self.sessions
            .observe_process_exit(
                agent_session_id,
                None,
                None,
                &format!("{}.paused", request.caller_request_id),
            )
            .await
            .map_err(map_session_error)?;
        let session = self
            .sessions
            .find(agent_session_id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionLaunchUsecaseError::Corrupt)?;
        Ok(AgentSessionHistoryResumeOutcome::Paused(session))
    }

    async fn rollback_failed_new_launch_preserving_cause(
        &self,
        created: &VersionedAgentSession,
        armed: &ArmedProviderLifecycle,
        caller_request_id: &str,
    ) {
        if let Err(rollback_error) = self
            .rollback_failed_new_launch(created, armed, caller_request_id)
            .await
        {
            log::warn!(
                "failed to roll back AgentSession launch resources without masking the launch failure: {rollback_error:?}"
            );
        }
    }

    async fn rollback_failed_new_launch(
        &self,
        created: &VersionedAgentSession,
        armed: &ArmedProviderLifecycle,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLaunchUsecaseError> {
        let terminal_result = self
            .terminal
            .delete(&created.session().terminal_surface_owner())
            .map_err(AgentSessionLaunchUsecaseError::Terminal);
        let lifecycle_result = self
            .lifecycle
            .release(armed.slot_id(), armed.binding_id())
            .await
            .map(|_| ())
            .map_err(map_lifecycle_error);
        let launch_result = self
            .launch_gateway
            .cleanup(created.session().id())
            .map_err(AgentSessionLaunchUsecaseError::Launch);
        let session_result = self
            .sessions
            .garbage_collect(
                created.session().id(),
                ManagedPtyPresence::ConfirmedAbsent,
                &format!("{caller_request_id}.rollback"),
            )
            .await
            .map_err(map_session_error);
        terminal_result?;
        lifecycle_result?;
        launch_result?;
        session_result?;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn standalone_in_flight_request_count(&self) -> usize {
        self.standalone_requests.lock().await.in_flight.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) async fn wait_for_background_tasks(&self) -> Result<(), tokio::task::JoinError> {
        let tasks = {
            let mut tasks = self
                .hook_health_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            std::mem::take(&mut *tasks)
        };
        for task in tasks {
            task.await?;
        }
        Ok(())
    }

    fn record_hook_launch(
        &self,
        provider: ProviderKind,
        launch_id: &str,
        warning: Option<crate::domain::provider_lifecycle::ProviderLifecycleUnavailableReason>,
        caller_request_id: &str,
    ) {
        let hook_health = Arc::clone(&self.hook_health);
        let launch_id = launch_id.to_string();
        let caller_request_id = format!("{caller_request_id}.hook-launch");
        let task = tokio::spawn(async move {
            if let Err(error) = hook_health
                .record_launch_with_warning(provider, &launch_id, warning, &caller_request_id)
                .await
            {
                log::warn!(
                    "failed to persist Provider Hook launch health without blocking AgentSession launch: {error:?}"
                );
            }
        });
        let mut tasks = self
            .hook_health_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tasks.retain(|task| !task.is_finished());
        tasks.push(task);
    }
}

fn record_terminal_spawn_failure(
    agent_session_id: &str,
    error: &ProviderAgentTerminalGatewayError,
) {
    log::error!("AgentSession terminal spawn failed agent_session_id={agent_session_id} {error}");
}

async fn wait_for_activation(mut completion: watch::Receiver<bool>) -> bool {
    if *completion.borrow() {
        return true;
    }
    completion.changed().await.is_ok() && *completion.borrow()
}

fn map_session_error(error: AgentSessionUsecaseError) -> AgentSessionLaunchUsecaseError {
    match error {
        AgentSessionUsecaseError::NotFound | AgentSessionUsecaseError::InvalidOperation => {
            AgentSessionLaunchUsecaseError::InvalidInput
        }
        AgentSessionUsecaseError::Conflict => AgentSessionLaunchUsecaseError::Conflict(
            crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict.into(),
        ),
        AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id } => {
            AgentSessionLaunchUsecaseError::Conflict(
                crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id }.into(),
            )
        }
        AgentSessionUsecaseError::Unavailable => AgentSessionLaunchUsecaseError::StorageUnavailable,
        AgentSessionUsecaseError::Store(kind) => AgentSessionLaunchUsecaseError::Store(kind),
        AgentSessionUsecaseError::Corrupt => AgentSessionLaunchUsecaseError::Corrupt,
    }
}

fn map_lifecycle_error(error: ProviderLifecycleUsecaseError) -> AgentSessionLaunchUsecaseError {
    match error {
        ProviderLifecycleUsecaseError::InvalidInput => AgentSessionLaunchUsecaseError::InvalidInput,
        ProviderLifecycleUsecaseError::StorageUnavailable => {
            AgentSessionLaunchUsecaseError::StorageUnavailable
        }
        ProviderLifecycleUsecaseError::Conflict => AgentSessionLaunchUsecaseError::Conflict(
            crate::domain::workflow::WorkflowError::Conflict(
                "provider lifecycle version conflict".into(),
            )
            .into(),
        ),
        ProviderLifecycleUsecaseError::Store(kind) => AgentSessionLaunchUsecaseError::Store(kind),
        ProviderLifecycleUsecaseError::Corrupt => AgentSessionLaunchUsecaseError::Corrupt,
    }
}

fn map_tab_error(
    error: crate::domain::workspace_state::WorkspaceStateError,
) -> AgentSessionLaunchUsecaseError {
    use crate::domain::workspace_state::WorkspaceStateError;
    match error {
        WorkspaceStateError::Technical(error) => AgentSessionLaunchUsecaseError::Technical(error),
        WorkspaceStateError::VersionConflict => AgentSessionLaunchUsecaseError::Conflict(
            crate::domain::workflow::WorkflowError::Conflict(error.to_string()).into(),
        ),
        WorkspaceStateError::InvalidLayout => AgentSessionLaunchUsecaseError::Corrupt,
    }
}

fn map_execution_tree_registration_error(
    error: StartedExecutionTreeRegistrationError,
) -> AgentSessionLaunchUsecaseError {
    match error {
        StartedExecutionTreeRegistrationError::Unavailable => {
            AgentSessionLaunchUsecaseError::StorageUnavailable
        }
        StartedExecutionTreeRegistrationError::Store(kind) => {
            AgentSessionLaunchUsecaseError::Store(kind)
        }
        StartedExecutionTreeRegistrationError::Corrupt => AgentSessionLaunchUsecaseError::Corrupt,
    }
}

#[cfg(test)]
#[path = "agent_session_launch_test.rs"]
mod agent_session_launch_tests;
