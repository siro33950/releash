//! 実行木に事実を追記した後の手順。
//!
//! 配信、Node の起動、起動の失敗の記録と再試行、Command の終了後の続き、
//! サーバ起動時の続き、止める処理の順序を持つ。判断は domain の集約とサービスに問い、
//! I/O は domain の trait を通す。

mod activation;
mod after_commit;
mod command;
mod commit;
mod delegate;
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
    NodeProcessReader, NodeSessionService, SecretValueSource, WorkflowClock, WorkflowError,
};
use crate::usecase::retry::Retrying;
use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};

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

    /// 実行木を読んだときの版とともに読む。読み込めない実行木は
    /// `WorkflowError::CorruptStoredState` で失敗する。
    pub(in crate::usecase::workflow) async fn load_execution_revision(
        &self,
        execution_id: &str,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        let Some(id) = ExecutionTreeId::parse(execution_id) else {
            return Ok(None);
        };
        let found = self.trees.find(&id).await?;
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
