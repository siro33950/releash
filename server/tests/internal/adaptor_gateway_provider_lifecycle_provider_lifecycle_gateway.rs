use releashd::test_support::integration::fixtures::fixtures_adaptor_gateway_provider_lifecycle_mod_slot_id as slot_id;
use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tempfile::tempdir;
use tempfile::TempDir;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::platform::CommitBatchError;
use releashd::test_support::integration::platform::CommitBatchResult;
use releashd::test_support::integration::platform::CommitIdentity;
use releashd::test_support::integration::platform::CommitResolution;
use releashd::test_support::integration::platform::DomainEventPage;
use releashd::test_support::integration::platform::LoadStreamRequest;
use releashd::test_support::integration::platform::LocalAtomicBatch;
use releashd::test_support::integration::platform::LocalDomainEvent;
use releashd::test_support::integration::platform::LocalEventQuery;
use releashd::test_support::integration::platform::LocalEventQueryError;
use releashd::test_support::integration::platform::LocalEventQueryResult;
use releashd::test_support::integration::platform::LocalStateMutation;
use releashd::test_support::integration::platform::StreamId;
use releashd::test_support::integration::platform::UncommittedDomainEvent;
use releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway;
use releashd::test_support::integration::providers::LocalProviderLifecycleEventRepository;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleIngressResult;
use releashd::test_support::integration::providers::ProviderLifecycleRejection;
use releashd::test_support::integration::providers::ProviderLifecycleScope;
use releashd::test_support::integration::providers::ProviderLifecycleSignal;
use releashd::test_support::integration::providers::ProviderLifecycleUsecase;
use releashd::test_support::integration::repository::LocalEventTransactionRepository;

fn persistence_scope() -> ProviderLifecycleScope {
    ProviderLifecycleScope::new("agent-1").unwrap()
}

fn setup_persistence_usecase() -> (TempDir, Arc<LocalEventStore>, ProviderLifecycleUsecase) {
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        store.clone() as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    (directory, store, usecase)
}

async fn provider_event_count(store: &LocalEventStore, agent_session_id: &str) -> usize {
    store
        .load_stream(LoadStreamRequest {
            stream_id: StreamId::provider_lifecycle(agent_session_id).unwrap(),
            after: None,
            limit: 64,
        })
        .await
        .unwrap()
        .events
        .into_iter()
        .filter(|event| {
            matches!(
                &event.event,
                releashd::test_support::integration::platform::LoadedDomainEvent::Known(inner)
                    if matches!(inner.as_ref(), LocalDomainEvent::ProviderLifecycle(_))
            )
        })
        .count()
}

struct ResolveFailureRepository {
    inner: Arc<LocalEventStore>,
    failures_remaining: AtomicUsize,
    failed: tokio::sync::Notify,
}

impl ResolveFailureRepository {
    fn new(inner: Arc<LocalEventStore>, failures: usize) -> Self {
        Self {
            inner,
            failures_remaining: AtomicUsize::new(failures),
            failed: tokio::sync::Notify::new(),
        }
    }
}

#[async_trait::async_trait]
impl LocalEventTransactionRepository for ResolveFailureRepository {
    fn canonical_mutation_identity_v1(
        &self,
        mutation: &LocalStateMutation,
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_mutation_identity_v1(mutation)
    }

    fn canonical_event_batch_identity_v1(
        &self,
        events: &[UncommittedDomainEvent],
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_event_batch_identity_v1(events)
    }

    async fn commit_batch(
        &self,
        batch: LocalAtomicBatch,
    ) -> Result<CommitBatchResult, CommitBatchError> {
        self.inner.commit_batch(batch).await
    }

    async fn resolve_commit(
        &self,
        identity: CommitIdentity,
    ) -> Result<CommitResolution, LocalEventQueryError> {
        if self
            .failures_remaining
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            self.failed.notify_one();
            return Err(LocalEventQueryError::QueryBusy);
        }
        self.inner.resolve_commit(identity).await
    }

    async fn load_stream(
        &self,
        request: LoadStreamRequest,
    ) -> Result<DomainEventPage, LocalEventQueryError> {
        self.inner.load_stream(request).await
    }

    async fn query(
        &self,
        request: LocalEventQuery,
    ) -> Result<LocalEventQueryResult, LocalEventQueryError> {
        self.inner.query(request).await
    }
}

#[tokio::test]
pub async fn test_providerライフサイクル永続化_session_start再送とstopをdurableに保存する() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    assert_eq!(armed.provider(), ProviderKind::Claude);
    assert_eq!(armed.scope(), &persistence_scope());
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let started = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), started)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    let duplicate = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), duplicate)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Duplicate
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    let stopped = ProviderLifecycleSignal::stop_observed(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stopped)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 3);
}

#[tokio::test]
pub async fn test_providerライフサイクル永続化_invalid_capabilityとdomain拒否ではledgerを変更しない(
) {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Codex, persistence_scope())
        .await
        .unwrap();

    let started = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), "wrong-capability", started)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::InvalidCapability)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let stale = ProviderLifecycleSignal::session_started(
        "other-binding",
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stale)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingExpired)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let stop_before_start = ProviderLifecycleSignal::stop_observed(
        armed.binding_id(),
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        None,
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stop_before_start)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::SessionNotAssociated)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);
}

#[tokio::test]
pub async fn test_providerライフサイクル再設定_同一slotの旧bindingをdurableに失効させる() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let previous_scope = ProviderLifecycleScope::new("agent-previous").unwrap();
    let current_scope = ProviderLifecycleScope::new("agent-current").unwrap();
    let previous = usecase
        .arm(slot_id(), ProviderKind::Codex, previous_scope.clone())
        .await
        .unwrap();

    let current = usecase
        .arm(slot_id(), ProviderKind::Codex, current_scope)
        .await
        .unwrap();

    assert_ne!(previous.binding_id(), current.binding_id());
    assert_eq!(provider_event_count(&store, "agent-previous").await, 2);
    assert_eq!(provider_event_count(&store, "agent-current").await, 1);
    let stale_signal = ProviderLifecycleSignal::session_started(
        previous.binding_id(),
        ProviderKind::Codex,
        previous_scope,
        "codex-session-stale",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(previous.slot_id(), previous.capability(), stale_signal)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingExpired)
    );
    assert_eq!(provider_event_count(&store, "agent-previous").await, 2);
    assert_eq!(provider_event_count(&store, "agent-current").await, 1);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_outcome_unknown後もdurable_factを重複させない() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = || {
        ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Claude,
            persistence_scope(),
            "claude-session-unknown",
            Some("provider://claude/unknown"),
        )
        .unwrap()
    };
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Duplicate
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_outcome_unknownの照会失敗後も同一commitを確定する() {
    // Given
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(ResolveFailureRepository::new(store.clone(), 1));
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        repository as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-resolve-retry",
        Some("provider://claude/resolve-retry"),
    )
    .unwrap();
    // When
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    // Then
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_中断後も同一commitを確定して重複を防ぐ() {
    // Given
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(ResolveFailureRepository::new(store.clone(), 0));
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        repository.clone() as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = || {
        ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Claude,
            persistence_scope(),
            "claude-session-persistent-resolve-failure",
            Some("provider://claude/persistent-resolve-failure"),
        )
        .unwrap()
    };
    repository
        .failures_remaining
        .store(usize::MAX, Ordering::SeqCst);
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    // When
    {
        let first = usecase.receive(armed.slot_id(), armed.capability(), session_start());
        tokio::pin!(first);
        for observed in 0..2 {
            tokio::select! {
                result = &mut first => panic!("temporary resolution failures must remain retryable: {result:?}"),
                _ = repository.failed.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_secs(2)) =>
                    panic!("waiting for two failed commit resolutions, observed {observed}"),
            }
        }
        assert!(futures_util::poll!(&mut first).is_pending());
    }

    // Then
    repository.failures_remaining.store(0, Ordering::SeqCst);
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
async fn test_provider停止_永続化後の処理が同じsessionの操作lockを取得できる() {
    use providers::ProviderLifecycleEventRepository;
    use releashd::test_support::integration::{
        platform, providers, sessions, subscriptions, workspace,
    };

    struct StopTransaction {
        sessions: Arc<sessions::AgentSessionUsecase>,
        events: Arc<LocalProviderLifecycleEventRepository>,
        operations: platform::WorktreeOperations,
    }
    #[async_trait::async_trait]
    impl providers::ProviderExecutionTreeStopTransaction for StopTransaction {
        fn begin_worktree_mutation(
            &self,
            path: &str,
        ) -> Result<platform::WorktreeMutationGuard, providers::ProviderLifecycleIngressUsecaseError>
        {
            self.operations
                .mutate(path)
                .map_err(|_| providers::ProviderLifecycleIngressUsecaseError::Conflict)
        }
        async fn commit_provider_stop(
            &self,
            command: providers::ProviderExecutionTreeStopCommand,
            events: Vec<providers::ScopedProviderLifecycleEvent>,
        ) -> Result<providers::ProviderStopCommit, providers::ProviderLifecycleIngressUsecaseError>
        {
            self.events.append(events).await.unwrap();
            let sessions = self.sessions.clone();
            let events = self.events.clone();
            Ok(providers::ProviderStopCommit {
                received_stop: None,
                follow_up: Box::pin(async move {
                    let _operation = sessions
                        .lock_operation(command.conversation_after_stop.agent_session_id())
                        .await
                        .unwrap();
                    let session = sessions
                        .find(command.conversation_after_stop.agent_session_id())
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        session.session().provider_session_id(),
                        Some("provider-session")
                    );
                    let saved = events
                        .load_scope(
                            &ProviderLifecycleScope::new(
                                command.conversation_after_stop.agent_session_id(),
                            )
                            .unwrap(),
                        )
                        .await
                        .unwrap();
                    assert!(saved.into_iter().any(|event| matches!(
                        event.into_parts().1,
                        providers::ProviderLifecycleEvent::StopObserved { .. }
                    )));
                    Ok(())
                }),
            })
        }
    }

    // Given
    let (_directory, store, lifecycle) = setup_persistence_usecase();
    let lifecycle = Arc::new(lifecycle);
    let repository = Arc::new(sessions::LocalAgentSessionRepository::new(store.clone()));
    let sessions = Arc::new(sessions::test_sessions(
        repository.clone(),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    sessions
        .create(
            "parent",
            workspace::WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            sessions::session_location("parent"),
            "create",
        )
        .await
        .unwrap();
    let transaction = Arc::new(StopTransaction {
        sessions: sessions.clone(),
        events: Arc::new(LocalProviderLifecycleEventRepository::new(
            platform::shared().clone(),
            store.clone(),
            store.installation_id().to_string(),
        )),
        operations: platform::WorktreeOperations::default(),
    });
    let ingress = providers::ProviderLifecycleIngressUsecase::new(
        Arc::new(providers::LocalProviderPayloadInterpreter),
        Arc::new(platform::RandomIdentityIssuer),
        lifecycle.clone(),
        sessions,
        Arc::new(providers::ProviderHookHealthUsecase::new(Arc::new(
            sessions::MemoryHookHealthRepository::default(),
        ))),
        (repository, transaction),
        subscriptions::test_subscriptions(),
    );
    let slot = providers::ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new("parent").unwrap();
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    ingress
        .receive(
            &slot,
            armed.capability(),
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider-session",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )
        .await
        .unwrap();

    // When
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        ingress.receive(
            &slot,
            armed.capability(),
            ProviderLifecycleSignal::stop_observed(
                armed.binding_id(),
                ProviderKind::Codex,
                scope,
                "provider-session",
                None,
            )
            .unwrap(),
        ),
    )
    .await;

    // Then
    assert_eq!(
        result
            .expect("Session操作lockの再取得と永続化結果の確認を待ったが、停止通知の処理が未完了"),
        Ok(ProviderLifecycleIngressResult::Applied)
    );
}

#[tokio::test]
async fn test_codex開始通知_会話ファイルのパスなしの通知が先に届いても本来の会話が紐付きstopを受け入れる(
) {
    use releashd::test_support::{
        agent_session_tui_acceptance::AcceptanceProvider,
        integration::providers::{self, ProviderPayloadReceiver},
        workflow_control_plane_acceptance::WorkflowControlPlaneAcceptanceHost,
    };
    use std::os::unix::fs::PermissionsExt;

    // Given
    let root = tempdir().unwrap();
    git2::Repository::init(root.path()).unwrap();
    let executable = root.path().join("codex");
    fs::write(&executable, "#!/bin/sh\nexec cat\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
    let host = WorkflowControlPlaneAcceptanceHost::start_codex(root.path(), executable).unwrap();
    let tree = host
        .start_auto_workflow(root.path().to_str().unwrap(), AcceptanceProvider::Codex)
        .await
        .unwrap();
    let execution = host.execution_direct(&tree).await.unwrap().unwrap();
    let session = execution.node_executions[0]
        .agent_session_id
        .as_deref()
        .unwrap();
    let ingress = &host.provider_ingress;
    let lifecycle = &host.provider_launch_bindings;
    let slot = providers::ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new(session).unwrap();
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let input = |payload: &'static [u8]| providers::ProviderPayloadInput {
        provider: ProviderKind::Codex,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload,
    };
    let bound = || host.provider_session_id(session);

    // When
    let pathless_start = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"other-thread",
                    "transcript_path":null,
                    "cwd":"/codex/memories",
                    "hook_event_name":"SessionStart",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "source":"startup"
                }"#,
            ),
        )
        .await;
    let bound_after_pathless_start = bound().await;
    let conversation_start = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"conversation",
                    "transcript_path":"/codex/sessions/rollout-conversation.jsonl",
                    "cwd":"/repo/worktree",
                    "hook_event_name":"SessionStart",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "source":"startup"
                }"#,
            ),
        )
        .await
        .map(|(result, _)| result);
    let bound_after_conversation_start = bound().await;
    let stop = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"conversation",
                    "turn_id":"turn-1",
                    "transcript_path":"/codex/sessions/rollout-conversation.jsonl",
                    "cwd":"/repo/worktree",
                    "hook_event_name":"Stop",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "stop_hook_active":false,
                    "last_assistant_message":null
                }"#,
            ),
        )
        .await
        .map(|(result, _)| result);

    // Then
    assert_eq!(
        (
            pathless_start,
            bound_after_pathless_start,
            conversation_start,
            bound_after_conversation_start,
            stop,
        ),
        (
            Ok((ProviderLifecycleIngressResult::Ignored, false)),
            None,
            Ok(ProviderLifecycleIngressResult::Applied),
            Some("conversation".to_string()),
            Ok(ProviderLifecycleIngressResult::Applied),
        )
    );
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_子の会話記録_作成前と追記中は確定行だけを読み最後の応答を返す() {
    use releashd::test_support::integration::providers::{subagent_turn, SubagentTurn};
    // Given
    let home = tempdir().unwrap();
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("child.jsonl");
    let read = || subagent_turn(home.path(), &path);
    assert_eq!(read().await.unwrap(), None);
    let start = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
    let end = r#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#;
    let other = r#"{"type":"response_item","payload":{"type":"message","content":"private"}}"#;
    // When
    fs::write(&path, format!("{other}\n")).unwrap();
    let unknown = read().await;
    fs::write(&path, format!("{start}\nbroken\n{end}\n{other}\n")).unwrap();
    let ended = read().await;
    fs::write(&path, format!("{end}\n{start}\n{other}\npartial")).unwrap();
    let running = read().await;
    // Then
    assert_eq!(unknown, Ok(None));
    assert_eq!(ended, Ok(Some(SubagentTurn::Ended)));
    assert_eq!(running, Ok(Some(SubagentTurn::Running)));
    let outside = home.path().join("other.jsonl");
    fs::write(&outside, format!("{start}\n")).unwrap();
    assert!(subagent_turn(home.path(), &outside).await.is_err());
}

#[tokio::test]
async fn test_子の会話記録_リンクをたどらず未完の巨大な行を無視する() {
    use releashd::test_support::integration::providers::subagent_turn;
    // Given
    let home = tempdir().unwrap();
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let outside = home.path().join("outside");
    fs::write(&outside, b"").unwrap();
    let link = sessions.join("link");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let large = sessions.join("large");
    fs::write(&large, vec![b'a'; 4 * 1024 * 1024 + 1]).unwrap();
    // When
    let linked = subagent_turn(home.path(), &link).await;
    let oversized = subagent_turn(home.path(), &large).await;
    // Then
    assert!(linked.is_err());
    assert_eq!(oversized, Ok(None));
}

#[tokio::test]
async fn test_子の会話記録_大きな追記でも一度で再開と長い行の後の終了を読む() {
    use releashd::test_support::integration::providers::{SubagentReader, SubagentTurn};
    use std::io::Write;
    // Given
    let home = tempdir().unwrap();
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("child");
    let reader = SubagentReader::new(home.path());
    let mut file = fs::File::create(&path).unwrap();
    let end = r#"{"type":"event_msg","payload":{"type":"turn_complete"}}"#;
    let start = r#"{"type":"event_msg","payload":{"type":"turn_started"}}"#;
    let record = format!(
        r#"{{"type":"response_item","payload":"{}"}}"#,
        "x".repeat(1024)
    );
    let batch = format!("{record}\n").repeat(4096);
    writeln!(file, "{end}").unwrap();
    assert_eq!(reader.read(&path).await, Ok(Some(SubagentTurn::Ended)));
    // When
    writeln!(file, "{end}\n{batch}{start}").unwrap();
    let running = reader.read(&path).await;
    writeln!(file, "{}\n{end}", "x".repeat(4 * 1024 * 1024 + 1)).unwrap();
    let ended = reader.read(&path).await;
    writeln!(file, "{start}\n{batch}{end}").unwrap();
    let completed = reader.read(&path).await;
    writeln!(file, "{start}").unwrap();
    file.write_all(batch.as_bytes()).unwrap();
    let resumed = reader.read(&path).await;
    let unchanged = reader.read(&path).await;
    // Then
    assert_eq!(running, Ok(Some(SubagentTurn::Running)));
    assert_eq!(ended, Ok(Some(SubagentTurn::Ended)));
    assert_eq!(completed, Ok(Some(SubagentTurn::Ended)));
    assert_eq!(resumed, Ok(Some(SubagentTurn::Running)));
    assert_eq!(unchanged, resumed);
}

#[tokio::test]
async fn test_子の会話記録_置換と切り詰めと同じ長さでの更新で前の位置を捨てる() {
    use releashd::test_support::integration::providers::{SubagentReader, SubagentTurn};
    // Given
    let home = tempdir().unwrap();
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("child");
    let reader = SubagentReader::new(home.path());
    let start = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_started\"}}\n";
    let end = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"turn_aborted\"}}\n";
    fs::write(&path, start).unwrap();
    assert_eq!(reader.read(&path).await, Ok(Some(SubagentTurn::Running)));
    // When
    let other = sessions.join("replacement");
    fs::write(&other, format!("{end}\n")).unwrap();
    fs::rename(other, &path).unwrap();
    let replaced = reader.read(&path).await;
    fs::write(&path, start).unwrap();
    let truncated = reader.read(&path).await;
    fs::write(&path, end).unwrap();
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    let rewritten = reader.read(&path).await;
    // Then
    assert_eq!(replaced, Ok(Some(SubagentTurn::Ended)));
    assert_eq!(truncated, Ok(Some(SubagentTurn::Running)));
    assert_eq!(rewritten, Ok(Some(SubagentTurn::Ended)));
}

#[tokio::test]
async fn test_子の会話記録_未完の終了行が追記で完成すると同じ読み手が終了を返す() {
    use releashd::test_support::integration::providers::{SubagentReader, SubagentTurn};
    use std::io::Write;
    // Given
    let home = tempdir().unwrap();
    let sessions = home.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let path = sessions.join("child");
    let reader = SubagentReader::new(home.path());
    let mut file = fs::File::create(&path).unwrap();
    writeln!(
        file,
        r#"{{"type":"event_msg","payload":{{"type":"turn_started"}}}}"#
    )
    .unwrap();
    file.write_all(br#"{"type":"event_msg","payload":{"type":"turn_com"#)
        .unwrap();
    // When
    let partial = reader.read(&path).await;
    let unchanged = reader.read(&path).await;
    file.write_all(b"plete\"}}\n").unwrap();
    let completed = reader.read(&path).await;
    // Then
    assert_eq!(partial, Ok(Some(SubagentTurn::Running)));
    assert_eq!(unchanged, partial);
    assert_eq!(completed, Ok(Some(SubagentTurn::Ended)));
}
