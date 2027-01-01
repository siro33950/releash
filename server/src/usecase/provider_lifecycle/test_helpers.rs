use std::sync::{Arc, Mutex};

use super::{
    ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
    ProviderSessionStartTransaction,
};
use crate::domain::agent_session::aggregates::AgentSession;
use crate::domain::agent_session::repository::{
    AgentSessionRepository, AgentSessionRepositoryError, VersionedAgentSession,
};
use crate::domain::provider_lifecycle::{
    ProviderHookHealth, ProviderHookHealthRepository, ProviderHookHealthRepositoryError,
    ProviderKind, ProviderLifecycleEventRepository, ProviderLifecycleRepositoryError,
    ProviderLifecycleScope, ScopedProviderLifecycleEvent, VersionedProviderHookHealth,
};
pub(super) struct RecordingChangeNotifier {
    pub(super) subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
    pub(super) worktree_paths: crate::test_support::state_subscription::CapturingNotifier<String>,
}
impl Default for RecordingChangeNotifier {
    fn default() -> Self {
        let subscriptions = crate::test_support::state_subscription::test_subscriptions();
        let worktree_paths =
            crate::test_support::state_subscription::CapturingNotifier::worktrees(&subscriptions);
        Self {
            subscriptions,
            worktree_paths,
        }
    }
}

use crate::domain::agent_session::{
    AcceptedActivityObservation, AgentSessionActivity, SessionActivityRecording,
};
#[derive(Default)]
pub(super) struct SessionReads {
    remaining_save_failures: usize,
    other_session: Option<VersionedAgentSession>,
    pub(super) activity_gate: Option<Arc<tokio::sync::Notify>>,
    pub(super) calls: Vec<(&'static str, String)>,
    pub(super) errors: std::collections::HashMap<String, AgentSessionRepositoryError>,
}

pub(crate) struct MemoryAgentSessions {
    pub(super) reads: Mutex<SessionReads>,
    pub(crate) activity: Mutex<Option<AgentSessionActivity>>,
    pub(super) stored: Mutex<VersionedAgentSession>,
    pub(super) fail_save: bool,
    pub(super) fail_activity_save: bool,
    pub(super) save_observed: Option<Arc<tokio::sync::Notify>>,
}

impl MemoryAgentSessions {
    pub(super) fn attach_workflow_session(&self, node: &str, path: &str) {
        let mut stored = self.stored.lock().unwrap();
        let session = AgentSession::create(
            stored.session().id(),
            stored.session().workspace().clone(),
            path,
            stored.session().provider(),
            Default::default(),
            crate::usecase::agent_session::test_helpers::workflow_location("tree", node),
        )
        .unwrap();
        *stored = VersionedAgentSession::restored(session, stored.revision() + 1);
    }

    pub(crate) fn add_waiting_session(&self, id: &str, fail_first_read: bool) {
        let mut reads = self.reads.lock().unwrap();
        let session = AgentSession::create(
            id,
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            crate::usecase::agent_session::test_helpers::session_location(id),
        )
        .unwrap();
        reads.other_session = Some(VersionedAgentSession::restored(session, 1));
        if fail_first_read {
            reads
                .errors
                .insert(id.to_owned(), AgentSessionRepositoryError::Unavailable);
        }
    }

    pub(crate) fn reads_for(&self, id: &str) -> usize {
        self.reads
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|(_, session)| session == id)
            .count()
    }

    pub(crate) fn fail_next_activity_saves(&self, count: usize) -> Arc<tokio::sync::Notify> {
        self.reads.lock().unwrap().remaining_save_failures = count;
        self.save_observed.clone().unwrap()
    }
}

#[async_trait::async_trait]
impl AgentSessionRepository for MemoryAgentSessions {
    async fn create(
        &self,
        _session: AgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::Conflict)
    }

    async fn create_with_lifecycle_events(
        &self,
        _session: AgentSession,
        _lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::Conflict)
    }

    async fn find(
        &self,
        session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionRepositoryError> {
        let mut reads = self.reads.lock().unwrap();
        reads.calls.push(("find", session_id.to_owned()));
        if let Some(error) = reads.errors.remove(session_id) {
            return Err(error);
        }
        if let Some(other) = reads
            .other_session
            .as_ref()
            .filter(|s| s.session().id() == session_id)
        {
            return Ok(Some(other.clone()));
        }
        let stored = self.stored.lock().unwrap();
        Ok((stored.session().id() == session_id).then(|| stored.clone()))
    }

    async fn save(
        &self,
        session: VersionedAgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        if let Some(save_observed) = &self.save_observed {
            save_observed.notify_one();
        }
        if self.fail_save {
            return Err(AgentSessionRepositoryError::Unavailable);
        }
        let previous_revision = session.revision();
        let mut entity = session.into_session();
        let event_count = entity.take_uncommitted_events().len() as u64;
        let saved = VersionedAgentSession::restored(entity, previous_revision + event_count);
        *self.stored.lock().unwrap() = saved.clone();
        Ok(saved)
    }

    async fn find_for_activity(
        &self,
        id: &str,
    ) -> Result<Option<SessionActivityRecording>, AgentSessionRepositoryError> {
        let gate = {
            let mut reads = self.reads.lock().unwrap();
            reads.calls.push(("find_for_activity", id.to_owned()));
            reads.activity_gate.take()
        };
        if let Some(gate) = gate {
            gate.notified().await;
        }
        let reads = self.reads.lock().unwrap();
        let stored = self.stored.lock().unwrap();
        let Some(session) = std::iter::once(&*stored)
            .chain(reads.other_session.iter())
            .map(|s| s.session())
            .find(|s| s.id() == id)
        else {
            return Ok(None);
        };
        let fact = self.activity.lock().unwrap().map(|activity| {
            crate::domain::workflow::NodeFact::AgentActivityObserved(
                crate::domain::workflow::AgentActivityObservedFact { activity },
            )
        });
        Ok(Some(SessionActivityRecording::restore(
            id.into(),
            session.tree_location().clone(),
            session.workspace().clone(),
            fact.iter(),
        )))
    }

    async fn save_activity(
        &self,
        observation: AcceptedActivityObservation,
        _caller_request_id: &str,
    ) -> Result<crate::domain::agent_session::SessionActivityRecording, AgentSessionRepositoryError>
    {
        let fact = crate::domain::workflow::NodeFact::AgentActivityObserved(
            crate::domain::workflow::AgentActivityObservedFact {
                activity: observation.activity(),
            },
        );
        let recording = crate::domain::agent_session::SessionActivityRecording::restore(
            observation.agent_session_id().to_owned(),
            observation.location().clone(),
            observation.workspace().clone(),
            [&fact],
        );
        let mut reads = self.reads.lock().unwrap();
        if reads.remaining_save_failures > 0 {
            reads.remaining_save_failures -= 1;
            return Err(AgentSessionRepositoryError::Unavailable);
        }
        drop(reads);
        if self.fail_activity_save || self.fail_save {
            return Err(AgentSessionRepositoryError::Unavailable);
        }
        if let Some(notify) = &self.save_observed {
            notify.notify_one();
        }
        let mut stored = self.stored.lock().unwrap();
        *stored = VersionedAgentSession::restored(stored.session().clone(), stored.revision() + 1);
        *self.activity.lock().unwrap() = Some(observation.activity());
        Ok(recording)
    }

    async fn remove(
        &self,
        _session: VersionedAgentSession,
        _authorization: crate::domain::agent_session::aggregates::AgentSessionRemovalAuthorization,
        _caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        unreachable!()
    }
}

#[async_trait::async_trait]
impl ProviderSessionStartTransaction for MemoryAgentSessions {
    async fn commit_session_started(
        &self,
        session: VersionedAgentSession,
        _lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        self.save(session, caller_request_id).await
    }
}

#[derive(Default)]
pub(super) struct MemoryWorkflowStops {
    session: Option<Arc<MemoryAgentSessions>>,
    missing_tree: bool,
    pub(super) after_commit: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub(super) follow_up: Mutex<Option<super::ingress::ProviderStopFollowUp>>,
    pub(super) accepted_paths: Mutex<Vec<String>>,
    pub(super) operations: crate::usecase::worktree_operation::WorktreeOperations,
    pub(super) commits: Mutex<
        Vec<(
            ProviderExecutionTreeStopCommand,
            Vec<ScopedProviderLifecycleEvent>,
        )>,
    >,
}

#[async_trait::async_trait]
impl ProviderExecutionTreeStopTransaction for MemoryWorkflowStops {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        super::ProviderLifecycleIngressUsecaseError,
    > {
        let guard = self
            .operations
            .mutate(path)
            .map_err(|_| super::ProviderLifecycleIngressUsecaseError::Conflict)?;
        self.accepted_paths.lock().unwrap().push(path.to_owned());
        Ok(guard)
    }

    async fn commit_provider_stop(
        &self,
        command: ProviderExecutionTreeStopCommand,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<super::ProviderStopCommit, super::ProviderLifecycleIngressUsecaseError> {
        let received_stop = (!self.missing_tree).then(|| {
            if let Some(session) = &self.session {
                *session.activity.lock().unwrap() =
                    Some(command.conversation_after_stop.activity());
            }
            crate::domain::workflow::ReceivedProviderStop::for_test(
                command.conversation_after_stop.clone(),
            )
        });
        self.commits
            .lock()
            .unwrap()
            .push((command, lifecycle_events));
        if let Some(after_commit) = self.after_commit.lock().unwrap().take() {
            after_commit();
        }
        Ok(super::ProviderStopCommit {
            received_stop,
            follow_up: self
                .follow_up
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Box::pin(async { Ok(()) })),
        })
    }
}

#[derive(Default)]
pub(super) struct MemoryLifecycleEvents;

#[async_trait::async_trait]
impl ProviderLifecycleEventRepository for MemoryLifecycleEvents {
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
pub(super) struct MemoryHookHealth {
    pub(super) fail_saves: std::sync::atomic::AtomicUsize,
    pub(super) stored: Mutex<std::collections::HashMap<ProviderKind, VersionedProviderHookHealth>>,
}

#[async_trait::async_trait]
impl ProviderHookHealthRepository for MemoryHookHealth {
    async fn load(
        &self,
        provider: ProviderKind,
    ) -> Result<VersionedProviderHookHealth, ProviderHookHealthRepositoryError> {
        Ok(self
            .stored
            .lock()
            .unwrap()
            .get(&provider)
            .cloned()
            .unwrap_or_else(|| {
                VersionedProviderHookHealth::restored(ProviderHookHealth::new(provider), 0)
            }))
    }

    async fn save(
        &self,
        mut health: VersionedProviderHookHealth,
        _caller_request_id: &str,
    ) -> Result<VersionedProviderHookHealth, ProviderHookHealthRepositoryError> {
        if self
            .fail_saves
            .try_update(
                std::sync::atomic::Ordering::Relaxed,
                std::sync::atomic::Ordering::Relaxed,
                |remaining| remaining.checked_sub(1),
            )
            .is_ok()
        {
            return Err(ProviderHookHealthRepositoryError::StorageUnavailable);
        }
        let revision =
            health.revision() + health.health_mut().take_uncommitted_events().len() as u64;
        let saved = VersionedProviderHookHealth::restored(health.into_health(), revision);
        self.stored
            .lock()
            .unwrap()
            .insert(saved.health().provider(), saved.clone());
        Ok(saved)
    }
}

pub(super) struct PayloadInterpreter {
    pub(super) calls: Mutex<Vec<(ProviderKind, String, ProviderLifecycleScope, Vec<u8>)>>,
    pub(super) result: Result<
        crate::domain::provider_lifecycle::ProviderPayloadInterpretation,
        crate::domain::provider_lifecycle::ProviderPayloadError,
    >,
}
impl crate::domain::provider_lifecycle::ProviderPayloadInterpreter for PayloadInterpreter {
    fn interpret(
        &self,
        provider: crate::domain::provider_lifecycle::ProviderKind,
        binding_id: &str,
        scope: crate::domain::provider_lifecycle::ProviderLifecycleScope,
        payload: &[u8],
    ) -> Result<
        crate::domain::provider_lifecycle::ProviderPayloadInterpretation,
        crate::domain::provider_lifecycle::ProviderPayloadError,
    > {
        self.calls
            .lock()
            .unwrap()
            .push((provider, binding_id.into(), scope, payload.to_vec()));
        self.result.clone()
    }
}

pub(crate) fn program_status_fixture(
    terminal: Arc<dyn crate::domain::agent_session::ProviderAgentTerminalObservationGateway>,
    fail_activity_save: bool,
) -> (
    Arc<super::ProviderProgramStatusUsecase>,
    Arc<MemoryAgentSessions>,
    Arc<super::ProviderLifecycleIngressUsecase>,
) {
    let (status, repository, ingress, _) =
        program_status_fixture_with_tree(terminal, ProviderKind::Codex, fail_activity_save, false);
    (status, repository, ingress)
}

pub(super) fn program_status_fixture_with_tree(
    terminal: Arc<dyn crate::domain::agent_session::ProviderAgentTerminalObservationGateway>,
    provider: ProviderKind,
    fail_activity_save: bool,
    missing_tree: bool,
) -> (
    Arc<super::ProviderProgramStatusUsecase>,
    Arc<MemoryAgentSessions>,
    Arc<super::ProviderLifecycleIngressUsecase>,
    Arc<MemoryWorkflowStops>,
) {
    use crate::domain::agent_session::services::AgentSessionService;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    use crate::usecase::agent_session::test_helpers::{
        session_location, FakeThreadRepository, RecordingTerminal, RecordingTerminalInput,
    };
    use crate::usecase::agent_session::AgentSessionUsecase;
    use crate::usecase::test_helpers::{TestCredentials, TestIdentity};

    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo/worktree",
        provider,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let repository = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save,
        save_observed: Some(Arc::default()),
    });
    let stops = Arc::new(MemoryWorkflowStops {
        session: Some(repository.clone()),
        missing_tree,
        ..Default::default()
    });
    let ingress = super::ProviderLifecycleIngressUsecase::new(
        Arc::new(PayloadInterpreter {
            calls: Mutex::default(),
            result: Err(crate::domain::provider_lifecycle::ProviderPayloadError::InvalidPayload),
        }),
        Arc::new(TestIdentity),
        Arc::new(super::ProviderLifecycleUsecase::new(
            Arc::new(TestCredentials),
            Arc::new(MemoryLifecycleEvents),
        )),
        Arc::new(AgentSessionUsecase::new(
            repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        )),
        Arc::new(super::ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        ))),
        (repository.clone(), stops.clone()),
        crate::test_support::state_subscription::test_subscriptions(),
    )
    .with_program_statuses(terminal.clone());
    let ingress = Arc::new(ingress);
    (
        Arc::new(super::ProviderProgramStatusUsecase::new(
            terminal,
            ingress.clone(),
            Arc::new(crate::common::retry::RetryLimiter::deterministic()),
        )),
        repository,
        ingress,
        stops,
    )
}

use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::terminal_surface::{ProgramStatus, ProgramStatusRecordId, ProgramStatusReport};
use crate::domain::workspace_tree::WorkspaceIdentity;

use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
use crate::domain::terminal_surface::TerminalSurfaceOwner;

#[derive(Default)]
pub(crate) struct Terminal {
    pub(super) records: std::collections::HashMap<TerminalSurfaceOwner, TerminalProgramStatuses>,
    pub(super) version_reads: std::sync::atomic::AtomicUsize,
    pub(super) status_reads: std::sync::atomic::AtomicUsize,
    pub(super) owners: Vec<TerminalSurfaceOwner>,
    pub(super) blocked: std::sync::atomic::AtomicBool,
    pub(super) changed: std::sync::atomic::AtomicBool,
}

impl ProviderAgentTerminalObservationGateway for Terminal {
    fn owner_for_runtime_generation(
        &self,
        _: &str,
        generation: u64,
    ) -> Option<TerminalSurfaceOwner> {
        (generation == 2 && !self.changed.load(std::sync::atomic::Ordering::SeqCst))
            .then(|| self.terminal_owners().remove(0))
    }
    fn exited_session_owners(&self) -> Vec<(u64, TerminalSurfaceOwner, Option<i32>)> {
        vec![]
    }
    fn session_exit_code(&self, _: &TerminalSurfaceOwner) -> Option<i32> {
        None
    }
    fn terminal_owners(&self) -> Vec<TerminalSurfaceOwner> {
        if !self.owners.is_empty() {
            return self.owners.clone();
        }
        vec![TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session").unwrap()]
    }
    fn current_program_statuses(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<TerminalProgramStatuses> {
        self.status_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(self.read_statuses(owner, TerminalProgramStatuses::clone))
    }
    fn current_program_statuses_version(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        self.version_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(self.read_statuses(owner, TerminalProgramStatuses::version))
    }
}

impl Terminal {
    pub(crate) fn with_sessions(ids: &[&str]) -> Self {
        Self {
            owners: ids
                .iter()
                .map(|id| {
                    TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), *id).unwrap()
                })
                .collect(),
            ..Self::default()
        }
    }

    pub(crate) fn report_blocked(&self) {
        self.blocked
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn version_read_count(&self) -> usize {
        self.version_reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn read_statuses<T>(
        &self,
        owner: &TerminalSurfaceOwner,
        read: impl FnOnce(&TerminalProgramStatuses) -> T,
    ) -> T {
        if let Some(statuses) = self.records.get(owner) {
            return read(statuses);
        }
        let changed = self.changed.load(std::sync::atomic::Ordering::SeqCst);
        let mut statuses = TerminalProgramStatuses::new(if changed { 3 } else { 2 }.into());
        statuses.apply(ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status: if changed {
                ProgramStatus::Blocked
            } else {
                ProgramStatus::Working
            },
        });
        if self.blocked.load(std::sync::atomic::Ordering::SeqCst) {
            statuses.apply(ProgramStatusReport::Set {
                record: ProgramStatusRecordId::root(),
                status: ProgramStatus::Blocked,
            });
        }
        read(&statuses)
    }
}
