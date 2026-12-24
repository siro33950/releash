//! 実行木に事実を追記した後の手順。
//!
//! 配信、Node の起動、起動の失敗の記録と再試行、Command の終了後の続き、
//! サーバ起動時の続き、止める処理の順序を持つ。判断は domain の集約とサービスに問い、
//! I/O は domain の trait を通す。

mod activation;
mod after_commit;
mod command;
mod commit;
mod node_start;
mod startup_retry;
mod tree;

use crate::domain::workflow::NodeExecutionId;
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Weak};

use tokio::sync::{Mutex, RwLock, RwLockReadGuard};

use crate::domain::daemon::{DaemonRepository, DaemonRequest};
use crate::domain::provider_lifecycle::ProviderLifecycleEventRepository;
use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
use crate::domain::workflow::{
    CommandProcessService, ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision,
    FacetRepository, IsolatedWorktreeService, NodeDefinitionIdSource, NodeExecutionIdSource,
    NodeProcessReader, SecretValueSource, WorkflowClock, WorkflowError,
};
use crate::usecase::retry::Retrying;
use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};
use crate::usecase::workflow::NodeSessionService;

use activation::RuntimeActivationGate;
use startup_retry::StartupRetryTask;

/// [`ExecutionProgressUsecase`] が使う domain の trait と配信の口。
pub struct ExecutionProgressDependencies {
    pub retrying: Arc<Retrying>,
    pub trees: Arc<dyn ExecutionTreeRepository>,
    pub sessions: Arc<dyn NodeSessionService>,
    pub commands: Arc<dyn CommandProcessService>,
    pub processes: Arc<dyn NodeProcessReader>,
    pub isolated_worktrees: Arc<dyn IsolatedWorktreeService>,
    pub facets: Arc<dyn FacetRepository>,
    /// Session を始めるときに Facet を探す出所の並び。
    pub origins: crate::domain::workflow::DefinitionOrigins,
    pub clock: Arc<dyn WorkflowClock>,
    pub secrets: Arc<dyn SecretValueSource>,
    pub node_execution_ids: Arc<dyn NodeExecutionIdSource>,
    pub definition_ids: Arc<dyn NodeDefinitionIdSource>,
    pub provider_events: Arc<dyn ProviderLifecycleEventRepository>,
    pub daemon: Arc<dyn DaemonRepository>,
    pub state_changes: StateSubscriptionUsecase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveCommandShutdownIntent {
    GracefulShutdown,
}

/// 実行木に事実を追記した後に、配信し、Node を起動し、失敗を記録し、続きを進め、止める Usecase。
#[derive(Clone)]
pub struct ExecutionProgressUsecase {
    retrying: Arc<Retrying>,
    pub(in crate::usecase::workflow) trees: Arc<dyn ExecutionTreeRepository>,
    pub(in crate::usecase::workflow) sessions: Arc<dyn NodeSessionService>,
    commands: Arc<dyn CommandProcessService>,
    pub(in crate::usecase::workflow) processes: Arc<dyn NodeProcessReader>,
    pub(in crate::usecase::workflow) isolated_worktrees: Arc<dyn IsolatedWorktreeService>,
    facets: Arc<dyn FacetRepository>,
    pub(in crate::usecase::workflow) origins: crate::domain::workflow::DefinitionOrigins,
    pub(in crate::usecase::workflow) clock: Arc<dyn WorkflowClock>,
    pub(in crate::usecase::workflow) secrets: Arc<dyn SecretValueSource>,
    pub(in crate::usecase::workflow) node_execution_ids: Arc<dyn NodeExecutionIdSource>,
    pub(in crate::usecase::workflow) definition_ids: Arc<dyn NodeDefinitionIdSource>,
    pub(in crate::usecase::workflow) provider_events: Arc<dyn ProviderLifecycleEventRepository>,
    daemon: Arc<dyn DaemonRepository>,
    state_changes: StateSubscriptionUsecase,
    commit_locks: Arc<Mutex<HashMap<String, Weak<Mutex<()>>>>>,
    /// execution_id → runtime activation serialization lock.
    ///
    /// Weak references keep session/fanout startup and stop/abort mutually exclusive without
    /// retaining one lock for every historical execution.
    activation_gates: Arc<Mutex<HashMap<String, Weak<RuntimeActivationGate>>>>,
    startup_retries: Arc<Mutex<HashMap<u64, StartupRetryTask>>>,
    next_startup_retry: Arc<AtomicU64>,
    /// agent_session_id → NodeExecution の終わりで、その AgentSession を止めている task が終わったことを
    /// 知らせる受け口。
    ///
    /// 同じ AgentSession を引き継ぐ次の呼び出しは、この task が終わるのを待ってから始める。
    /// 控えるのは順序のためで、止める処理の結果は控えない。
    /// 終わった task の受け口は、次に止める task を足すときに取り除く。
    session_stops: Arc<Mutex<HashMap<String, tokio::sync::watch::Receiver<()>>>>,
    /// node_execution_id → owning workflow execution_id.
    active_command_executions: Arc<Mutex<HashMap<NodeExecutionId, String>>>,
    /// node_execution_id → command completion observer task owned by this workflow runtime.
    command_completion_observers: Arc<Mutex<HashMap<NodeExecutionId, tokio::task::JoinHandle<()>>>>,
    /// node_execution_id → shutdown reason consumed by the completion observer.
    command_shutdown_intents: Arc<Mutex<HashMap<NodeExecutionId, ActiveCommandShutdownIntent>>>,
    /// Command の起動と結果の記録が読み、終了処理が書いて待つ。
    command_admission: Arc<RwLock<()>>,
}

/// Command の受け付けの読み取り。持っている間、終了処理は Command を止め始めない。
struct CommandAdmission<'a> {
    _commands: RwLockReadGuard<'a, ()>,
    daemon: &'a dyn DaemonRepository,
}

impl CommandAdmission<'_> {
    async fn admits(&self) -> bool {
        self.daemon.admits(DaemonRequest::Operation).await
    }
}

impl ExecutionProgressUsecase {
    pub fn new(dependencies: ExecutionProgressDependencies) -> Self {
        let ExecutionProgressDependencies {
            retrying,
            trees,
            sessions,
            commands,
            processes,
            isolated_worktrees,
            facets,
            origins,
            clock,
            secrets,
            node_execution_ids,
            definition_ids,
            provider_events,
            daemon,
            state_changes,
        } = dependencies;
        Self {
            retrying,
            trees,
            sessions,
            commands,
            processes,
            isolated_worktrees,
            facets,
            origins,
            clock,
            secrets,
            node_execution_ids,
            definition_ids,
            provider_events,
            daemon,
            state_changes,
            commit_locks: Arc::new(Mutex::new(HashMap::new())),
            activation_gates: Arc::new(Mutex::new(HashMap::new())),
            startup_retries: Arc::new(Mutex::new(HashMap::new())),
            next_startup_retry: Arc::new(AtomicU64::new(0)),
            session_stops: Arc::new(Mutex::new(HashMap::new())),
            active_command_executions: Arc::new(Mutex::new(HashMap::new())),
            command_completion_observers: Arc::new(Mutex::new(HashMap::new())),
            command_shutdown_intents: Arc::new(Mutex::new(HashMap::new())),
            command_admission: Arc::new(RwLock::new(())),
        }
    }

    async fn command_admission(&self) -> CommandAdmission<'_> {
        CommandAdmission {
            _commands: self.command_admission.read().await,
            daemon: self.daemon.as_ref(),
        }
    }

    /// サーバが操作を受け付けているか。終了処理を始めた後は受け付けない。
    /// 聞いた時点の答えであり、Command の受け付けの読み取り（`CommandAdmission`）は持たない。
    pub(in crate::usecase::workflow) async fn admits_operations(&self) -> bool {
        self.daemon.admits(DaemonRequest::Operation).await
    }

    async fn commit_lock(&self, execution_id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.commit_locks.lock().await;
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(execution_id).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(Mutex::new(()));
        locks.insert(execution_id.to_string(), Arc::downgrade(&lock));
        lock
    }

    async fn activation_gate(&self, execution_id: &str) -> Arc<RuntimeActivationGate> {
        let mut locks = self.activation_gates.lock().await;
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(execution_id).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(RuntimeActivationGate::new());
        locks.insert(execution_id.to_string(), Arc::downgrade(&lock));
        lock
    }

    /// ワークフロー状態をブロードキャストする。
    fn broadcast_state(&self, worktree_path: &str) {
        self.state_changes
            .notify(StateChangeSource::Worktree(worktree_path.into()));
    }

    fn new_node_execution_id(&self) -> impl FnMut() -> crate::domain::workflow::NodeExecutionId {
        let ids = Arc::clone(&self.node_execution_ids);
        move || ids.next_id()
    }

    fn new_definition_id(&self) -> impl FnMut() -> crate::domain::workflow::NodeDefinitionId {
        let ids = Arc::clone(&self.definition_ids);
        move || ids.next_id()
    }

    /// 実行木を読んだときの版とともに読む。読み込めない実行木も、そのまま返す。
    /// 読み込めない実行木を扱う操作だけが使う。
    pub(in crate::usecase::workflow) async fn find_execution_revision(
        &self,
        execution_id: &str,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        let Some(id) = ExecutionTreeId::parse(execution_id) else {
            return Ok(None);
        };
        self.trees.find(&id).await
    }

    /// 実行木を読んだときの版とともに読む。読み込めない実行木は
    /// `WorkflowError::CorruptStoredState` で失敗する。
    pub(in crate::usecase::workflow) async fn load_execution_revision(
        &self,
        execution_id: &str,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        let found = self.find_execution_revision(execution_id).await?;
        if let Some((tree, _)) = &found {
            tree.ensure_facts_readable()?;
        }
        Ok(found)
    }

    pub(in crate::usecase::workflow) async fn load_control_plane_execution(
        &self,
        execution_id: &str,
    ) -> Result<Option<ExecutionTree>, WorkflowError> {
        Ok(self
            .load_execution_revision(execution_id)
            .await?
            .map(|(execution, _)| execution))
    }

    async fn load_execution(&self, execution_id: &str) -> Result<ExecutionTree, WorkflowError> {
        self.load_control_plane_execution(execution_id)
            .await?
            .ok_or_else(|| execution_not_found(execution_id))
    }

    /// 実行木を読んだときの版とともに読む。記録に無ければ `WorkflowError::NotFound` で失敗する。
    async fn load_execution_at(
        &self,
        execution_id: &str,
    ) -> Result<(ExecutionTree, ExecutionTreeRevision), WorkflowError> {
        self.load_execution_revision(execution_id)
            .await?
            .ok_or_else(|| execution_not_found(execution_id))
    }
}

/// 実行木 `execution_id` が記録に無い失敗。
fn execution_not_found(execution_id: &str) -> WorkflowError {
    WorkflowError::NotFound(format!(
        "No workflow execution found for session '{execution_id}'"
    ))
}

#[cfg(feature = "test-support")]
pub use activation::RuntimeActivationGate as TestActivationGate;

#[cfg(feature = "test-support")]
impl ExecutionProgressUsecase {
    pub fn test_with_trees(&self, trees: Arc<dyn ExecutionTreeRepository>) -> Self {
        Self {
            trees,
            ..self.clone()
        }
    }

    pub async fn test_stop_tree(&self, id: &str) -> Result<(), WorkflowError> {
        self.stop_execution_tree_processes(id).await
    }

    pub async fn test_hold_command_admission(&self) -> RwLockReadGuard<'_, ()> {
        self.command_admission.read().await
    }

    pub async fn test_load_execution(&self, tree: &str) -> Result<ExecutionTree, WorkflowError> {
        self.load_execution(tree).await
    }

    pub async fn test_resume_session_process(
        &self,
        tree: &str,
        node: &NodeExecutionId,
        session: &str,
    ) -> Result<(), WorkflowError> {
        self.resume_session_process(tree, node, session).await
    }

    pub async fn test_start_nodes(
        &self,
        tree: &str,
        root: &str,
        starts: Vec<crate::domain::workflow::entities::workflow_execution::NodeStart>,
    ) -> Result<(), WorkflowError> {
        self.start_nodes(tree, root, starts).await
    }

    pub async fn test_settle_runtime_failure_for_node(
        &self,
        tree: &str,
        node: &NodeExecutionId,
        error: &WorkflowError,
    ) -> Result<(), WorkflowError> {
        self.settle_runtime_failure_for_node(tree, node, error)
            .await
    }

    pub async fn test_has_startup_retries(&self) -> bool {
        !self.startup_retries.lock().await.is_empty()
    }
}

#[cfg(feature = "test-support")]
impl ExecutionProgressUsecase {
    pub async fn test_load_execution_at(
        &self,
        id: &str,
    ) -> Result<(ExecutionTree, ExecutionTreeRevision), WorkflowError> {
        self.load_execution_at(id).await
    }

    pub async fn test_commit_transition(
        &self,
        id: &str,
        revision: ExecutionTreeRevision,
        before: &ExecutionTree,
        after: &ExecutionTree,
        facts: &[crate::domain::workflow::PendingNodeFact],
    ) -> Result<String, WorkflowError> {
        use crate::domain::workflow::entities::workflow_execution::TransitionOutcome;
        self.commit(&super::control_plane::WorkflowControlPlaneCommit {
            execution_id: id.into(),
            revision,
            before: before.clone(),
            after: after.clone(),
            transition_outcome: TransitionOutcome::Applied,
            facts: facts.to_vec(),
        })
        .await
    }

    pub async fn test_activation_gate(&self, id: &str) -> Arc<TestActivationGate> {
        self.activation_gate(id).await
    }

    pub fn test_activation_gates(&self) -> &Mutex<HashMap<String, Weak<TestActivationGate>>> {
        &self.activation_gates
    }

    pub fn test_commit_locks(&self) -> &Mutex<HashMap<String, Weak<Mutex<()>>>> {
        &self.commit_locks
    }

    pub async fn test_commit_lock(&self, tree: &str) -> Arc<Mutex<()>> {
        self.commit_lock(tree).await
    }

    pub async fn test_startup_retry_count(&self) -> usize {
        self.startup_retries.lock().await.len()
    }

    pub fn test_broadcast_state(&self, path: &str) {
        self.broadcast_state(path);
    }

    pub async fn test_continue_execution_tree(&self, id: &str) -> Result<(), WorkflowError> {
        self.continue_execution_tree(id).await
    }

    pub async fn test_register_started_execution_tree(
        &self,
        id: &str,
    ) -> Result<(), WorkflowError> {
        self.register_started_execution_tree(id).await
    }

    pub async fn test_record_node_start_failure(
        &self,
        id: &str,
        node: &NodeExecutionId,
        error: &WorkflowError,
        failed: &mut Vec<super::node_startup::FailedNodeStart>,
    ) -> Result<(), WorkflowError> {
        self.record_node_start_failure(id, node, error, failed)
            .await
    }
}

#[cfg(feature = "test-support")]
pub use command::test_support::TestCommand;

#[cfg(feature = "test-support")]
impl ExecutionProgressUsecase {
    pub fn test_command_completion_observers(
        &self,
    ) -> &Mutex<HashMap<NodeExecutionId, tokio::task::JoinHandle<()>>> {
        &self.command_completion_observers
    }

    pub fn test_active_command_executions(&self) -> &Mutex<HashMap<NodeExecutionId, String>> {
        &self.active_command_executions
    }
}

#[cfg(test)]
pub(super) mod test_helpers;
