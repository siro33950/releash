use releashd::test_support::integration::workflow::IsolatedWorktree;
use releashd::test_support::integration::workflow::IsolatedWorktreeService;
use releashd::test_support::integration::workflow::NodeExecutionId;
use releashd::test_support::integration::workflow::NodeSessionLaunch;
use releashd::test_support::integration::workflow::NodeSessionService;
use releashd::test_support::integration::workflow::WorkflowError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
pub(crate) struct TestWorktrees {
    pub(crate) calls: StdMutex<Vec<(String, IsolatedWorktree)>>,
    pub(crate) failures: AtomicUsize,
    pub(crate) creation_barrier: StdMutex<Option<Arc<std::sync::Barrier>>>,
}

#[async_trait::async_trait]
impl IsolatedWorktreeService for TestWorktrees {
    async fn repository_root(
        &self,
        _path: &str,
    ) -> Result<String, releashd::test_support::integration::workflow::WorkflowError> {
        Ok("/repo".into())
    }
    async fn exists(
        &self,
        path: &str,
    ) -> Result<bool, releashd::test_support::integration::platform::TechnicalFailure> {
        Ok(std::path::Path::new(path).is_dir())
    }
    async fn ensure_created(
        &self,
        parent: &str,
        worktree: &IsolatedWorktree,
    ) -> Result<(), releashd::test_support::integration::workflow::WorkflowError> {
        let barrier = self.creation_barrier.lock().unwrap().clone();
        if let Some(barrier) = barrier {
            barrier.wait();
        }
        self.calls
            .lock()
            .unwrap()
            .push((parent.into(), worktree.clone()));
        if self
            .failures
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                count.checked_sub(1)
            })
            .is_ok()
        {
            return Err(releashd::test_support::integration::workflow::WorkflowError::Technical(releashd::test_support::integration::workflow::WorkflowTechnicalFailure::Store(releashd::test_support::integration::platform::StorageFailure::from(
                    releashd::test_support::integration::platform::CommitBatchError::TreeHeadConflict,
                )
                .with_message("creation failed"))));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct TestSessions {
    pub(crate) initial_instructions: StdMutex<Vec<String>>,
    pub(crate) presence_unknown: AtomicBool,
    pub(crate) presence_error_session: StdMutex<Option<String>>,
    pub(crate) live_sessions: StdMutex<std::collections::HashSet<String>>,
    pub(crate) conversation_missing: AtomicBool,
    pub(crate) prepared: StdMutex<Vec<(String, String, String)>>,
    pub(crate) activated: StdMutex<Vec<String>>,
    pub(crate) rolled_back: StdMutex<Vec<String>>,
    pub(crate) recovered: StdMutex<Vec<String>>,
    pub(crate) continuations: StdMutex<Vec<(String, String)>>,
    pub(crate) admitted_continuations: StdMutex<std::collections::BTreeSet<(String, String)>>,
    pub(crate) continuation_fails: AtomicBool,
    pub(crate) block_continuation: AtomicBool,
    pub(crate) continuation_entered: tokio::sync::Notify,
    pub(crate) continuation_release: tokio::sync::Notify,
    pub(crate) recovery_fails: AtomicBool,
    pub(crate) recovery_started: StdMutex<Option<tokio::sync::oneshot::Sender<()>>>,
    pub(crate) stop_fails: AtomicBool,
    pub(crate) preparation_fails: AtomicBool,
    pub(crate) preparation_conflicts: AtomicBool,
    pub(crate) block_preparation: AtomicBool,
    pub(crate) preparation_entered: tokio::sync::Notify,
    pub(crate) preparation_release: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl NodeSessionService for TestSessions {
    async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
        Ok(!self.conversation_missing.load(Ordering::SeqCst))
    }

    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<releashd::test_support::integration::workflow::PreparedNodeSession, WorkflowError>
    {
        let node_id = launch.node_execution_id();
        if self.block_preparation.swap(false, Ordering::SeqCst) {
            self.preparation_entered.notify_one();
            self.preparation_release.notified().await;
        }
        self.prepared.lock().unwrap().push((
            launch.workspace_worktree_path().to_owned(),
            launch.worktree_path().to_owned(),
            node_id.to_string(),
        ));
        if self.preparation_fails.load(Ordering::SeqCst) {
            return Err(WorkflowError::AgentSessionRejected("prepare failed".into()));
        }
        if self.preparation_conflicts.load(Ordering::SeqCst) {
            return Err(WorkflowError::Conflict("prepare conflicted".into()));
        }
        self.initial_instructions
            .lock()
            .unwrap()
            .push(launch.initial_instruction().to_owned());
        Ok(
            releashd::test_support::integration::workflow::prepared_session(
                launch,
                format!("agent-{node_id}"),
            ),
        )
    }
    async fn activate(
        &self,
        prepared: &releashd::test_support::integration::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        let session_id = prepared.session_id();
        let node_id = prepared.node_execution_id();
        self.activated.lock().unwrap().push(node_id.to_string());
        self.live_sessions.lock().unwrap().insert(session_id.into());
        Ok(())
    }
    async fn dispatch_continuation(
        &self,
        continuation: &releashd::test_support::integration::workflow::SessionContinuation,
    ) -> Result<(), WorkflowError> {
        let session_id = continuation.session_id();
        let origin = continuation.origin();
        self.resume(session_id, origin.target()).await?;
        let instruction = continuation.instruction();
        if self.block_continuation.load(Ordering::SeqCst) {
            self.continuation_entered.notify_one();
            self.continuation_release.notified().await;
        }
        if self.continuation_fails.load(Ordering::SeqCst) {
            return Err(WorkflowError::AgentSessionRejected(
                "continuation failed".into(),
            ));
        }
        // 本物の port と同じく child ごとに一度だけ受理する。
        if !self
            .admitted_continuations
            .lock()
            .unwrap()
            .insert((session_id.to_string(), origin.request_id(session_id)))
        {
            return Ok(());
        }
        self.continuations
            .lock()
            .unwrap()
            .push((session_id.into(), instruction.into()));
        Ok(())
    }

    async fn resume(
        &self,
        session_id: &str,
        node_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        let started = self.recovery_started.lock().unwrap().take();
        if let Some(started) = started {
            let _ = started.send(());
            std::future::pending::<()>().await;
        }
        self.recovered.lock().unwrap().push(node_id.to_string());
        if self.recovery_fails.load(Ordering::SeqCst) {
            Err(WorkflowError::AgentSessionRejected(
                "worktree is missing".into(),
            ))
        } else {
            self.live_sessions.lock().unwrap().insert(session_id.into());
            Ok(())
        }
    }
    async fn stop(
        &self,
        session_id: &str,
        _node_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError> {
        if self.stop_fails.swap(false, Ordering::SeqCst) {
            return Err(WorkflowError::technical("stop failed"));
        }
        self.live_sessions.lock().unwrap().remove(session_id);
        Ok(())
    }
    async fn rollback(
        &self,
        prepared: &releashd::test_support::integration::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        let session_id = prepared.session_id();
        let node_id = prepared.node_execution_id();
        self.rolled_back.lock().unwrap().push(node_id.to_string());
        self.live_sessions.lock().unwrap().remove(session_id);
        Ok(())
    }
}

impl releashd::test_support::integration::sessions::ProviderAgentTerminalGateway for TestSessions {
    fn spawn(
        &self,
        _owner: releashd::test_support::integration::terminal::TerminalSurfaceOwner,
        _path: &str,
        _process: releashd::test_support::integration::terminal::TerminalProcessLaunch,
        _rows: u16,
        _cols: u16,
    ) -> Result<(), releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError>
    {
        panic!("test session launch uses WorkflowAgentSessionPort")
    }
    fn presence(
        &self,
        owner: &releashd::test_support::integration::terminal::TerminalSurfaceOwner,
    ) -> Result<
        releashd::test_support::integration::sessions::ManagedPtyPresence,
        releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError,
    > {
        use releashd::test_support::integration::sessions::ManagedPtyPresence;
        let releashd::test_support::integration::terminal::TerminalSurfaceOwner::Session {
            session_id,
            ..
        } = owner
        else {
            panic!("expected Session owner")
        };
        if self.presence_error_session.lock().unwrap().as_deref() == Some(session_id.as_str()) {
            return Err(
                releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError::Technical(
                    releashd::test_support::integration::platform::TechnicalFailure {
                        nature: releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
            );
        }
        if self.presence_unknown.load(Ordering::SeqCst) {
            return Ok(releashd::test_support::integration::sessions::ManagedPtyPresence::Unknown);
        }
        Ok(if self.live_sessions.lock().unwrap().contains(session_id) {
            ManagedPtyPresence::Live
        } else {
            ManagedPtyPresence::ConfirmedAbsent
        })
    }
    fn stop_preserving_checkpoint(
        &self,
        _owner: &releashd::test_support::integration::terminal::TerminalSurfaceOwner,
    ) -> Result<(), releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError>
    {
        panic!("unexpected terminal stop")
    }
    fn delete(
        &self,
        _owner: &releashd::test_support::integration::terminal::TerminalSurfaceOwner,
    ) -> Result<(), releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError>
    {
        panic!("unexpected terminal deletion")
    }
    fn is_current_runtime_generation(
        &self,
        _owner: &releashd::test_support::integration::terminal::TerminalSurfaceOwner,
        _generation: u64,
    ) -> Result<
        bool,
        releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError,
    > {
        panic!("unexpected generation lookup")
    }
}

use releashd::test_support::integration::workflow::ManagedWorktreeService;
pub(crate) struct AcceptingWorktreeResolver;
#[async_trait::async_trait]
impl ManagedWorktreeService for AcceptingWorktreeResolver {
    async fn resolve(&self, worktree_path: &str) -> Result<String, WorkflowError> {
        Ok(worktree_path.to_owned())
    }
}
