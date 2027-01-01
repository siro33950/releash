use releashd::test_support::integration::platform::FailureRecordStore;
use releashd::test_support::integration::sessions::session_location;
use releashd::test_support::integration::sessions::test_sessions;
use releashd::test_support::integration::sessions::workflow_location;
use releashd::test_support::integration::sessions::MemoryHookHealthRepository;
use releashd::test_support::integration::workflow::continuation;
use releashd::test_support::integration::workflow::NodeSessionService;
use releashd::test_support::integration::workflow::RepositoryIsolatedWorktreeGateway;

use releashd::test_support::integration::workflow::WorkflowNodeSessions;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::providers::ArmedProviderLifecycle;
use releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway;
use releashd::test_support::integration::providers::ProviderExecutionTreeStopCommand;
use releashd::test_support::integration::providers::ProviderExecutionTreeStopTransaction;
use releashd::test_support::integration::providers::ProviderHookHealthUsecase;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleEvent;
use releashd::test_support::integration::providers::ProviderLifecycleEventRepository;
use releashd::test_support::integration::providers::ProviderLifecycleIngressResult;
use releashd::test_support::integration::providers::ProviderLifecycleIngressUsecase;
use releashd::test_support::integration::providers::ProviderLifecycleIngressUsecaseError;
use releashd::test_support::integration::providers::ProviderLifecycleRejection;
use releashd::test_support::integration::providers::ProviderLifecycleRepositoryError;
use releashd::test_support::integration::providers::ProviderLifecycleScope;
use releashd::test_support::integration::providers::ProviderLifecycleSignal;
use releashd::test_support::integration::providers::ProviderLifecycleSlotId;
use releashd::test_support::integration::providers::ProviderLifecycleUsecase;
use releashd::test_support::integration::providers::ProviderStopCommit;
use releashd::test_support::integration::providers::ScopedProviderLifecycleEvent;

use releashd::test_support::integration::platform::{ChildProcessEnvironment, CliSearchPath};
use releashd::test_support::integration::sessions::AgentSessionLifecycle;
use releashd::test_support::integration::sessions::AgentSessionLifecycleUsecase;
use releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError;
use releashd::test_support::integration::sessions::AgentSessionRepository;
use releashd::test_support::integration::sessions::AgentSessionRepositoryError;
use releashd::test_support::integration::sessions::AgentSessionUsecase;
use releashd::test_support::integration::sessions::LocalAgentSessionRepository;
use releashd::test_support::integration::sessions::ManagedPtyPresence;
use releashd::test_support::integration::sessions::PreparedProviderLaunch;
use releashd::test_support::integration::sessions::ProviderAgentLaunchGateway;
use releashd::test_support::integration::sessions::ProviderAgentLaunchGatewayError;
use releashd::test_support::integration::sessions::ProviderAgentRuntime;
use releashd::test_support::integration::sessions::ProviderAgentTerminalGateway;
use releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError;
use releashd::test_support::integration::sessions::ProviderAvailabilityReader;
use releashd::test_support::integration::sessions::ProviderSessionLaunch;
use releashd::test_support::integration::sessions::ResolvedProviderExecutable;
use releashd::test_support::integration::sessions::StartedExecutionTreeRegistrationError;
use releashd::test_support::integration::sessions::VersionedAgentSession;
use releashd::test_support::integration::sessions::{
    AgentSessionOpenFailure, AgentSessionOpenOutcome, SessionResumeOutcome,
};
use releashd::test_support::integration::terminal::TerminalSurfaceOwner;
use releashd::test_support::integration::workflow::seed_workflow_session_facts;
use releashd::test_support::integration::workflow::AgentSessionActivity;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::WorkflowSessionFactSeed;
use releashd::test_support::integration::workspace::WorkspaceIdentity;

struct RecordingChangeNotifier {
    subscriptions: releashd::test_support::integration::subscriptions::StateSubscriptionUsecase,
    notified: releashd::test_support::integration::subscriptions::CapturingNotifier<String>,
}
impl Default for RecordingChangeNotifier {
    fn default() -> Self {
        let subscriptions =
            releashd::test_support::integration::subscriptions::test_subscriptions();
        let notified =
            releashd::test_support::integration::subscriptions::CapturingNotifier::worktrees(
                &subscriptions,
            );
        Self {
            subscriptions,
            notified,
        }
    }
}

#[derive(Default)]
struct RecordingExecutionTrees {
    worktree_operations: releashd::test_support::integration::platform::WorktreeOperations,
    operation_lock: Arc<tokio::sync::Mutex<()>>,
    mutation_error: Mutex<Option<releashd::test_support::integration::workflow::WorkflowError>>,
    restore_error: Mutex<Option<releashd::test_support::integration::workflow::WorkflowError>>,
    store: Option<Arc<LocalEventStore>>,
}

impl releashd::test_support::integration::sessions::WorktreeMutationAdmission
    for RecordingExecutionTrees
{
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        releashd::test_support::integration::platform::WorktreeMutationGuard,
        releashd::test_support::integration::workflow::WorkflowError,
    > {
        if let Some(error) = self.mutation_error.lock().unwrap().clone() {
            return Err(error);
        }
        self.worktree_operations.mutate(path).map_err(|error| {
            releashd::test_support::integration::workflow::WorkflowError::Conflict(
                error.to_string(),
            )
        })
    }
}

#[async_trait::async_trait]
impl releashd::test_support::integration::sessions::StartedExecutionTreeRegistrar
    for RecordingExecutionTrees
{
    async fn register_started_execution_tree(
        &self,
        _tree_id: &str,
    ) -> Result<(), StartedExecutionTreeRegistrationError> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl releashd::test_support::integration::sessions::AgentSessionExecutionTreeLifecycle
    for RecordingExecutionTrees
{
    async fn lock_execution_tree(
        &self,
        _: &str,
    ) -> Result<
        tokio::sync::OwnedMutexGuard<()>,
        releashd::test_support::integration::workflow::WorkflowError,
    > {
        Ok(self.operation_lock.clone().lock_owned().await)
    }

    async fn resume_session(
        &self,
        _tree_id: &str,
        _session_id: &str,
    ) -> Result<SessionResumeOutcome, releashd::test_support::integration::workflow::WorkflowError>
    {
        Ok(SessionResumeOutcome::LeftToAgentSession)
    }

    fn schedule_restart_after_abnormal_exit(
        &self,
        _: &str,
        _: releashd::test_support::integration::sessions::AbnormalExitBeforeConversation,
    ) -> Result<(), releashd::test_support::integration::workflow::WorkflowError> {
        Ok(())
    }

    async fn restore_execution_tree(
        &self,
        tree_id: &str,
    ) -> Result<(), releashd::test_support::integration::workflow::WorkflowError> {
        if let Some(error) = self.restore_error.lock().unwrap().clone() {
            return Err(error);
        }
        let store = self.store.as_ref().expect("restore fact store");
        let records =
            releashd::test_support::integration::workflow::read_tree_records(store, tree_id)
                .await
                .unwrap();
        releashd::test_support::integration::workflow::append_single_fact(
            store,
            &records[0].meta,
            &NodeFact::RestoreRequested,
            101,
        )
        .await
        .unwrap();
        Ok(())
    }
}

#[derive(Default)]
struct NoopLifecycleEvents;

#[async_trait::async_trait]
impl ProviderLifecycleEventRepository for NoopLifecycleEvents {
    async fn append(
        &self,
        _events: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<(), ProviderLifecycleRepositoryError> {
        Ok(())
    }

    async fn load_scope(
        &self,
        _scope: &ProviderLifecycleScope,
    ) -> Result<Vec<ScopedProviderLifecycleEvent>, ProviderLifecycleRepositoryError> {
        Ok(Vec::new())
    }
}

#[derive(Default)]
struct CoordinatedLifecycleEvents {
    stored: Mutex<Vec<ScopedProviderLifecycleEvent>>,
    transcript_associated: tokio::sync::Notify,
    binding_expired_entered: tokio::sync::Notify,
    binding_expired_release: tokio::sync::Notify,
    block_binding_expired: AtomicBool,
}

impl CoordinatedLifecycleEvents {
    fn block_next_binding_expired(&self) {
        self.block_binding_expired.store(true, Ordering::SeqCst);
    }

    fn release_binding_expired(&self) {
        self.binding_expired_release.notify_one();
    }
}

#[async_trait::async_trait]
impl ProviderLifecycleEventRepository for CoordinatedLifecycleEvents {
    async fn append(
        &self,
        events: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<(), ProviderLifecycleRepositoryError> {
        let has_transcript_associated = events.iter().any(|event| {
            matches!(
                event.clone().into_parts().1,
                ProviderLifecycleEvent::TranscriptAssociated { .. }
            )
        });
        let has_binding_expired = events.iter().any(|event| {
            matches!(
                event.clone().into_parts().1,
                ProviderLifecycleEvent::BindingExpired { .. }
            )
        });
        if has_transcript_associated {
            self.transcript_associated.notify_one();
        }
        if has_binding_expired && self.block_binding_expired.swap(false, Ordering::SeqCst) {
            self.binding_expired_entered.notify_one();
            self.binding_expired_release.notified().await;
        }
        self.stored.lock().unwrap().extend(events);
        Ok(())
    }

    async fn load_scope(
        &self,
        scope: &ProviderLifecycleScope,
    ) -> Result<Vec<ScopedProviderLifecycleEvent>, ProviderLifecycleRepositoryError> {
        Ok(self
            .stored
            .lock()
            .unwrap()
            .clone()
            .into_iter()
            .filter(|event| event.clone().into_parts().0 == *scope)
            .collect())
    }
}

#[derive(Default)]
struct NoopProviderExecutionTreeStops;

#[async_trait::async_trait]
impl ProviderExecutionTreeStopTransaction for NoopProviderExecutionTreeStops {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        releashd::test_support::integration::platform::WorktreeMutationGuard,
        ProviderLifecycleIngressUsecaseError,
    > {
        releashd::test_support::integration::platform::WorktreeOperations::default()
            .mutate(path)
            .map_err(|_| ProviderLifecycleIngressUsecaseError::Conflict)
    }

    async fn commit_provider_stop(
        &self,
        _command: ProviderExecutionTreeStopCommand,
        _lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<ProviderStopCommit, ProviderLifecycleIngressUsecaseError> {
        Ok(ProviderStopCommit {
            received_stop: None,
            follow_up: Box::pin(async { Ok(()) }),
        })
    }
}

#[derive(Default)]
struct RecordingResumeLaunches {
    prepare_stopped: Mutex<Option<releashd::test_support::integration::platform::OperationStopped>>,
    launches: Mutex<Vec<ProviderSessionLaunch>>,
    cleanups: Mutex<Vec<String>>,
    armed: Mutex<Vec<ArmedProviderLifecycle>>,
    initial_hook_warning: Mutex<
        Option<releashd::test_support::integration::providers::ProviderLifecycleUnavailableReason>,
    >,
}

impl ProviderAgentLaunchGateway for RecordingResumeLaunches {
    fn prepare(
        &self,
        target: &releashd::test_support::integration::sessions::ProviderLaunchTarget<'_>,
        _executable: ResolvedProviderExecutable,
        launch: ProviderSessionLaunch,
    ) -> Result<PreparedProviderLaunch, ProviderAgentLaunchGatewayError> {
        let armed = target.armed();
        if let Some(stopped) = *self.prepare_stopped.lock().unwrap() {
            return Err(ProviderAgentLaunchGatewayError::Technical(stopped.into()));
        }
        self.armed.lock().unwrap().push(armed.clone());
        self.launches.lock().unwrap().push(launch);
        PreparedProviderLaunch::new(
            "provider",
            vec![],
            &ChildProcessEnvironment::new(vec![]).unwrap(),
            &CliSearchPath::new("/bin".as_ref(), None),
            target,
            None,
            None,
            *self.initial_hook_warning.lock().unwrap(),
        )
        .map_err(|_| ProviderAgentLaunchGatewayError::InvalidInput)
    }

    fn cleanup(&self, agent_session_id: &str) -> Result<(), ProviderAgentLaunchGatewayError> {
        self.cleanups
            .lock()
            .unwrap()
            .push(agent_session_id.to_string());
        Ok(())
    }
}

struct AlwaysProviderAvailable;

impl ProviderAvailabilityReader for AlwaysProviderAvailable {
    fn is_available(&self, _provider: ProviderKind) -> bool {
        true
    }

    fn resolved_executable(&self, _provider: ProviderKind) -> Option<ResolvedProviderExecutable> {
        Some(ResolvedProviderExecutable::new("/provider".into()).unwrap())
    }
}

struct LifecycleTerminal {
    presence: Mutex<ManagedPtyPresence>,
    runtime_generation: Mutex<u64>,
    fail_spawn: Mutex<bool>,
    fail_stop: Mutex<bool>,
    spawn_count: Mutex<usize>,
    first_spawn_entered: Mutex<Option<mpsc::Sender<()>>>,
    first_spawn_release: Mutex<Option<mpsc::Receiver<()>>>,
    first_stop_entered: Mutex<Option<mpsc::Sender<()>>>,
    first_stop_release: Mutex<Option<mpsc::Receiver<()>>>,
    stops: Mutex<Vec<TerminalSurfaceOwner>>,
    deletes: Mutex<Vec<TerminalSurfaceOwner>>,
}

struct SaveFailingAgentSessionRepository {
    inner: Arc<LocalAgentSessionRepository>,
}

#[async_trait::async_trait]
impl AgentSessionRepository for SaveFailingAgentSessionRepository {
    async fn find_for_activity(
        &self,
        _: &str,
    ) -> Result<
        Option<releashd::test_support::integration::sessions::SessionActivityRecording>,
        AgentSessionRepositoryError,
    > {
        panic!("unexpected activity read")
    }
    async fn save_activity(
        &self,
        _: releashd::test_support::integration::sessions::AcceptedActivityObservation,
        _: &str,
    ) -> Result<
        releashd::test_support::integration::sessions::SessionActivityRecording,
        AgentSessionRepositoryError,
    > {
        panic!("unexpected activity write")
    }

    async fn create(
        &self,
        session: releashd::test_support::integration::sessions::AgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        self.inner.create(session, caller_request_id).await
    }

    async fn create_with_lifecycle_events(
        &self,
        session: releashd::test_support::integration::sessions::AgentSession,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        self.inner
            .create_with_lifecycle_events(session, lifecycle_events, caller_request_id)
            .await
    }

    async fn find(
        &self,
        session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionRepositoryError> {
        self.inner.find(session_id).await
    }

    async fn save(
        &self,
        _session: VersionedAgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::Unavailable)
    }

    async fn remove(
        &self,
        session: VersionedAgentSession,
        authorization: releashd::test_support::integration::sessions::AgentSessionRemovalAuthorization,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        self.inner
            .remove(session, authorization, caller_request_id)
            .await
    }
}

impl LifecycleTerminal {
    fn new(presence: ManagedPtyPresence) -> Self {
        Self {
            presence: Mutex::new(presence),
            runtime_generation: Mutex::new(1),
            fail_spawn: Mutex::new(false),
            fail_stop: Mutex::new(false),
            spawn_count: Mutex::new(0),
            first_spawn_entered: Mutex::new(None),
            first_spawn_release: Mutex::new(None),
            first_stop_entered: Mutex::new(None),
            first_stop_release: Mutex::new(None),
            stops: Mutex::new(Vec::new()),
            deletes: Mutex::new(Vec::new()),
        }
    }
}

impl ProviderAgentTerminalGateway for LifecycleTerminal {
    fn spawn(
        &self,
        _owner: TerminalSurfaceOwner,
        _worktree_path: &str,
        _launch: PreparedProviderLaunch,
        _rows: u16,
        _cols: u16,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        let should_block = {
            let mut spawn_count = self.spawn_count.lock().unwrap();
            *spawn_count += 1;
            *spawn_count == 1
        };
        if should_block {
            if let Some(sender) = self.first_spawn_entered.lock().unwrap().take() {
                sender.send(()).unwrap();
            }
            if let Some(receiver) = self.first_spawn_release.lock().unwrap().take() {
                receiver
                    .recv_timeout(Duration::from_secs(1))
                    .expect("端末起動の再開を待機中。起動開始を通知済み、再開通知は未受信");
            }
        }
        if *self.fail_spawn.lock().unwrap() {
            return Err(ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature:
                        releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                    message: "test terminal spawn failure".to_string(),
                },
            ));
        }
        *self.runtime_generation.lock().unwrap() += 1;
        *self.presence.lock().unwrap() = ManagedPtyPresence::Live;
        Ok(())
    }

    fn presence(
        &self,
        _owner: &TerminalSurfaceOwner,
    ) -> Result<ManagedPtyPresence, ProviderAgentTerminalGatewayError> {
        Ok(*self.presence.lock().unwrap())
    }

    fn stop_preserving_checkpoint(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        if let Some(sender) = self.first_stop_entered.lock().unwrap().take() {
            sender.send(()).unwrap();
        }
        if let Some(receiver) = self.first_stop_release.lock().unwrap().take() {
            receiver
                .recv_timeout(Duration::from_secs(1))
                .expect("端末停止の再開を待機中。停止開始を通知済み、再開通知は未受信");
        }
        self.stops.lock().unwrap().push(owner.clone());
        if *self.fail_stop.lock().unwrap() {
            return Err(ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            ));
        }
        *self.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
        Ok(())
    }

    fn delete(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.deletes.lock().unwrap().push(owner.clone());
        *self.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
        Ok(())
    }

    fn is_current_runtime_generation(
        &self,
        _owner: &TerminalSurfaceOwner,
        runtime_generation: u64,
    ) -> Result<bool, ProviderAgentTerminalGatewayError> {
        Ok(*self.runtime_generation.lock().unwrap() == runtime_generation)
    }
}

struct LifecycleTestContext {
    _directory: tempfile::TempDir,
    store: Arc<LocalEventStore>,
    sessions: Arc<AgentSessionUsecase>,
    lifecycle: Arc<AgentSessionLifecycleUsecase>,
    launches: Arc<RecordingResumeLaunches>,
    terminal: Arc<LifecycleTerminal>,
    provider_lifecycle: Arc<ProviderLifecycleUsecase>,
    hook_health: Arc<ProviderHookHealthUsecase>,
    change_notifier: Arc<RecordingChangeNotifier>,
    execution_trees: Arc<RecordingExecutionTrees>,
}

pub(super) fn session_openings(
    subscriptions: releashd::test_support::integration::subscriptions::StateSubscriptionUsecase,
) -> Arc<releashd::test_support::integration::sessions::AgentSessionOpeningUsecase> {
    let context = setup();
    Arc::new(
        releashd::test_support::integration::sessions::AgentSessionOpeningUsecase::new(
            Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
            context.sessions,
            context.lifecycle,
            subscriptions,
        ),
    )
}
fn setup() -> LifecycleTestContext {
    setup_with_lifecycle_events(Arc::new(NoopLifecycleEvents))
}

#[tokio::test]
pub async fn test_worktree削除中_sessionのopen_resume_restore_deleteを副作用前に拒否する() {
    // Given
    let context = setup();
    let id = "deleting-session";
    context
        .sessions
        .create(
            id,
            WorkspaceIdentity::new(context._directory.path().to_str().unwrap()),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location(id),
            "create",
        )
        .await
        .unwrap();
    let before = context.sessions.find(id).await.unwrap().unwrap();
    let _deletion = context
        .execution_trees
        .worktree_operations
        .delete(context._directory.path().to_str().unwrap())
        .await
        .unwrap();
    // When / Then
    assert_eq!(
        context.lifecycle.open(id, "open").await,
        Err(AgentSessionOpenFailure::Procedure(
            AgentSessionLifecycleUsecaseError::Conflict(
                (releashd::test_support::integration::workflow::WorkflowError::Conflict(
                    "worktree deletion is in progress".into()
                ))
                .into()
            )
        ))
    );
    assert_eq!(
        context
            .lifecycle
            .ensure_provider_running(id, id, 24, 80, "resume")
            .await,
        Err(AgentSessionLifecycleUsecaseError::Conflict(
            (releashd::test_support::integration::workflow::WorkflowError::Conflict(
                "worktree deletion is in progress".into()
            ))
            .into()
        ))
    );
    assert_eq!(
        context
            .lifecycle
            .restore(id, 24, 80, "restore")
            .await
            .map(|(outcome, _)| outcome),
        Err(AgentSessionLifecycleUsecaseError::Conflict(
            (releashd::test_support::integration::workflow::WorkflowError::Conflict(
                "worktree deletion is in progress".into()
            ))
            .into()
        ))
    );
    assert_eq!(
        context.lifecycle.delete(id, "delete").await,
        Err(AgentSessionLifecycleUsecaseError::Conflict(
            (releashd::test_support::integration::workflow::WorkflowError::Conflict(
                "worktree deletion is in progress".into()
            ))
            .into()
        ))
    );
    assert_eq!(context.sessions.find(id).await.unwrap().unwrap(), before);
    assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
    assert!(context.terminal.stops.lock().unwrap().is_empty());
}

fn setup_with_lifecycle_events(
    lifecycle_events: Arc<dyn ProviderLifecycleEventRepository>,
) -> LifecycleTestContext {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(LocalAgentSessionRepository::new(store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        lifecycle_events,
    ));
    let launches = Arc::new(RecordingResumeLaunches::default());
    let terminal = Arc::new(LifecycleTerminal::new(ManagedPtyPresence::Live));
    let hook_health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
        MemoryHookHealthRepository::default(),
    )));
    let change_notifier = Arc::new(RecordingChangeNotifier::default());
    let execution_trees = Arc::new(RecordingExecutionTrees {
        store: Some(store.clone()),
        ..Default::default()
    });
    let usecase = Arc::new(AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        sessions.clone(),
        lifecycle.clone(),
        ProviderAgentRuntime::new(
            Arc::new(AlwaysProviderAvailable),
            launches.clone(),
            terminal.clone(),
        ),
        hook_health.clone(),
        change_notifier.subscriptions.clone(),
        execution_trees.clone(),
        releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository::new(
            store.clone(),
            std::sync::Arc::new(FailureRecordStore::default()),
        ),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    ));
    LifecycleTestContext {
        _directory: directory,
        store,
        sessions,
        lifecycle: usecase,
        launches,
        terminal,
        provider_lifecycle: lifecycle,
        hook_health,
        change_notifier,
        execution_trees,
    }
}

struct ActivityStopExclusionFixture {
    context: LifecycleTestContext,
    ingress: ProviderLifecycleIngressUsecase,
    armed: ArmedProviderLifecycle,
    scope: ProviderLifecycleScope,
    agent_session_id: String,
    workflow_execution_id: String,
    node_execution_id: String,
    provider_session_id: String,
}

async fn setup_activity_stop_exclusion(case_name: &str) -> ActivityStopExclusionFixture {
    setup_activity_stop_exclusion_with_events(case_name, Arc::new(NoopLifecycleEvents)).await
}

async fn setup_activity_stop_exclusion_with_events(
    case_name: &str,
    lifecycle_events: Arc<dyn ProviderLifecycleEventRepository>,
) -> ActivityStopExclusionFixture {
    let context = setup_with_lifecycle_events(lifecycle_events);
    let agent_session_id = format!("agent-activity-stop-{case_name}");
    let workflow_execution_id = format!("workflow-activity-stop-{case_name}");
    let node_execution_id = format!("node-activity-stop-{case_name}");
    let provider_session_id = format!("provider-activity-stop-{case_name}");
    seed_workflow_session_facts(
        &context.store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: context._directory.path().to_str().unwrap(),
            provider: ProviderKind::Claude,
            workflow_execution_id: &workflow_execution_id,
            node_execution_id: &node_execution_id,
            session_id: &agent_session_id,
            initial_instruction_admitted: false,
        },
    )
    .await
    .unwrap();
    context
        .sessions
        .create(
            &agent_session_id,
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            workflow_location(&workflow_execution_id, &node_execution_id),
            &format!("create-{case_name}"),
        )
        .await
        .unwrap();
    let ingress = ProviderLifecycleIngressUsecase::new(
        std::sync::Arc::new(
            releashd::test_support::integration::providers::LocalProviderPayloadInterpreter,
        ),
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        context.provider_lifecycle.clone(),
        context.sessions.clone(),
        context.hook_health.clone(),
        (
            Arc::new(LocalAgentSessionRepository::new(context.store.clone())),
            Arc::new(NoopProviderExecutionTreeStops),
        ),
        context.change_notifier.subscriptions.clone(),
    );
    let slot_id = ProviderLifecycleSlotId::new(format!("slot-activity-stop-{case_name}")).unwrap();
    let scope = ProviderLifecycleScope::new(&agent_session_id).unwrap();
    let armed = context
        .provider_lifecycle
        .arm(slot_id.clone(), ProviderKind::Claude, scope.clone())
        .await
        .unwrap();
    assert_eq!(
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Claude,
                    scope.clone(),
                    provider_session_id.clone(),
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );

    ActivityStopExclusionFixture {
        context,
        ingress,
        armed,
        scope,
        agent_session_id,
        workflow_execution_id,
        node_execution_id,
        provider_session_id,
    }
}

async fn activity_fact_count(store: &Arc<LocalEventStore>, tree_id: &str) -> usize {
    releashd::test_support::integration::workflow::read_tree_records(store, tree_id)
        .await
        .unwrap()
        .into_iter()
        .filter(|record| matches!(record.fact, NodeFact::AgentActivityObserved(_)))
        .count()
}

async fn stop_activity_fixture(fixture: &ActivityStopExclusionFixture, caller_suffix: &str) {
    fixture
        .context
        .lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            &fixture.agent_session_id,
            &fixture.node_execution_id,
            &format!("stop-{caller_suffix}"),
        )
        .await
        .unwrap();
    fixture
        .context
        .lifecycle
        .observe_process_exit(
            &fixture.agent_session_id,
            1,
            Some(0),
            &format!("exit-{caller_suffix}"),
        )
        .await
        .unwrap();
}

async fn observe_working(fixture: &ActivityStopExclusionFixture) -> ProviderLifecycleIngressResult {
    observe_working_with_transcript(fixture, None).await
}

async fn observe_working_with_transcript(
    fixture: &ActivityStopExclusionFixture,
    transcript_ref: Option<String>,
) -> ProviderLifecycleIngressResult {
    fixture
        .ingress
        .receive(
            fixture.armed.slot_id(),
            fixture.armed.capability(),
            ProviderLifecycleSignal::activity_observed(
                fixture.armed.binding_id(),
                ProviderKind::Claude,
                fixture.scope.clone(),
                fixture.provider_session_id.clone(),
                transcript_ref.as_deref(),
                AgentSessionActivity::Working,
            )
            .unwrap(),
        )
        .await
        .unwrap()
}

async fn assert_paused_activity(
    fixture: &ActivityStopExclusionFixture,
    expected: AgentSessionActivity,
) {
    let session = fixture
        .context
        .sessions
        .find(&fixture.agent_session_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.session().lifecycle(), AgentSessionLifecycle::Paused);
    let records = releashd::test_support::integration::workflow::read_tree_records(
        &fixture.context.store,
        &fixture.workflow_execution_id,
    )
    .await
    .unwrap();
    let activity = records
        .iter()
        .filter(|r| r.meta.node_execution_id.as_str() == fixture.node_execution_id)
        .fold(
            releashd::test_support::integration::workflow::SessionActivity::default(),
            |activity, r| activity.after_fact(&r.fact),
        );
    assert_eq!(activity.current(), expected);
}

#[tokio::test]
pub async fn test_活動観測と停止_到着順に従い停止後のworkingを拒否する() {
    // Given: 停止経路が活動観測より先に確定した AgentSession
    let stop_first = setup_activity_stop_exclusion("stop-first").await;
    stop_activity_fixture(&stop_first, "stop-first").await;
    let facts_after_stop =
        activity_fact_count(&stop_first.context.store, &stop_first.workflow_execution_id).await;

    // When: binding 解放後に Working が到着する
    let rejected = observe_working(&stop_first).await;

    // Then: 後着の活動観測は拒否され、活動事実と停止状態を変えない
    assert_eq!(
        rejected,
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingNotActive)
    );
    assert_eq!(
        activity_fact_count(&stop_first.context.store, &stop_first.workflow_execution_id,).await,
        facts_after_stop
    );
    assert_paused_activity(&stop_first, AgentSessionActivity::AwaitingInstruction).await;

    // Given: Working が停止経路より先に受理された AgentSession
    let activity_first = setup_activity_stop_exclusion("activity-first").await;
    assert_eq!(
        observe_working(&activity_first).await,
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(
        activity_fact_count(
            &activity_first.context.store,
            &activity_first.workflow_execution_id,
        )
        .await,
        1
    );

    // When: 活動観測の後に停止経路を確定する
    stop_activity_fixture(&activity_first, "activity-first").await;

    // Then: 最終状態は停止側の値となり、停止は活動観測事実を追加しない
    assert_paused_activity(&activity_first, AgentSessionActivity::Working).await;
    assert_eq!(
        activity_fact_count(
            &activity_first.context.store,
            &activity_first.workflow_execution_id,
        )
        .await,
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_活動観測と停止_operation_lockが受理とbinding解放を直列化する() {
    // Given: 停止処理が operation lock を保持したまま terminal 停止へ到達している
    let receive_events = Arc::new(CoordinatedLifecycleEvents::default());
    let receive_fixture = Arc::new(
        setup_activity_stop_exclusion_with_events("receive-lock", receive_events.clone()).await,
    );
    let (stop_entered_sender, stop_entered_receiver) = mpsc::channel();
    let (stop_release_sender, stop_release_receiver) = mpsc::channel();
    *receive_fixture
        .context
        .terminal
        .first_stop_entered
        .lock()
        .unwrap() = Some(stop_entered_sender);
    *receive_fixture
        .context
        .terminal
        .first_stop_release
        .lock()
        .unwrap() = Some(stop_release_receiver);
    let stop = tokio::spawn({
        let fixture = receive_fixture.clone();
        async move {
            stop_activity_fixture(&fixture, "receive-lock").await;
        }
    });
    stop_entered_receiver
        .recv_timeout(Duration::from_secs(1))
        .expect("端末停止の開始を待機中。開始通知は未受信");
    // When
    let activity =
        observe_working_with_transcript(&receive_fixture, Some("transcript-receive-lock".into()));
    tokio::pin!(activity);
    let activity_pending = futures_util::poll!(&mut activity).is_pending();
    let lifecycle_received_before_stop =
        futures_util::poll!(Box::pin(receive_events.transcript_associated.notified())).is_ready();
    stop_release_sender.send(()).unwrap();
    stop.await.unwrap();
    assert!(activity_pending, "停止中に活動観測が完了した");
    let activity_result = activity.await;

    // Then: lifecycle 受理も停止確定後となり、解放済み binding として拒否される
    assert!(
        !lifecycle_received_before_stop,
        "活動 signal の lifecycle 受理を operation lock より先に行ってはならない"
    );
    assert_eq!(
        activity_result,
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingNotActive)
    );
    assert_eq!(
        activity_fact_count(
            &receive_fixture.context.store,
            &receive_fixture.workflow_execution_id,
        )
        .await,
        0
    );
    assert_paused_activity(&receive_fixture, AgentSessionActivity::AwaitingInstruction).await;

    // Given: 停止状態を保存し、binding 解放 event の永続化へ到達した停止処理
    let release_events = Arc::new(CoordinatedLifecycleEvents::default());
    release_events.block_next_binding_expired();
    let release_fixture = Arc::new(
        setup_activity_stop_exclusion_with_events("release-lock", release_events.clone()).await,
    );
    let stop = tokio::spawn({
        let fixture = release_fixture.clone();
        async move {
            stop_activity_fixture(&fixture, "release-lock").await;
        }
    });
    tokio::time::timeout(
        Duration::from_secs(1),
        release_events.binding_expired_entered.notified(),
    )
    .await
    .expect("紐付け解放の記録開始を待機中。記録開始の通知は未受信");

    // When: binding 解放の完了前に同じ AgentSession の operation lock を取得する
    let operation_was_available = futures_util::poll!(Box::pin(
        release_fixture
            .context
            .sessions
            .lock_operation(&release_fixture.agent_session_id)
    ))
    .is_ready();
    let activity = observe_working(&release_fixture);
    tokio::pin!(activity);
    let activity_pending = futures_util::poll!(&mut activity).is_pending();
    release_events.release_binding_expired();
    stop.await.unwrap();
    assert!(activity_pending, "停止中に活動観測が完了した");
    let activity_result = activity.await;

    // Then: binding 解放まで lock は保持され、活動観測は停止後に拒否される
    assert!(
        !operation_was_available,
        "binding 解放が完了する前に operation lock を解放してはならない"
    );
    assert_eq!(
        activity_result,
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingNotActive)
    );
    assert_eq!(
        activity_fact_count(
            &release_fixture.context.store,
            &release_fixture.workflow_execution_id,
        )
        .await,
        0
    );
    assert_paused_activity(&release_fixture, AgentSessionActivity::AwaitingInstruction).await;
}

#[tokio::test]
pub async fn test_workflow所有agent_session停止_checkpointとprovider参照を保持してresumeできる() {
    // Given
    let LifecycleTestContext {
        _directory,
        store,
        sessions,
        lifecycle,
        launches,
        terminal,
        provider_lifecycle,
        ..
    } = setup();
    seed_workflow_session_facts(
        &store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: _directory.path().to_str().unwrap(),
            provider: ProviderKind::Claude,
            workflow_execution_id: "workflow-1",
            node_execution_id: "node-1",
            session_id: "workflow-agent",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    sessions
        .create(
            "workflow-agent",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            workflow_location("workflow-1", "node-1"),
            "create-workflow-agent",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "workflow-agent",
            "provider-1",
            Some("provider://transcript/1"),
            "associate-workflow-agent",
        )
        .await
        .unwrap();
    let scope = ProviderLifecycleScope::new("workflow-agent").unwrap();
    provider_lifecycle
        .arm(
            ProviderLifecycleSlotId::new("workflow-agent-slot").unwrap(),
            ProviderKind::Claude,
            scope.clone(),
        )
        .await
        .unwrap();

    assert_eq!(
        lifecycle
            .ensure_provider_running(
                "workflow-agent",
                "node-1",
                24,
                80,
                "ensure-open-workflow-agent"
            )
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Attached
    );
    assert!(launches.launches.lock().unwrap().is_empty());

    // When
    lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            "workflow-agent",
            "node-1",
            "stop-workflow-agent",
        )
        .await
        .unwrap();

    // Then
    let stopped = sessions.find("workflow-agent").await.unwrap().unwrap();
    assert_eq!(stopped.session().lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(stopped.session().provider_session_id(), Some("provider-1"));
    assert_eq!(
        stopped.session().transcript_ref(),
        Some("provider://transcript/1")
    );
    assert_eq!(
        *terminal.presence.lock().unwrap(),
        ManagedPtyPresence::ConfirmedAbsent
    );
    assert_eq!(terminal.stops.lock().unwrap().len(), 1);
    assert!(terminal.deletes.lock().unwrap().is_empty());
    assert_eq!(
        launches.cleanups.lock().unwrap().as_slice(),
        &["workflow-agent"]
    );
    assert!(provider_lifecycle
        .active_launch_id(ProviderKind::Claude, &scope)
        .await
        .unwrap()
        .is_none());

    assert_eq!(
        lifecycle
            .ensure_provider_running("workflow-agent", "node-1", 24, 80, "resume-workflow-agent")
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    assert_eq!(
        launches.launches.lock().unwrap().as_slice(),
        &[releashd::test_support::integration::sessions::resume_launch("provider-1").unwrap()]
    );
    assert_eq!(
        sessions
            .find("workflow-agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Open
    );

    // When
    lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            "workflow-agent",
            "node-1",
            "stop-workflow-agent",
        )
        .await
        .unwrap();
    let stopped_again = sessions.find("workflow-agent").await.unwrap().unwrap();
    // Then
    assert_eq!(
        stopped_again.session().lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert!(stopped_again.revision() > stopped.revision());
}

#[tokio::test]
pub async fn test_アーカイブ済み会話_ensure_provider_runningは起動せず拒否する() {
    // Given
    let LifecycleTestContext {
        _directory,
        store,
        sessions,
        lifecycle,
        launches,
        ..
    } = setup();
    sessions
        .create(
            "archived-agent",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("archived-agent"),
            "create-archived-agent",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "archived-agent",
            "provider-archived-agent",
            None,
            "associate-archived-agent",
        )
        .await
        .unwrap();
    archive_session(&store, "archived-agent").await;
    assert_eq!(
        sessions
            .find("archived-agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Archived
    );

    // When
    let error = lifecycle
        .ensure_provider_running(
            "archived-agent",
            "archived-agent",
            24,
            80,
            "ensure-archived-agent",
        )
        .await
        .unwrap_err();

    // Then
    assert_eq!(error, AgentSessionLifecycleUsecaseError::InvalidOperation);
    assert!(launches.launches.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_session起動木node終端停止_checkpoint保持とlaunch資源解放まで行う() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        provider_lifecycle,
        ..
    } = setup();
    sessions
        .create(
            "standalone-agent",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("standalone-agent"),
            "create-standalone-agent",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "standalone-agent",
            "provider-standalone",
            Some("provider://transcript/standalone"),
            "associate-standalone-agent",
        )
        .await
        .unwrap();
    let scope = ProviderLifecycleScope::new("standalone-agent").unwrap();
    provider_lifecycle
        .arm(
            ProviderLifecycleSlotId::new("standalone-agent-slot").unwrap(),
            ProviderKind::Claude,
            scope.clone(),
        )
        .await
        .unwrap();

    // When
    lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            "standalone-agent",
            "standalone-agent",
            "stop-standalone-agent",
        )
        .await
        .unwrap();

    // Then
    let stopped = sessions.find("standalone-agent").await.unwrap().unwrap();
    assert_eq!(stopped.session().lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(
        stopped.session().provider_session_id(),
        Some("provider-standalone")
    );
    assert_eq!(
        stopped.session().transcript_ref(),
        Some("provider://transcript/standalone")
    );
    assert_eq!(
        *terminal.presence.lock().unwrap(),
        ManagedPtyPresence::ConfirmedAbsent
    );
    assert_eq!(terminal.stops.lock().unwrap().len(), 1);
    assert_eq!(
        launches.cleanups.lock().unwrap().as_slice(),
        &["standalone-agent"]
    );
    assert!(provider_lifecycle
        .active_launch_id(ProviderKind::Claude, &scope)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
pub async fn test_workflow所有agent_session停止_provider未確定でもgcせずpausedで保持する() {
    // Given
    let LifecycleTestContext {
        _directory,
        store,
        sessions,
        lifecycle,
        terminal,
        ..
    } = setup();
    seed_workflow_session_facts(
        &store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: _directory.path().to_str().unwrap(),
            provider: ProviderKind::Codex,
            workflow_execution_id: "workflow-1",
            node_execution_id: "node-1",
            session_id: "workflow-agent-unknown",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    sessions
        .create(
            "workflow-agent-unknown",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            workflow_location("workflow-1", "node-1"),
            "create-workflow-agent-unknown",
        )
        .await
        .unwrap();

    // When
    lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            "workflow-agent-unknown",
            "node-1",
            "stop-workflow-agent-unknown",
        )
        .await
        .unwrap();

    // Then
    assert_eq!(
        lifecycle
            .open("workflow-agent-unknown", "open-workflow-agent-unknown")
            .await,
        Err(AgentSessionOpenFailure::Procedure(
            AgentSessionLifecycleUsecaseError::InvalidOperation
        ))
    );
    assert_eq!(
        lifecycle
            .reconcile_garbage_collection(
                "workflow-agent-unknown",
                "reconcile-workflow-agent-unknown",
            )
            .await
            .unwrap(),
        releashd::test_support::integration::sessions::AgentSessionGarbageCollectionOutcome::Retained
    );
    let retained = sessions
        .find("workflow-agent-unknown")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        retained.session().lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert_eq!(retained.session().provider_session_id(), None);
    assert!(terminal.deletes.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_実行木node終端停止_node不一致と停止失敗ではsettleしない() {
    // Given
    let LifecycleTestContext {
        _directory,
        store,
        sessions,
        lifecycle,
        launches,
        terminal,
        ..
    } = setup();
    seed_workflow_session_facts(
        &store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: _directory.path().to_str().unwrap(),
            provider: ProviderKind::Claude,
            workflow_execution_id: "workflow-1",
            node_execution_id: "node-1",
            session_id: "workflow-agent",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    sessions
        .create(
            "workflow-agent",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            workflow_location("workflow-1", "node-1"),
            "create-workflow-agent",
        )
        .await
        .unwrap();
    sessions
        .create(
            "manual-agent",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("manual-agent"),
            "create-manual-agent",
        )
        .await
        .unwrap();

    // When
    assert_eq!(
        lifecycle
            .stop_for_terminal_execution_tree_node_preserving_checkpoint(
                "workflow-agent",
                "different-node",
                "stop-wrong-node",
            )
            .await
            .unwrap_err(),
        releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError::InvalidOperation
    );
    assert_eq!(
        lifecycle
            .stop_for_terminal_execution_tree_node_preserving_checkpoint(
                "manual-agent",
                "node-1",
                "stop-manual-agent",
            )
            .await
            .unwrap_err(),
        releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError::InvalidOperation
    );
    // Then
    assert!(terminal.stops.lock().unwrap().is_empty());

    *terminal.fail_stop.lock().unwrap() = true;
    assert_eq!(
        lifecycle
            .stop_for_terminal_execution_tree_node_preserving_checkpoint(
                "workflow-agent",
                "node-1",
                "stop-failure",
            )
            .await
            .unwrap_err(),
        releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError::Terminal(
            releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
                    message: "unavailable".into()
                }
            )
        )
    );
    assert_eq!(
        sessions
            .find("workflow-agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Open
    );
    assert!(launches.cleanups.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_lifecycle_exit_resume_archive_restore_deleteを接続する() {
    // Given
    let LifecycleTestContext {
        _directory,
        store,
        sessions,
        lifecycle,
        launches,
        terminal,
        provider_lifecycle,
        ..
    } = setup();
    sessions
        .create(
            "agent-1",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-1"),
            "create-1",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session("agent-1", "provider-1", None, "associate-1")
        .await
        .unwrap();

    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    // When
    lifecycle
        .observe_process_exit("agent-1", 1, Some(0), "exit-1")
        .await
        .unwrap();
    // Then
    assert_eq!(
        sessions
            .find("agent-1")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert_eq!(
        lifecycle
            .ensure_provider_running("agent-1", "agent-1", 24, 80, "resume-1")
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    assert_eq!(
        launches.launches.lock().unwrap().as_slice(),
        &[releashd::test_support::integration::sessions::resume_launch("provider-1").unwrap()]
    );

    archive_running_session(&store, &lifecycle, "agent-1").await;

    assert_eq!(terminal.stops.lock().unwrap().len(), 1);
    assert_eq!(
        launches.cleanups.lock().unwrap().as_slice(),
        &["agent-1", "agent-1"]
    );
    let archived_binding = launches.armed.lock().unwrap()[0].clone();
    assert_eq!(
        provider_lifecycle
            .receive(
                archived_binding.slot_id(),
                archived_binding.capability(),
                releashd::test_support::integration::providers::ProviderLifecycleSignal::session_started(
                    archived_binding.binding_id(),
                    archived_binding.provider(),
                    archived_binding.scope().clone(),
                    "provider-1",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap(),
        releashd::test_support::integration::providers::ProviderLifecycleIngressResult::Rejected(
            releashd::test_support::integration::providers::ProviderLifecycleRejection::BindingNotActive,
        )
    );
    *terminal.fail_spawn.lock().unwrap() = true;
    assert_eq!(
        lifecycle
            .restore("agent-1", 24, 80, "restore-1")
            .await
            .map(|(outcome, _)| outcome)
            .unwrap(),
        AgentSessionOpenOutcome::Restored
    );
    assert_eq!(
        sessions
            .find("agent-1")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert_eq!(*terminal.spawn_count.lock().unwrap(), 1);
    assert!(lifecycle
        .ensure_provider_running("agent-1", "agent-1", 24, 80, "resume-fail")
        .await
        .is_err());
    *terminal.fail_spawn.lock().unwrap() = false;
    assert_eq!(
        lifecycle
            .ensure_provider_running("agent-1", "agent-1", 24, 80, "resume-2")
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );

    archive_running_session(&store, &lifecycle, "agent-1").await;
    lifecycle.delete("agent-1", "delete-1").await.unwrap();
    assert!(sessions.find("agent-1").await.unwrap().is_none());
    assert_eq!(terminal.deletes.lock().unwrap().len(), 1);

    assert_eq!(
        launches.cleanups.lock().unwrap().as_slice(),
        &["agent-1", "agent-1", "agent-1", "agent-1", "agent-1"]
    );
}

#[tokio::test]
pub async fn test_会話操作_lifecycle_unknown_idのprocess_exitをgcする() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        provider_lifecycle,
        hook_health,
        ..
    } = setup();
    sessions
        .create(
            "agent-gc",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-gc"),
            "create-gc",
        )
        .await
        .unwrap();
    provider_lifecycle
        .arm(
            releashd::test_support::integration::providers::ProviderLifecycleSlotId::new(
                "launch-gc",
            )
            .unwrap(),
            ProviderKind::Codex,
            releashd::test_support::integration::providers::ProviderLifecycleScope::new("agent-gc")
                .unwrap(),
        )
        .await
        .unwrap();
    hook_health
        .record_launch(ProviderKind::Codex, "launch-gc", "launch-gc-request")
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;

    // When
    lifecycle
        .observe_process_exit("agent-gc", 1, Some(0), "exit-gc")
        .await
        .unwrap();

    // Then
    assert!(sessions.find("agent-gc").await.unwrap().is_none());
    assert_eq!(terminal.deletes.lock().unwrap().len(), 1);
    assert_eq!(launches.cleanups.lock().unwrap().as_slice(), &["agent-gc"]);
    let warnings = hook_health.warnings().await.unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].reason,
        releashd::test_support::integration::providers::ProviderLifecycleUnavailableReason::SessionStartDeadlineExceeded
    );
}

#[tokio::test]
pub async fn test_会話操作_open_liveと生死不明では既存状態を破壊しない() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        ..
    } = setup();
    sessions
        .create(
            "agent-open",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-open"),
            "create-open",
        )
        .await
        .unwrap();

    // When
    assert_eq!(
        lifecycle.open("agent-open", "open-live").await.unwrap(),
        AgentSessionOpenOutcome::Attached
    );
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::Unknown;
    assert_eq!(
        lifecycle.open("agent-open", "open-unknown").await,
        Err(AgentSessionOpenFailure::Indeterminate)
    );
    // Then
    assert!(sessions.find("agent-open").await.unwrap().is_some());
    assert!(launches.launches.lock().unwrap().is_empty());
    assert!(terminal.deletes.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_open_known_idの再開失敗はlifecycleを変更しない() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        ..
    } = setup();
    sessions
        .create(
            "agent-known",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-known"),
            "create-known",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session("agent-known", "provider-known", None, "associate-known")
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    *terminal.fail_spawn.lock().unwrap() = true;

    // When
    assert_eq!(
        lifecycle.open("agent-known", "open-known").await,
        Err(AgentSessionOpenFailure::Procedure(AgentSessionLifecycleUsecaseError::Terminal(
            releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                    message: "test terminal spawn failure".into()
                }
            )
        ))
    ));
    // Then
    assert_eq!(
        sessions
            .find("agent-known")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Open
    );
    assert_eq!(
        launches.launches.lock().unwrap().as_slice(),
        &[releashd::test_support::integration::sessions::resume_launch("provider-known").unwrap()]
    );
    assert!(terminal.deletes.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_open_pausedは同じ会話を再開しunknown_idはgcする() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        ..
    } = setup();
    sessions
        .create(
            "agent-paused",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-paused"),
            "create-paused",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session("agent-paused", "provider-paused", None, "associate-paused")
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    lifecycle
        .observe_process_exit("agent-paused", 1, Some(0), "exit-paused")
        .await
        .unwrap();

    // When
    assert_eq!(
        lifecycle.open("agent-paused", "open-paused").await.unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    // Then
    assert_eq!(
        launches.launches.lock().unwrap().as_slice(),
        &[
            releashd::test_support::integration::sessions::resume_launch("provider-paused")
                .unwrap()
        ]
    );

    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    sessions
        .create(
            "agent-orphan",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-orphan"),
            "create-orphan",
        )
        .await
        .unwrap();
    assert_eq!(
        lifecycle.open("agent-orphan", "open-orphan").await.unwrap(),
        AgentSessionOpenOutcome::GarbageCollected
    );
    assert!(sessions.find("agent-orphan").await.unwrap().is_none());
}

#[tokio::test]
pub async fn test_会話操作_gc再照合は確定不在かつunknown_idだけを削除する() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        terminal,
        ..
    } = setup();
    sessions
        .create(
            "agent-reconcile",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-reconcile"),
            "create-reconcile",
        )
        .await
        .unwrap();

    *terminal.presence.lock().unwrap() = ManagedPtyPresence::Unknown;
    // When
    assert_eq!(
        lifecycle
            .reconcile_garbage_collection("agent-reconcile", "reconcile-unknown")
            .await
            .unwrap(),
        releashd::test_support::integration::sessions::AgentSessionGarbageCollectionOutcome::Retained
    );
    // Then
    assert!(sessions.find("agent-reconcile").await.unwrap().is_some());

    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    assert_eq!(
        lifecycle
            .reconcile_garbage_collection("agent-reconcile", "reconcile-absent")
            .await
            .unwrap(),
        releashd::test_support::integration::sessions::AgentSessionGarbageCollectionOutcome::GarbageCollected
    );
    assert!(sessions.find("agent-reconcile").await.unwrap().is_none());
}

#[tokio::test]
pub async fn test_会話操作_resume_codexでも既知の配送失敗がなければ警告しない() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        terminal,
        hook_health,
        ..
    } = setup();
    sessions
        .create(
            "agent-hook",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-hook"),
            "create-hook",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session("agent-hook", "provider-hook", None, "associate-hook")
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    lifecycle
        .observe_process_exit("agent-hook", 1, Some(0), "exit-hook")
        .await
        .unwrap();

    // When
    assert_eq!(
        lifecycle
            .ensure_provider_running("agent-hook", "agent-hook", 24, 80, "resume-hook")
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    // Then
    assert!(hook_health.warnings().await.unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_resume_spawn失敗時は未起動launchのhook警告を残さない() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        launches,
        terminal,
        hook_health,
        ..
    } = setup();
    sessions
        .create(
            "agent-hook-spawn-failure",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-hook-spawn-failure"),
            "create-hook-spawn-failure",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "agent-hook-spawn-failure",
            "provider-hook-spawn-failure",
            None,
            "associate-hook-spawn-failure",
        )
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    lifecycle
        .observe_process_exit(
            "agent-hook-spawn-failure",
            1,
            Some(0),
            "exit-hook-spawn-failure",
        )
        .await
        .unwrap();
    *launches.initial_hook_warning.lock().unwrap() = Some(
        releashd::test_support::integration::providers::ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed,
    );
    *terminal.fail_spawn.lock().unwrap() = true;

    // When
    assert_eq!(
        lifecycle
            .ensure_provider_running("agent-hook-spawn-failure", "agent-hook-spawn-failure", 24, 80,
                "resume-hook-spawn-failure",
            )
            .await
            .unwrap_err(),
        releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError::Terminal(
            releashd::test_support::integration::sessions::ProviderAgentTerminalGatewayError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                    message: "test terminal spawn failure".into()
                }
            )
        ),
    );
    // Then
    assert!(hook_health.warnings().await.unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_resume状態保存失敗時は起動済みprocessを停止する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(LocalAgentSessionRepository::new(store.clone()));
    let seed = test_sessions(
        repository.clone(),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    );
    seed.create(
        "agent-save-failure",
        WorkspaceIdentity::new("/repo"),
        directory.path().to_str().unwrap(),
        ProviderKind::Claude,
        session_location("agent-save-failure"),
        "create-save-failure",
    )
    .await
    .unwrap();
    seed.associate_provider_session(
        "agent-save-failure",
        "provider-save-failure",
        None,
        "associate-save-failure",
    )
    .await
    .unwrap();
    seed.observe_process_exit("agent-save-failure", None, Some(0), "pause-save-failure")
        .await
        .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(SaveFailingAgentSessionRepository { inner: repository }),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    let provider_lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(NoopLifecycleEvents),
    ));
    let launches = Arc::new(RecordingResumeLaunches::default());
    let terminal = Arc::new(LifecycleTerminal::new(ManagedPtyPresence::ConfirmedAbsent));
    let hook_health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
        MemoryHookHealthRepository::default(),
    )));
    let lifecycle = AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        sessions,
        provider_lifecycle,
        ProviderAgentRuntime::new(
            Arc::new(AlwaysProviderAvailable),
            launches.clone(),
            terminal.clone(),
        ),
        hook_health,
        releashd::test_support::integration::subscriptions::test_subscriptions(),
        Arc::new(RecordingExecutionTrees {
            store: Some(store.clone()),
            ..Default::default()
        }),
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    );

    // When
    assert_eq!(
        lifecycle
            .ensure_provider_running("agent-save-failure", "agent-save-failure", 24, 80, "resume-save-failure")
            .await
            .unwrap_err(),
        releashd::test_support::integration::sessions::AgentSessionLifecycleUsecaseError::StorageUnavailable
    );
    // Then
    assert_eq!(
        *terminal.presence.lock().unwrap(),
        ManagedPtyPresence::ConfirmedAbsent
    );
    assert_eq!(terminal.stops.lock().unwrap().len(), 1);
    assert_eq!(
        launches.cleanups.lock().unwrap().as_slice(),
        &["agent-save-failure"]
    );
}

#[tokio::test]
pub async fn test_会話操作_resume_残存bindingを解放して単一launchにする() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        terminal,
        provider_lifecycle,
        ..
    } = setup();
    sessions
        .create(
            "agent-stale-binding",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-stale-binding"),
            "create-stale-binding",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "agent-stale-binding",
            "provider-stale-binding",
            None,
            "associate-stale-binding",
        )
        .await
        .unwrap();
    sessions
        .observe_process_exit("agent-stale-binding", None, Some(0), "pause-stale-binding")
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    let scope = ProviderLifecycleScope::new("agent-stale-binding").unwrap();
    let old_slot = ProviderLifecycleSlotId::new("old-slot").unwrap();
    provider_lifecycle
        .arm(old_slot.clone(), ProviderKind::Claude, scope.clone())
        .await
        .unwrap();

    // When
    assert_eq!(
        lifecycle
            .ensure_provider_running(
                "agent-stale-binding",
                "agent-stale-binding",
                24,
                80,
                "resume-stale-binding"
            )
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    // Then
    let active = provider_lifecycle
        .active_launch_id(ProviderKind::Claude, &scope)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(active, old_slot);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_会話操作_resume_同一sessionへの並行要求はptyを一度だけ起動する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(LocalAgentSessionRepository::new(store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    sessions
        .create(
            "agent-concurrent-resume",
            WorkspaceIdentity::new("/repo"),
            directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent-concurrent-resume"),
            "create-concurrent-resume",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "agent-concurrent-resume",
            "provider-concurrent-resume",
            None,
            "associate-concurrent-resume",
        )
        .await
        .unwrap();
    sessions
        .observe_process_exit(
            "agent-concurrent-resume",
            None,
            Some(0),
            "pause-concurrent-resume",
        )
        .await
        .unwrap();

    let provider_lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(NoopLifecycleEvents),
    ));
    let launches = Arc::new(RecordingResumeLaunches::default());
    let terminal = Arc::new(LifecycleTerminal::new(ManagedPtyPresence::ConfirmedAbsent));
    let (entered_sender, entered_receiver) = mpsc::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    *terminal.first_spawn_entered.lock().unwrap() = Some(entered_sender);
    *terminal.first_spawn_release.lock().unwrap() = Some(release_receiver);
    let lifecycle = Arc::new(AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        sessions,
        provider_lifecycle,
        ProviderAgentRuntime::new(
            Arc::new(AlwaysProviderAvailable),
            launches,
            terminal.clone(),
        ),
        Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealthRepository::default(),
        ))),
        releashd::test_support::integration::subscriptions::test_subscriptions(),
        Arc::new(RecordingExecutionTrees {
            store: Some(store.clone()),
            ..Default::default()
        }),
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    ));

    // When
    let first = tokio::spawn({
        let lifecycle = lifecycle.clone();
        async move {
            lifecycle
                .ensure_provider_running(
                    "agent-concurrent-resume",
                    "agent-concurrent-resume",
                    24,
                    80,
                    "resume-concurrent-1",
                )
                .await
        }
    });
    entered_receiver
        .recv_timeout(Duration::from_secs(1))
        .expect("端末起動の開始を待機中。開始通知は未受信");
    let second = lifecycle.ensure_provider_running(
        "agent-concurrent-resume",
        "agent-concurrent-resume",
        24,
        80,
        "resume-concurrent-2",
    );
    tokio::pin!(second);
    let pending = futures_util::poll!(&mut second).is_pending();
    release_sender.send(()).unwrap();
    // Then
    assert!(
        pending,
        "second completed before the blocked launch was released"
    );

    let outcomes = [first.await.unwrap(), second.await];
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| { **outcome == Ok(AgentSessionOpenOutcome::Resumed) })
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| { **outcome == Ok(AgentSessionOpenOutcome::Attached) })
            .count(),
        1
    );
    assert_eq!(*terminal.spawn_count.lock().unwrap(), 1);
    assert!(terminal.stops.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_会話操作_open_同一sessionへの並行要求は一度だけ自動resumeする() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let sessions = Arc::new(test_sessions(
        Arc::new(LocalAgentSessionRepository::new(store.clone())),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    sessions
        .create(
            "agent-concurrent-open",
            WorkspaceIdentity::new("/repo"),
            directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-concurrent-open"),
            "create-concurrent-open",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "agent-concurrent-open",
            "provider-concurrent-open",
            None,
            "associate-concurrent-open",
        )
        .await
        .unwrap();

    let terminal = Arc::new(LifecycleTerminal::new(ManagedPtyPresence::ConfirmedAbsent));
    let (entered_sender, entered_receiver) = mpsc::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    *terminal.first_spawn_entered.lock().unwrap() = Some(entered_sender);
    *terminal.first_spawn_release.lock().unwrap() = Some(release_receiver);
    let lifecycle = Arc::new(AgentSessionLifecycleUsecase::new(
        std::sync::Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        sessions,
        Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(NoopLifecycleEvents),
        )),
        ProviderAgentRuntime::new(
            Arc::new(AlwaysProviderAvailable),
            Arc::new(RecordingResumeLaunches::default()),
            terminal.clone(),
        ),
        Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealthRepository::default(),
        ))),
        releashd::test_support::integration::subscriptions::test_subscriptions(),
        Arc::new(RecordingExecutionTrees {
            store: Some(store.clone()),
            ..Default::default()
        }),
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    ));

    // When
    let first = tokio::spawn({
        let lifecycle = lifecycle.clone();
        async move {
            lifecycle
                .open("agent-concurrent-open", "open-concurrent-1")
                .await
        }
    });
    entered_receiver
        .recv_timeout(Duration::from_secs(1))
        .expect("端末起動の開始を待機中。開始通知は未受信");
    let second = lifecycle.open("agent-concurrent-open", "open-concurrent-2");
    tokio::pin!(second);
    let pending = futures_util::poll!(&mut second).is_pending();
    release_sender.send(()).unwrap();
    // Then
    assert!(
        pending,
        "second completed before the blocked launch was released"
    );

    let outcomes = [first.await.unwrap().unwrap(), second.await.unwrap()];
    assert!(outcomes.contains(&AgentSessionOpenOutcome::Resumed));
    assert!(outcomes.contains(&AgentSessionOpenOutcome::Attached));
    assert_eq!(*terminal.spawn_count.lock().unwrap(), 1);
    assert!(terminal.stops.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_会話操作_restoreはprocessを起動せずpausedになり手動resumeできる() {
    // Given
    let context = setup();
    context
        .sessions
        .create(
            "restore-agent",
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("restore-agent"),
            "create",
        )
        .await
        .unwrap();
    context
        .sessions
        .associate_provider_session("restore-agent", "provider", None, "associate")
        .await
        .unwrap();
    archive_session(&context.store, "restore-agent").await;
    for request in ["reselect-tab", "reopen-app"] {
        assert_eq!(
            context.lifecycle.open("restore-agent", request).await,
            Err(AgentSessionOpenFailure::Archived)
        );
        assert_eq!(
            context
                .sessions
                .find("restore-agent")
                .await
                .unwrap()
                .unwrap()
                .session()
                .lifecycle(),
            AgentSessionLifecycle::Archived
        );
        assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
    }
    *context.terminal.fail_spawn.lock().unwrap() = true;
    // When
    let selected = context
        .lifecycle
        .restore_selection("restore-agent", 24, 80, "restore")
        .await
        .unwrap();
    // Then
    assert_eq!(selected.0, "restore-agent");
    assert_eq!(selected.1.id, "restore-agent");
    assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
    assert_eq!(
        context
            .sessions
            .find("restore-agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert!(context
        .lifecycle
        .delete("restore-agent", "delete")
        .await
        .is_err());
    *context.terminal.fail_spawn.lock().unwrap() = false;
    *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    assert_eq!(
        context
            .lifecycle
            .ensure_provider_running("restore-agent", "restore-agent", 24, 80, "resume")
            .await
            .unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_会話操作_exit_open待機中に旧世代になったexitを反映しない() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        terminal,
        ..
    } = setup();
    sessions
        .create(
            "agent-open-stale-exit",
            WorkspaceIdentity::new("/repo"),
            _directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-open-stale-exit"),
            "create-open-stale-exit",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session(
            "agent-open-stale-exit",
            "provider-open-stale-exit",
            None,
            "associate-open-stale-exit",
        )
        .await
        .unwrap();
    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    let (entered_sender, entered_receiver) = mpsc::channel();
    let (release_sender, release_receiver) = mpsc::channel();
    *terminal.first_spawn_entered.lock().unwrap() = Some(entered_sender);
    *terminal.first_spawn_release.lock().unwrap() = Some(release_receiver);
    let lifecycle = Arc::new(lifecycle);

    // When
    let open = tokio::spawn({
        let lifecycle = lifecycle.clone();
        async move {
            lifecycle
                .open("agent-open-stale-exit", "open-before-stale-exit")
                .await
        }
    });
    entered_receiver
        .recv_timeout(Duration::from_secs(1))
        .expect("端末起動の開始を待機中。開始通知は未受信");
    let exit = lifecycle.observe_process_exit(
        "agent-open-stale-exit",
        1,
        Some(0),
        "old-runtime-exit-during-open",
    );
    tokio::pin!(exit);
    let pending = futures_util::poll!(&mut exit).is_pending();
    release_sender.send(()).unwrap();
    // Then
    assert!(
        pending,
        "exit completed before the blocked launch was released"
    );

    assert_eq!(
        open.await.unwrap().unwrap(),
        AgentSessionOpenOutcome::Resumed
    );
    exit.await.unwrap();
    assert_eq!(*terminal.runtime_generation.lock().unwrap(), 2);
    assert_eq!(
        sessions
            .find("agent-open-stale-exit")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Open
    );
}

#[tokio::test]
pub async fn test_会話操作_lifecycle_exit由来のpaused遷移で変更通知を発火する() {
    // Given
    let LifecycleTestContext {
        _directory,
        sessions,
        lifecycle,
        terminal,
        change_notifier,
        ..
    } = setup();
    sessions
        .create(
            "agent-notify",
            WorkspaceIdentity::new("/repo"),
            "/repo-worktrees/.releash-isolated/agent-notify-a1",
            ProviderKind::Claude,
            session_location("agent-notify"),
            "create-notify",
        )
        .await
        .unwrap();
    sessions
        .associate_provider_session("agent-notify", "provider-notify", None, "associate-notify")
        .await
        .unwrap();

    *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    // When
    lifecycle
        .observe_process_exit("agent-notify", 1, Some(137), "exit-notify")
        .await
        .unwrap();

    // Then
    assert_eq!(
        change_notifier.notified.lock().unwrap().as_slice(),
        &["/repo"]
    );

    lifecycle
        .observe_process_exit("agent-notify", 1, Some(137), "exit-notify-again")
        .await
        .unwrap();
    assert_eq!(
        change_notifier.notified.lock().unwrap().len(),
        1,
        "既にpausedの遅延通知では再emitしない"
    );
}

#[tokio::test]
pub async fn test_会話操作_open_未対応の親または自身の定義があってもattachとprovider再開を行える() {
    // Given
    for unavailable in ["main", "session", "unused"] {
        let context = setup();
        releashd::test_support::integration::workflow::seed_unavailable_definition(
            &context.store,
            "tree",
            context._directory.path().to_str().unwrap(),
            unavailable,
        )
        .await;

        // When
        let attached = context
            .lifecycle
            .open("tree-session", "attach")
            .await
            .unwrap();
        assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
        *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
        let resumed = context
            .lifecycle
            .open("tree-session", "resume")
            .await
            .unwrap();

        // Then
        assert_eq!(attached, AgentSessionOpenOutcome::Attached);
        assert_eq!(resumed, AgentSessionOpenOutcome::Resumed);
        assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 1);
        assert_eq!(
            context.launches.launches.lock().unwrap().as_slice(),
            &[
                releashd::test_support::integration::sessions::resume_launch("provider-session")
                    .unwrap()
            ]
        );
        assert_eq!(
            context
                .sessions
                .find("tree-session")
                .await
                .unwrap()
                .unwrap()
                .session()
                .lifecycle(),
            AgentSessionLifecycle::Open
        );
    }
}

#[tokio::test]
pub async fn test_隔離通知_session削除とgcの成功後だけworkspaceを通知する() {
    for action in ["delete", "gc"] {
        // Given
        let LifecycleTestContext {
            _directory,
            store,
            sessions,
            lifecycle,
            terminal,
            change_notifier,
            ..
        } = setup();
        sessions
            .create(
                "isolated-notify",
                WorkspaceIdentity::new("/repo"),
                "/repo-worktrees/.releash-isolated/isolated-notify-a1",
                ProviderKind::Claude,
                session_location("isolated-notify"),
                "create-isolated-notify",
            )
            .await
            .unwrap();
        // When
        match action {
            "delete" => {
                assert!(lifecycle
                    .delete("isolated-notify", "reject-live-delete")
                    .await
                    .is_err());
                assert!(change_notifier.notified.lock().unwrap().is_empty());
                sessions
                    .associate_provider_session("isolated-notify", "provider", None, "associate")
                    .await
                    .unwrap();
                archive_session(&store, "isolated-notify").await;
                change_notifier.notified.lock().unwrap().clear();
                lifecycle.delete("isolated-notify", "delete").await.unwrap();
            }
            "gc" => {
                *terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
                lifecycle
                    .observe_process_exit("isolated-notify", 1, Some(0), "exit")
                    .await
                    .unwrap();
            }
            _ => unreachable!(),
        }
        // Then
        assert!(sessions.find("isolated-notify").await.unwrap().is_none());
        assert_eq!(
            change_notifier.notified.lock().unwrap().as_slice(),
            &["/repo"]
        );
    }
}

#[tokio::test]
pub async fn test_session会話の回復可否_provider識別子がある場合だけ回復できる() {
    // Given
    let context = setup();
    assert_eq!(
        context
            .lifecycle
            .has_recoverable_conversation("missing")
            .await,
        Err(AgentSessionLifecycleUsecaseError::NotFound)
    );
    context
        .sessions
        .create(
            "agent",
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            session_location("agent"),
            "create",
        )
        .await
        .unwrap();
    assert!(!context
        .lifecycle
        .has_recoverable_conversation("agent")
        .await
        .unwrap());
    // When
    context
        .sessions
        .associate_provider_session("agent", "provider-1", None, "associate")
        .await
        .unwrap();
    // Then
    assert!(context
        .lifecycle
        .has_recoverable_conversation("agent")
        .await
        .unwrap());
}

#[tokio::test]
pub async fn test_provider回復_openでも在否不明なら待機し不在なら既存会話を起動する() {
    for (presence, expected) in [
        (
            ManagedPtyPresence::Unknown,
            Err(AgentSessionOpenFailure::Indeterminate),
        ),
        (
            ManagedPtyPresence::ConfirmedAbsent,
            Ok(AgentSessionOpenOutcome::Resumed),
        ),
    ] {
        // Given
        let context = setup();
        context
            .sessions
            .create(
                "agent",
                WorkspaceIdentity::new("/repo"),
                context._directory.path().to_str().unwrap(),
                ProviderKind::Claude,
                session_location("agent"),
                "create",
            )
            .await
            .unwrap();
        context
            .sessions
            .associate_provider_session("agent", "provider-1", None, "associate")
            .await
            .unwrap();
        *context.terminal.presence.lock().unwrap() = presence;
        // When
        let outcome = context.lifecycle.open("agent", "recover").await;
        // Then
        assert_eq!(outcome, expected);
        let launches = context.launches.launches.lock().unwrap();
        if presence == ManagedPtyPresence::ConfirmedAbsent {
            assert_eq!(
                launches.as_slice(),
                &[
                    releashd::test_support::integration::sessions::resume_launch("provider-1")
                        .unwrap()
                ]
            );
        } else {
            assert!(launches.is_empty());
        }
    }
}

#[derive(Default)]
struct RecordingContinuationInput(Mutex<Vec<String>>);

impl releashd::test_support::integration::sessions::ProviderAgentTerminalInputGateway
    for RecordingContinuationInput
{
    fn write_instruction(
        &self,
        _owner: &TerminalSurfaceOwner,
        input: &str,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.0.lock().unwrap().push(input.into());
        Ok(())
    }
}

#[tokio::test]
pub async fn test_workflowのprovider回復_同じnodeを繰り返し再開し永続化と結果配送ができる() {
    use releashd::test_support::integration::workflow::NodeSessionService;
    use releashd::test_support::integration::workflow::WorkflowNodeSessions;
    // Given
    let context = setup();
    seed_workflow_session_facts(
        &context.store,
        WorkflowSessionFactSeed {
            workflow_execution_id: "workflow-tree",
            node_execution_id: "node-1",
            worktree_path: context._directory.path().to_str().unwrap(),
            workflow_name: "workflow",
            request: "test",
            initial_instruction_admitted: true,
            session_id: "workflow-agent",
            provider: ProviderKind::Claude,
        },
    )
    .await
    .unwrap();
    context
        .sessions
        .create(
            "workflow-agent",
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            workflow_location("workflow-tree", "node-1"),
            "create",
        )
        .await
        .unwrap();
    context
        .sessions
        .associate_provider_session("workflow-agent", "provider-1", None, "associate")
        .await
        .unwrap();
    let input = Arc::new(RecordingContinuationInput::default());
    let port = WorkflowNodeSessions::new(
        Arc::new(releashd::test_support::integration::sessions::AgentSessionLaunchUsecase::new(
            std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
            context.sessions.clone(),
            context.provider_lifecycle.clone(),
            ProviderAgentRuntime::new(
                Arc::new(AlwaysProviderAvailable),
                context.launches.clone(),
                context.terminal.clone(),
            ),
            Arc::new(
                releashd::test_support::integration::sessions::LocalAgentSessionHistoryGateway::new(
                    context._directory.path().join("claude"),
                    context._directory.path().join("codex"),
                ),
            ),
            context.hook_health.clone(),
            context.execution_trees.clone(),
            tokio::sync::mpsc::unbounded_channel().0,
            releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        releashd::test_support::integration::workspace::test_session_tabs(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
)),
        Arc::new(releashd::test_support::integration::sessions::AgentSessionInitialInstructionUsecase::new(
            context.sessions.clone(),
            input.clone(),
        )),
        context.lifecycle,
        Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
    );
    assert!(port
        .has_recoverable_conversation("workflow-agent")
        .await
        .unwrap());
    port.resume(
        "workflow-agent",
        &releashd::test_support::integration::workflow::NodeExecutionId::new("node-1".into())
            .unwrap(),
    )
    .await
    .unwrap();
    assert!(context.launches.launches.lock().unwrap().is_empty());
    *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::Unknown;
    assert!(port
        .resume(
            "workflow-agent",
            &releashd::test_support::integration::workflow::NodeExecutionId::new("node-1".into())
                .unwrap()
        )
        .await
        .is_err());
    // When / Then
    for round in 1..=2 {
        context
            .sessions
            .observe_process_exit("workflow-agent", None, Some(1), &format!("exit-{round}"))
            .await
            .unwrap();
        *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
        assert_eq!(
            context
                .sessions
                .find("workflow-agent")
                .await
                .unwrap()
                .unwrap()
                .session()
                .lifecycle(),
            AgentSessionLifecycle::Paused
        );
        port.resume(
            "workflow-agent",
            &releashd::test_support::integration::workflow::NodeExecutionId::new("node-1".into())
                .unwrap(),
        )
        .await
        .unwrap();
        let persisted = context
            .sessions
            .find("workflow-agent")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(persisted.session().lifecycle(), AgentSessionLifecycle::Open);
        assert_eq!(
            persisted.session().provider_session_id(),
            Some("provider-1")
        );
        port.dispatch_continuation(&continuation("workflow-agent", "node-1", "next input"))
            .await
            .unwrap();
    }
    assert_eq!(context.launches.launches.lock().unwrap().len(), 2);
    assert_eq!(input.0.lock().unwrap().len(), 1);
    seed_workflow_session_facts(
        &context.store,
        WorkflowSessionFactSeed {
            workflow_name: "workflow",
            request: "test",
            worktree_path: context._directory.path().to_str().unwrap(),
            provider: ProviderKind::Claude,
            workflow_execution_id: "next-tree",
            node_execution_id: "next-node",
            session_id: "next-agent",
            initial_instruction_admitted: true,
        },
    )
    .await
    .unwrap();
    context
        .sessions
        .create(
            "next-agent",
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Claude,
            workflow_location("next-tree", "next-node"),
            "create-next",
        )
        .await
        .unwrap();
    port.dispatch_continuation(&continuation("next-agent", "next-node", "next input"))
        .await
        .unwrap();
    let launches = context.launches.launches.lock().unwrap().len();
    let inputs = input.0.lock().unwrap().len();
    context
        .sessions
        .observe_process_exit("next-agent", None, Some(0), "exit-next")
        .await
        .unwrap();
    context
        .sessions
        .observe_process_exit("workflow-agent", None, Some(1), "exit-before-failure")
        .await
        .unwrap();
    *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    port.dispatch_continuation(&continuation("next-agent", "next-node", "next input"))
        .await
        .unwrap();
    port.dispatch_continuation(&continuation("workflow-agent", "node-1", "next input"))
        .await
        .unwrap();
    assert_eq!(input.0.lock().unwrap().len(), 2);
    assert_eq!(context.launches.launches.lock().unwrap().len(), launches);
    assert_eq!(input.0.lock().unwrap().len(), inputs);
    assert_eq!(
        *context.terminal.presence.lock().unwrap(),
        ManagedPtyPresence::ConfirmedAbsent
    );
    *context.terminal.fail_spawn.lock().unwrap() = true;
    assert!(port
        .resume(
            "workflow-agent",
            &releashd::test_support::integration::workflow::NodeExecutionId::new("node-1".into())
                .unwrap()
        )
        .await
        .is_err());
    assert_eq!(
        context
            .sessions
            .find("workflow-agent")
            .await
            .unwrap()
            .unwrap()
            .session()
            .lifecycle(),
        AgentSessionLifecycle::Paused
    );
}

#[tokio::test]
pub async fn test_workflow_session準備_入口から期限と取消の分類を保持する() {
    use releashd::test_support::integration::workflow::{node_session_launch, SessionSpec};

    use releashd::test_support::integration::platform::OperationStopped;
    use releashd::test_support::integration::workflow::{WorkflowError, WorkflowTechnicalFailure};
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        // Given
        let context = setup();
        *context.launches.prepare_stopped.lock().unwrap() = Some(stopped);
        let port = WorkflowNodeSessions::new(
            Arc::new(releashd::test_support::integration::sessions::AgentSessionLaunchUsecase::new(
                std::sync::Arc::new(releashd::test_support::integration::telemetry::TelemetryGateway),
                context.sessions.clone(),
                context.provider_lifecycle.clone(),
                ProviderAgentRuntime::new(
                    Arc::new(AlwaysProviderAvailable),
                    context.launches.clone(),
                    context.terminal.clone(),
                ),
                Arc::new(
                    releashd::test_support::integration::sessions::LocalAgentSessionHistoryGateway::new(
                        context._directory.path().join("claude"),
                        context._directory.path().join("codex"),
                    ),
                ),
                context.hook_health.clone(),
                context.execution_trees.clone(),
                tokio::sync::mpsc::unbounded_channel().0,
                releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
            releashd::test_support::integration::workspace::test_session_tabs(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
)),
            Arc::new(releashd::test_support::integration::sessions::AgentSessionInitialInstructionUsecase::new(
                context.sessions.clone(),
                Arc::new(RecordingContinuationInput::default()),
            )),
            context.lifecycle.clone(),
        Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        );
        // When
        let result = port
            .prepare(&node_session_launch(
                &SessionSpec {
                    provider: ProviderKind::Claude,
                    ..Default::default()
                },
                context._directory.path().to_str().unwrap(),
                context._directory.path().to_str().unwrap(),
                "00000000-0000-4000-8000-000000000001",
                "node-1",
                "test",
            ))
            .await;
        // Then
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("prepare must stop"),
        };
        let source = releashd::test_support::integration::platform::TechnicalFailure::from(stopped);
        let WorkflowError::Technical(WorkflowTechnicalFailure::Failure(actual)) = error else {
            panic!("prepare must return a technical failure");
        };
        assert_eq!(
            actual,
            releashd::test_support::integration::platform::TechnicalFailure {
                nature: source.nature,
                message: format!(
                    "launch Workflow AgentSession for NodeExecution 'node-1': {}",
                    source.message,
                ),
            },
        );

        assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
    }
}

#[tokio::test]
pub async fn test_会話操作_resume_実行ファイル未解決はprovider利用不可を返す() {
    struct Unavailable;
    impl ProviderAvailabilityReader for Unavailable {
        fn is_available(&self, _: ProviderKind) -> bool {
            false
        }
        fn resolved_executable(&self, _: ProviderKind) -> Option<ResolvedProviderExecutable> {
            None
        }
    }
    // Given
    let context = setup();
    context
        .sessions
        .create(
            "agent-unavailable",
            WorkspaceIdentity::new("/repo"),
            context._directory.path().to_str().unwrap(),
            ProviderKind::Codex,
            session_location("agent-unavailable"),
            "create",
        )
        .await
        .unwrap();
    context
        .sessions
        .associate_provider_session("agent-unavailable", "provider-1", None, "associate")
        .await
        .unwrap();
    let lifecycle = AgentSessionLifecycleUsecase::new(
        Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
        context.sessions.clone(),
        context.provider_lifecycle.clone(),
        ProviderAgentRuntime::new(
            Arc::new(Unavailable),
            context.launches.clone(),
            context.terminal.clone(),
        ),
        context.hook_health.clone(),
        context.change_notifier.subscriptions.clone(),
        context.execution_trees.clone(),
        releashd::test_support::integration::workspace::TestWorkspaceTreeRepository::new(),
        Arc::new(RepositoryIsolatedWorktreeGateway),
    );
    *context.terminal.presence.lock().unwrap() = ManagedPtyPresence::ConfirmedAbsent;
    lifecycle
        .observe_process_exit("agent-unavailable", 1, Some(0), "exit")
        .await
        .unwrap();
    // When
    let result = lifecycle
        .ensure_provider_running("agent-unavailable", "agent-unavailable", 24, 80, "resume")
        .await;
    // Then
    assert_eq!(
        result,
        Err(AgentSessionLifecycleUsecaseError::ProviderUnavailable)
    );
    assert_eq!(*context.terminal.spawn_count.lock().unwrap(), 0);
}

#[tokio::test]
pub async fn test_session選択_restoreは欠落とrepositoryの失敗の性質を保持する() {
    use releashd::test_support::integration::platform::LocalEventQueryError;
    use releashd::test_support::integration::platform::TechnicalFailure;
    use releashd::test_support::integration::platform::TechnicalFailureNature;
    use releashd::test_support::integration::workflow::WorkflowError;

    use releashd::test_support::integration::workspace::WorkspaceTree;
    use releashd::test_support::integration::workspace::WorkspaceTreeNode;
    use releashd::test_support::integration::workspace::WorkspaceTreeRepository;
    struct Trees(Option<LocalEventQueryError>);
    #[async_trait::async_trait]
    impl WorkspaceTreeRepository for Trees {
        async fn load_all_trees(
            &self,
        ) -> Result<(Vec<WorkspaceTree>, Vec<(String, WorkflowError)>), WorkflowError> {
            panic!("unexpected overview read")
        }

        async fn load_trees(
            &self,
            _: &[WorkspaceIdentity],
        ) -> Vec<Result<WorkspaceTree, WorkflowError>> {
            panic!("unexpected read")
        }
        async fn load_node(
            &self,
            _: &WorkspaceIdentity,
            _: &str,
        ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
            panic!("unexpected read")
        }
        async fn load_execution_tree(
            &self,
            _: &releashd::test_support::integration::workspace::WorkspaceIdentity,
            _: &str,
        ) -> Result<
            Option<releashd::test_support::integration::workspace::WorkspaceTree>,
            releashd::test_support::integration::workflow::WorkflowError,
        > {
            Ok(None)
        }

        async fn load_node_by_session_id(
            &self,
            workspace: &WorkspaceIdentity,
            id: &str,
        ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
            assert_eq!(workspace.as_str(), "/repo");
            assert_eq!(id, "restore-selection");
            match &self.0 {
                Some(error) => Err(error.clone()),
                None => Ok(None),
            }
        }
    }
    let mut cases = vec![
        (None, AgentSessionLifecycleUsecaseError::Corrupt),
        (
            Some(LocalEventQueryError::QueryBusy),
            AgentSessionLifecycleUsecaseError::Store(LocalEventQueryError::QueryBusy.into()),
        ),
    ];
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let failure = TechnicalFailure {
            nature,
            message: "selection failed".into(),
        };
        cases.push((
            Some(LocalEventQueryError::Technical(failure.clone())),
            AgentSessionLifecycleUsecaseError::Workflow(WorkflowError::Technical(failure.into())),
        ));
    }
    for (error, expected) in cases {
        // Given
        let context = setup();
        context
            .sessions
            .create(
                "restore-selection",
                WorkspaceIdentity::new("/repo"),
                context._directory.path().to_str().unwrap(),
                ProviderKind::Claude,
                session_location("restore-selection"),
                "create",
            )
            .await
            .unwrap();
        archive_session(&context.store, "restore-selection").await;
        let lifecycle = AgentSessionLifecycleUsecase::new(
            Arc::new(releashd::test_support::integration::platform::RandomIdentityIssuer),
            context.sessions.clone(),
            context.provider_lifecycle.clone(),
            ProviderAgentRuntime::new(
                Arc::new(AlwaysProviderAvailable),
                context.launches.clone(),
                context.terminal.clone(),
            ),
            context.hook_health.clone(),
            context.change_notifier.subscriptions.clone(),
            context.execution_trees.clone(),
            Arc::new(Trees(error)),
            Arc::new(RepositoryIsolatedWorktreeGateway),
        );
        // When / Then
        assert_eq!(
            lifecycle
                .restore_selection("restore-selection", 24, 80, "restore")
                .await
                .unwrap_err(),
            expected
        );
    }
}

async fn archive_session(store: &Arc<LocalEventStore>, session_id: &str) {
    let records =
        releashd::test_support::integration::workflow::read_tree_records(store, session_id)
            .await
            .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        store,
        &records[0].meta,
        &releashd::test_support::integration::workflow::NodeFact::ArchiveRequested(
            releashd::test_support::integration::workflow::ArchiveRequestedFact {
                archived_at: 1.0,
            },
        ),
        1_000,
    )
    .await
    .unwrap();
}

async fn archive_running_session(
    store: &Arc<LocalEventStore>,
    lifecycle: &AgentSessionLifecycleUsecase,
    session_id: &str,
) {
    use releashd::test_support::integration::workflow::{
        append_single_fact, read_tree_records, ArchiveRequestedFact, NodeFact,
    };
    let records = read_tree_records(store, session_id).await.unwrap();
    let meta = &records[0].meta;

    lifecycle
        .stop_for_terminal_execution_tree_node_preserving_checkpoint(
            session_id,
            meta.node_execution_id.as_str(),
            "archive-stop",
        )
        .await
        .unwrap();
    append_single_fact(
        store,
        meta,
        &NodeFact::ArchiveRequested(ArchiveRequestedFact { archived_at: 0.0 }),
        100,
    )
    .await
    .unwrap();
}
