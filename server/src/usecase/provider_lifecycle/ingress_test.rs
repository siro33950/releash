use super::*;
use crate::domain::agent_session::services::AgentSessionService;
use crate::domain::failure::{StorageFailure, StorageFailureSource, TechnicalFailureNature};
use crate::usecase::agent_session::test_helpers::{
    FakeThreadRepository, RecordingTerminal, RecordingTerminalInput,
};

#[test]
fn test_所有済みセッション_ingressの両経路で分類を保持する() {
    // Given
    for (repository, usecase, expected) in [
        (
            AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                agent_session_id: "owner".into(),
            },
            AgentSessionUsecaseError::ProviderSessionAlreadyOwned {
                agent_session_id: "owner".into(),
            },
            ProviderLifecycleIngressUsecaseError::Store(StorageFailure {
                nature: TechnicalFailureNature::Other,
                source: StorageFailureSource::AgentSession(Box::new(
                    AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                        agent_session_id: "owner".into(),
                    },
                )),
                context: None,
            }),
        ),
        (
            AgentSessionRepositoryError::Conflict,
            AgentSessionUsecaseError::Conflict,
            ProviderLifecycleIngressUsecaseError::Conflict,
        ),
        (
            AgentSessionRepositoryError::Unavailable,
            AgentSessionUsecaseError::Unavailable,
            ProviderLifecycleIngressUsecaseError::StorageUnavailable,
        ),
    ] {
        // When / Then
        assert_eq!(map_session_repository_error(repository), expected);
        assert_eq!(map_session_error(usecase), expected);
    }
}

use super::super::test_helpers::*;
use crate::domain::agent_session::aggregates::AgentSession;
use crate::domain::provider_lifecycle::{ProviderKind, ProviderLifecycleScope};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::agent_session::test_helpers::session_location;
use crate::usecase::provider_lifecycle::ingress::{ProviderPayloadInput, ProviderPayloadReceiver};
use crate::usecase::test_helpers::TestCredentials as LocalProviderLifecycleCredentialGateway;
use std::sync::{Arc, Mutex};
#[tokio::test]
async fn test_生payload受付_信号を既存入口へ渡しsubagentと解釈失敗は記録しない() {
    use crate::domain::provider_lifecycle::{
        ProviderKind, ProviderLifecycleScope, ProviderPayloadError,
        ProviderPayloadInterpretation as Parsed,
    };
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let sessions = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save: false,
        save_observed: None,
    });
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(MemoryLifecycleEvents),
    ));
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Claude, scope.clone())
        .await
        .unwrap();
    let signal = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        scope.clone(),
        "provider-session",
        None,
    )
    .unwrap();
    let make_ingress = |interpreter: Arc<PayloadInterpreter>| {
        ProviderLifecycleIngressUsecase::new(
            interpreter,
            Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                sessions.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (sessions.clone(), Arc::new(MemoryWorkflowStops::default())),
            crate::test_support::state_subscription::test_subscriptions(),
        )
    };
    let interpreter = Arc::new(PayloadInterpreter {
        calls: Mutex::new(Vec::new()),
        result: Ok(Parsed::Signal(signal)),
    });
    let ingress = make_ingress(interpreter.clone());
    let input = || ProviderPayloadInput {
        provider: ProviderKind::Claude,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload: b"payload",
    };
    // When / Then
    for expected in [
        ProviderLifecycleIngressResult::Applied,
        ProviderLifecycleIngressResult::Duplicate,
    ] {
        let (result, started) = ingress
            .receive_payload(&slot, armed.capability(), input())
            .await
            .unwrap();
        assert_eq!((result, started), (expected, true));
    }
    assert_eq!(
        *interpreter.calls.lock().unwrap(),
        vec![
            (
                ProviderKind::Claude,
                armed.binding_id().into(),
                scope.clone(),
                b"payload".to_vec()
            );
            2
        ]
    );
    assert_eq!(
        sessions
            .stored
            .lock()
            .unwrap()
            .session()
            .provider_session_id(),
        Some("provider-session")
    );
    let revision = sessions.stored.lock().unwrap().revision();
    for ignored in [
        Parsed::Subagent,
        Parsed::SessionStartWithoutTranscript,
        Parsed::HookActivityNotUsed,
    ] {
        // Given
        let ingress = make_ingress(Arc::new(PayloadInterpreter {
            calls: Mutex::new(Vec::new()),
            result: Ok(ignored),
        }));
        // When
        let (result, started) = ingress
            .receive_payload(&slot, armed.capability(), input())
            .await
            .unwrap();
        // Then
        assert_eq!(
            (result, started),
            (ProviderLifecycleIngressResult::Ignored, false)
        );
    }
    for failure in [
        ProviderPayloadError::InvalidPayload,
        ProviderPayloadError::UnsupportedEvent("unknown".into()),
        ProviderPayloadError::InvalidSignal(
            crate::domain::provider_lifecycle::ProviderLifecycleInputError::Empty("binding_id"),
        ),
    ] {
        // When
        let ingress = make_ingress(Arc::new(PayloadInterpreter {
            calls: Mutex::new(Vec::new()),
            result: Err(failure.clone()),
        }));
        let error = ingress
            .receive_payload(&slot, armed.capability(), input())
            .await
            .err()
            .unwrap();
        // Then
        assert_eq!(
            error,
            ProviderLifecycleIngressUsecaseError::Payload(failure.clone())
        );
        assert_eq!(error.to_string(), failure.to_string());
    }
    assert_eq!(sessions.stored.lock().unwrap().revision(), revision);
}

#[derive(Default)]
struct UsageSource {
    record: Mutex<String>,
    fail: bool,
    reads: std::sync::atomic::AtomicUsize,
}
#[async_trait::async_trait]
impl crate::domain::provider_usage::ProviderUsageSource for UsageSource {
    fn claude(
        &self,
        payload: &[u8],
    ) -> Result<
        Option<crate::domain::provider_usage::ProviderUsage>,
        crate::domain::provider_usage::UsageError,
    > {
        Ok(Some(crate::domain::provider_usage::ProviderUsage {
            provider: ProviderKind::Claude,
            windows: vec![crate::domain::provider_usage::UsageWindow::new(
                if payload == b"updated" { 90.0 } else { 70.0 },
                300,
                123,
            )
            .unwrap()],
            plan: None,
        }))
    }
    async fn codex(
        &self,
        _: &str,
    ) -> Result<
        Option<crate::domain::provider_usage::CodexUsageRecord>,
        crate::domain::provider_usage::UsageError,
    > {
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.fail {
            return Err(crate::domain::provider_usage::UsageError::from(
                crate::domain::failure::TechnicalFailure {
                    nature: TechnicalFailureNature::TimedOut,
                    message: "usage unavailable".into(),
                },
            ));
        }
        let record = self.record.lock().unwrap().clone();
        Ok(Some(crate::domain::provider_usage::CodexUsageRecord {
            id: record.clone(),
            timestamp: std::time::UNIX_EPOCH
                + std::time::Duration::from_secs(if record == "old" { 99 } else { 101 }),
            usage: crate::domain::provider_usage::ProviderUsage {
                provider: ProviderKind::Codex,
                windows: vec![
                    crate::domain::provider_usage::UsageWindow::new(70.0, 300, 123).unwrap(),
                ],
                plan: Some("pro".into()),
            },
        }))
    }
}
use crate::domain::provider_usage::{
    CodexUsageObservation, ProviderUsage, ProviderUsageClock, ProviderUsageRepository,
};
use crate::usecase::provider_usage::{ProviderUsageDto, ProviderUsageQueryService, UsageWindowDto};
#[derive(Default)]
struct UsageProjection(
    Mutex<Vec<ProviderUsage>>,
    Mutex<std::collections::HashMap<String, CodexUsageObservation>>,
);
struct Clock;
impl ProviderUsageClock for Clock {
    fn now(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(100)
    }
}
impl ProviderUsageQueryService for UsageProjection {
    fn snapshot(&self) -> Vec<ProviderUsageDto> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|v| ProviderUsageDto {
                provider: v.provider,
                plan: v.plan.clone(),
                windows: v
                    .windows
                    .iter()
                    .map(|w| UsageWindowDto {
                        used_percent: w.used_percent(),
                        window_minutes: w.window_minutes(),
                        resets_at: w.resets_at(),
                        warning: w.warning(),
                    })
                    .collect(),
            })
            .collect()
    }
}
impl ProviderUsageRepository for UsageProjection {
    fn replace(&self, usage: ProviderUsage) {
        *self.0.lock().unwrap() = vec![usage];
    }
}
impl crate::domain::provider_usage::CodexUsageObservationRepository for UsageProjection {
    fn start_observation(&self, o: CodexUsageObservation) {
        self.1.lock().unwrap().entry(o.session.clone()).or_insert(o);
    }
    fn has_observation(&self, id: &str) -> bool {
        self.1.lock().unwrap().contains_key(id)
    }
    fn accept_record(
        &self,
        id: &str,
        record: &crate::domain::provider_usage::CodexUsageRecord,
    ) -> bool {
        self.1
            .lock()
            .unwrap()
            .get_mut(id)
            .is_some_and(|observation| observation.accept(record))
    }
    fn retain_observations(&self, ids: &[String], poll_started_at: std::time::SystemTime) {
        self.1
            .lock()
            .unwrap()
            .retain(|_, observation| observation.retain_for_poll(ids, poll_started_at));
    }
}
#[tokio::test]
async fn test_使用率監視_受理したcodexの開始時刻から現行bindingを監視する() {
    use crate::domain::provider_lifecycle::ProviderPayloadInterpretation;
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let sessions = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save: false,
        save_observed: None,
    });
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(MemoryLifecycleEvents),
    ));
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let source = Arc::new(UsageSource::default());
    *source.record.lock().unwrap() = "old".into();
    let projection = Arc::new(UsageProjection::default());
    let clock = Arc::new(ChangingClock(std::sync::atomic::AtomicU64::new(100)));
    let usage = Arc::new(crate::usecase::provider_usage::ProviderUsageUsecase::new(
        source.clone(),
        projection.clone(),
        projection.clone(),
        projection.clone(),
        clock.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
    ));
    let interpreter = Arc::new(PayloadInterpreter {
        calls: Mutex::new(Vec::new()),
        result: Ok(ProviderPayloadInterpretation::Signal(
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider-session",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )),
    });
    let ingress = ProviderLifecycleIngressUsecase::new(
        interpreter,
        Arc::new(crate::usecase::test_helpers::TestIdentity),
        lifecycle.clone(),
        Arc::new(AgentSessionUsecase::new(
            sessions.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        )),
        Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        ))),
        (sessions, Arc::new(MemoryWorkflowStops::default())),
        crate::test_support::state_subscription::test_subscriptions(),
    )
    .with_usage(usage.clone());
    let input = || ProviderPayloadInput {
        provider: ProviderKind::Codex,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload: b"start",
    };
    // When / Then
    assert!(matches!(
        ingress
            .receive_payload(&slot, "invalid", input())
            .await
            .unwrap()
            .0,
        ProviderLifecycleIngressResult::Rejected(_)
    ));
    assert_eq!(source.reads.load(std::sync::atomic::Ordering::Relaxed), 0);
    let (result, started) = ingress
        .receive_payload(&slot, armed.capability(), input())
        .await
        .unwrap();
    assert_eq!(
        (result, started),
        (ProviderLifecycleIngressResult::Applied, true)
    );
    clock.0.store(200, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        ingress
            .receive_payload(&slot, armed.capability(), input())
            .await
            .unwrap()
            .0,
        ProviderLifecycleIngressResult::Duplicate
    );
    {
        let observation = projection.1.lock().unwrap();
        assert!(!observation["provider-session"].retain_for_poll(
            &[],
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(150)
        ));
    }
    assert_eq!(source.reads.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(usage
        .poll_active_codex(&lifecycle)
        .await
        .unwrap()
        .is_empty());
    assert!(usage.snapshot().is_empty());
    *source.record.lock().unwrap() = "new".into();
    usage.poll_active_codex(&lifecycle).await.unwrap();
    assert_eq!(usage.snapshot()[0].plan.as_deref(), Some("pro"));
    lifecycle.release(&slot, armed.binding_id()).await.unwrap();
    let reads = source.reads.load(std::sync::atomic::Ordering::Relaxed);
    usage.poll_active_codex(&lifecycle).await.unwrap();
    assert_eq!(
        source.reads.load(std::sync::atomic::Ordering::Relaxed),
        reads
    );
}

#[tokio::test]
async fn test_使用率読取失敗_session開始は読取を待たず適用し監視時に失敗を返す() {
    use crate::domain::provider_lifecycle::ProviderPayloadInterpretation;
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let sessions = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save: false,
        save_observed: None,
    });
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(MemoryLifecycleEvents),
    ));
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let source = Arc::new(UsageSource {
        fail: true,
        ..Default::default()
    });
    *source.record.lock().unwrap() = "old".into();
    let projection = Arc::new(UsageProjection::default());
    let usage = Arc::new(crate::usecase::provider_usage::ProviderUsageUsecase::new(
        source.clone(),
        projection.clone(),
        projection.clone(),
        projection,
        Arc::new(Clock),
        crate::test_support::state_subscription::test_subscriptions(),
    ));
    let interpreter = Arc::new(PayloadInterpreter {
        calls: Mutex::new(Vec::new()),
        result: Ok(ProviderPayloadInterpretation::Signal(
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider-session",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )),
    });
    let ingress = ProviderLifecycleIngressUsecase::new(
        interpreter,
        Arc::new(crate::usecase::test_helpers::TestIdentity),
        lifecycle.clone(),
        Arc::new(AgentSessionUsecase::new(
            sessions.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        )),
        Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        ))),
        (sessions, Arc::new(MemoryWorkflowStops::default())),
        crate::test_support::state_subscription::test_subscriptions(),
    )
    .with_usage(usage.clone());
    let input = || ProviderPayloadInput {
        provider: ProviderKind::Codex,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload: b"start",
    };
    // When
    let (result, started) = ingress
        .receive_payload(&slot, armed.capability(), input())
        .await
        .unwrap();
    // Then
    assert_eq!(
        (result, started),
        (ProviderLifecycleIngressResult::Applied, true)
    );
    assert_eq!(source.reads.load(std::sync::atomic::Ordering::Relaxed), 0);
    let failures = usage.poll_active_codex(&lifecycle).await.unwrap();
    match &failures[0] {
        crate::domain::provider_usage::UsageError::Technical(error) => {
            assert_eq!(error.nature, TechnicalFailureNature::TimedOut);
            assert_eq!(error.message, "usage unavailable");
        }
        error => panic!("unexpected usage failure: {error}"),
    }
    assert_eq!(
        lifecycle
            .provider_sessions(ProviderKind::Codex)
            .await
            .unwrap(),
        vec!["provider-session"]
    );
}

struct ChangingClock(std::sync::atomic::AtomicU64);
impl ProviderUsageClock for ChangingClock {
    fn now(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
}

#[tokio::test]
async fn test_使用率受付_ingressで資格を照合し拒否した要求では値を変えない() {
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let sessions = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save: false,
        save_observed: None,
    });
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(MemoryLifecycleEvents),
    ));
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Claude, scope.clone())
        .await
        .unwrap();
    let projection = Arc::new(UsageProjection::default());
    let usage = Arc::new(crate::usecase::provider_usage::ProviderUsageUsecase::new(
        Arc::new(UsageSource::default()),
        projection.clone(),
        projection.clone(),
        projection,
        Arc::new(Clock),
        crate::test_support::state_subscription::test_subscriptions(),
    ));
    let ingress = ProviderLifecycleIngressUsecase::new(
        Arc::new(PayloadInterpreter {
            calls: Mutex::new(Vec::new()),
            result: Ok(crate::domain::provider_lifecycle::ProviderPayloadInterpretation::Subagent),
        }),
        Arc::new(crate::usecase::test_helpers::TestIdentity),
        lifecycle,
        Arc::new(AgentSessionUsecase::new(
            sessions.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        )),
        Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        ))),
        (sessions, Arc::new(MemoryWorkflowStops::default())),
        crate::test_support::state_subscription::test_subscriptions(),
    );
    // When / Then
    assert!(matches!(
        ingress
            .receive_usage(
                &slot,
                armed.capability(),
                armed.binding_id(),
                &scope,
                b"valid"
            )
            .await,
        Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable)
    ));
    assert!(usage.snapshot().is_empty());
    let ingress = ingress.with_usage(usage.clone());
    assert_eq!(
        ingress
            .receive_usage(
                &slot,
                armed.capability(),
                armed.binding_id(),
                &scope,
                b"valid",
            )
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    let saved = usage.snapshot();
    assert_eq!(saved[0].windows[0].used_percent, 70.0);
    assert_eq!(
        ingress
            .receive_usage(&slot, "invalid", armed.binding_id(), &scope, b"updated",)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(
            crate::domain::provider_lifecycle::ProviderLifecycleRejection::InvalidCapability
        )
    );
    assert_eq!(usage.snapshot(), saved);
}

#[tokio::test]
async fn test_使用率監視_hook保存失敗後の再送で欠けた観測を復旧する() {
    use crate::domain::provider_lifecycle::ProviderPayloadInterpretation;
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        session_location("session"),
    )
    .unwrap();
    let sessions = Arc::new(MemoryAgentSessions {
        reads: Default::default(),
        activity: Default::default(),
        stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
        fail_save: false,
        fail_activity_save: false,
        save_observed: None,
    });
    let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(MemoryLifecycleEvents),
    ));
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let source = Arc::new(UsageSource::default());
    *source.record.lock().unwrap() = "old".into();
    let projection = Arc::new(UsageProjection::default());
    let clock = Arc::new(ChangingClock(std::sync::atomic::AtomicU64::new(100)));
    let usage = Arc::new(crate::usecase::provider_usage::ProviderUsageUsecase::new(
        source.clone(),
        projection.clone(),
        projection.clone(),
        projection.clone(),
        clock.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
    ));
    let interpreter = Arc::new(PayloadInterpreter {
        calls: Mutex::new(Vec::new()),
        result: Ok(ProviderPayloadInterpretation::Signal(
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider-session",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )),
    });
    let hook_health = Arc::new(MemoryHookHealth::default());
    let health = Arc::new(ProviderHookHealthUsecase::new(hook_health.clone()));
    hook_health
        .fail_saves
        .store(4, std::sync::atomic::Ordering::Relaxed);
    let ingress = ProviderLifecycleIngressUsecase::new(
        interpreter,
        Arc::new(crate::usecase::test_helpers::TestIdentity),
        lifecycle.clone(),
        Arc::new(AgentSessionUsecase::new(
            sessions.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        )),
        health,
        (sessions, Arc::new(MemoryWorkflowStops::default())),
        crate::test_support::state_subscription::test_subscriptions(),
    )
    .with_usage(usage.clone());
    let input = || ProviderPayloadInput {
        provider: ProviderKind::Codex,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload: b"start",
    };
    // When
    assert!(matches!(
        ingress
            .receive_payload(&slot, armed.capability(), input())
            .await,
        Err(ProviderLifecycleIngressUsecaseError::StorageUnavailable)
    ));
    assert!(projection.1.lock().unwrap().is_empty());
    let result = ingress
        .receive_payload(&slot, armed.capability(), input())
        .await
        .unwrap();
    // Then
    assert_eq!(result.0, ProviderLifecycleIngressResult::Duplicate);
    assert!(projection
        .1
        .lock()
        .unwrap()
        .contains_key("provider-session"));
    *source.record.lock().unwrap() = "new".into();
    usage.poll_active_codex(&lifecycle).await.unwrap();
    assert_eq!(usage.snapshot()[0].plan.as_deref(), Some("pro"));
}

mod signals {
    use super::*;
    use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;
    use crate::domain::provider_lifecycle::ProviderLifecycleUnavailableReason;
    use crate::usecase::agent_session::test_helpers::workflow_location;

    fn unused_interpreter() -> Arc<PayloadInterpreter> {
        std::sync::Arc::new(PayloadInterpreter {
            calls: Mutex::default(),
            result: Ok(crate::domain::provider_lifecycle::ProviderPayloadInterpretation::Subagent),
        })
    }

    #[tokio::test]
    async fn test_実行中の会話の停止_プロバイダーと実行木をまとめて保存する() {
        let mut session = AgentSession::create(
            "agent-workflow-stop",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            workflow_location("workflow-1", "node-execution-1"),
        )
        .unwrap();

        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Mutex::new(Some(AgentSessionActivity::Working)),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let transaction = Arc::new(MemoryWorkflowStops::default());
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let notifier = Arc::new(RecordingChangeNotifier::default());
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                agent_repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (agent_repository.clone(), transaction.clone()),
            notifier.subscriptions.clone(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-workflow-stop").unwrap();
        let scope = ProviderLifecycleScope::new("agent-workflow-stop").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope.clone(),
                    "codex-session-1",
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await
            .unwrap();
        // Given: follow-up が slot を再取得でき、完了まで待たれることを確かめる。
        let live = lifecycle.find_slot(&slot_id).unwrap().unwrap();
        let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed = completed.clone();
        *transaction.follow_up.lock().unwrap() = Some(Box::pin(async move {
            assert!(
                live.try_lock().is_ok(),
                "follow-up must run after slot unlock"
            );
            tokio::task::yield_now().await;
            observed.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }));
        let revision_before_stop = agent_repository.stored.lock().unwrap().revision();
        let result = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_observed(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope,
                    "codex-session-1",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(result, ProviderLifecycleIngressResult::Applied);
        assert!(completed.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            agent_repository.stored.lock().unwrap().revision(),
            revision_before_stop
        );
        assert_eq!(
            agent_repository.activity.lock().unwrap().unwrap(),
            AgentSessionActivity::Working
        );
        assert!(notifier.worktree_paths.lock().unwrap().is_empty());
        {
            let commits = transaction.commits.lock().unwrap();
            assert_eq!(commits.len(), 1);
            assert_eq!(
                commits[0].0.conversation_after_stop.agent_session_id(),
                "agent-workflow-stop"
            );
            assert_eq!(commits[0].0.tree_id, "workflow-1");
            assert_eq!(commits[0].0.node_execution_id, "node-execution-1");
            assert_eq!(commits[0].0.binding_id, armed.binding_id());
            assert_eq!(commits[0].1.len(), 1);
        }

        // When: 記録後の follow-up が失敗した場合も、呼出元へその失敗を返す。
        *transaction.follow_up.lock().unwrap() = Some(Box::pin(async {
            Err(ProviderLifecycleIngressUsecaseError::Conflict)
        }));
        let next_turn = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_observed(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    ProviderLifecycleScope::new("agent-workflow-stop").unwrap(),
                    "codex-session-1",
                    None,
                )
                .unwrap(),
            )
            .await;
        // Then
        assert_eq!(
            next_turn,
            Err(ProviderLifecycleIngressUsecaseError::Conflict)
        );
        {
            let commits = transaction.commits.lock().unwrap();
            assert_eq!(commits.len(), 2);
            assert_eq!(commits[1].1.len(), 1);
        }

        let wrong_binding = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_observed(
                    "different-binding",
                    ProviderKind::Codex,
                    ProviderLifecycleScope::new("agent-workflow-stop").unwrap(),
                    "codex-session-1",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        assert!(matches!(
            wrong_binding,
            ProviderLifecycleIngressResult::Rejected(
                crate::domain::provider_lifecycle::ProviderLifecycleRejection::BindingExpired
            )
        ));
        assert_eq!(transaction.commits.lock().unwrap().len(), 2);

        let wrong_session = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_observed(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    ProviderLifecycleScope::new("different-agent-session").unwrap(),
                    "codex-session-1",
                    None,
                )
                .unwrap(),
            )
            .await;
        assert_eq!(
            wrong_session.unwrap_err(),
            ProviderLifecycleIngressUsecaseError::InvalidInput
        );
        assert_eq!(transaction.commits.lock().unwrap().len(), 2);

        let stop_failure = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_failed(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    ProviderLifecycleScope::new("agent-workflow-stop").unwrap(),
                    "codex-session-1",
                    None,
                    "hook failed",
                )
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stop_failure, ProviderLifecycleIngressResult::Applied);
        assert_eq!(transaction.commits.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_worktree削除中_provider_hookの状態変更を保存前に拒否する() {
        // Given
        let id = "agent-deleting-hook";
        let mut session = AgentSession::create(
            id,
            WorkspaceIdentity::new("/repo/worktree"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            session_location(id),
        )
        .unwrap();
        session.take_uncommitted_events();
        let repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let before = repository.stored.lock().unwrap().clone();
        let transaction = Arc::new(MemoryWorkflowStops::default());
        let health = Arc::new(MemoryHookHealth::default());
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(health.clone())),
            (repository.clone(), transaction.clone()),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        let slot = ProviderLifecycleSlotId::new("slot-deleting-hook").unwrap();
        let scope = ProviderLifecycleScope::new(id).unwrap();
        let armed = lifecycle
            .arm(slot.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        let _deletion = transaction
            .operations
            .delete("/repo/worktree")
            .await
            .unwrap();
        // When / Then
        for signal in [
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
            ProviderLifecycleSignal::stop_observed(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider",
                None,
            )
            .unwrap(),
            ProviderLifecycleSignal::activity_observed(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider",
                None,
                AgentSessionActivity::Working,
            )
            .unwrap(),
        ] {
            assert_eq!(
                ingress.receive(&slot, armed.capability(), signal).await,
                Err(ProviderLifecycleIngressUsecaseError::Conflict)
            );
        }
        assert_eq!(*repository.stored.lock().unwrap(), before);
        assert!(transaction.commits.lock().unwrap().is_empty());
        assert!(health.stored.lock().unwrap().is_empty());
    }

    async fn assert_activity_ingress_for_location(
        agent_session_id: &str,
        location: AgentSessionTreeLocation,
    ) {
        let mut session = AgentSession::create(
            agent_session_id,
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            location,
        )
        .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let transaction = Arc::new(MemoryWorkflowStops::default());
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let notifier = Arc::new(RecordingChangeNotifier::default());
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                agent_repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (agent_repository.clone(), transaction.clone()),
            notifier.subscriptions.clone(),
        );
        let slot_id = ProviderLifecycleSlotId::new(format!("slot-{agent_session_id}")).unwrap();
        let scope = ProviderLifecycleScope::new(agent_session_id).unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope.clone(),
                    format!("provider-{agent_session_id}"),
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await
            .unwrap();

        let working = || {
            ProviderLifecycleSignal::activity_observed(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                format!("provider-{agent_session_id}"),
                None,
                AgentSessionActivity::Working,
            )
            .unwrap()
        };
        assert_eq!(
            ingress
                .receive(&slot_id, armed.capability(), working())
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        let revision_after_transition = agent_repository.stored.lock().unwrap().revision();
        assert_eq!(
            ingress
                .receive(&slot_id, armed.capability(), working())
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Duplicate
        );
        assert_eq!(
            agent_repository.stored.lock().unwrap().revision(),
            revision_after_transition
        );
        assert_eq!(
            agent_repository.activity.lock().unwrap().unwrap(),
            AgentSessionActivity::Working
        );
        assert!(transaction.commits.lock().unwrap().is_empty());
        assert_eq!(
            notifier.worktree_paths.lock().unwrap().as_slice(),
            ["/repo"]
        );
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_活動観測はrootとworkflow子で同じ経路を使い同値を保存しない(// Given
    ) {
        // When / Then
        assert_activity_ingress_for_location(
            "agent-activity-root",
            session_location("agent-activity-root"),
        )
        .await;
        assert_activity_ingress_for_location(
            "agent-activity-child",
            workflow_location("workflow-activity", "node-activity"),
        )
        .await;
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_活動保存失敗は状態とrevisionと通知を変えない() {
        // Given
        let mut session = AgentSession::create(
            "agent-activity-save-failure",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            session_location("agent-activity-save-failure"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: true,
            save_observed: None,
        });
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let notifier = Arc::new(RecordingChangeNotifier::default());
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                agent_repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (
                agent_repository.clone(),
                Arc::new(MemoryWorkflowStops::default()),
            ),
            notifier.subscriptions.clone(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-activity-save-failure").unwrap();
        let scope = ProviderLifecycleScope::new("agent-activity-save-failure").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope.clone(),
                    "codex-session-activity-save-failure",
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await
            .unwrap();
        let before_activity = *agent_repository.activity.lock().unwrap();
        let before = agent_repository.stored.lock().unwrap().clone();
        let notifications_before = notifier.worktree_paths.lock().unwrap().clone();

        // When
        let error = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::activity_observed(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope,
                    "codex-session-activity-save-failure",
                    None,
                    AgentSessionActivity::Working,
                )
                .unwrap(),
            )
            .await
            .unwrap_err();

        // Then
        assert_eq!(
            error,
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        );
        let after = agent_repository.stored.lock().unwrap();
        assert_eq!(*agent_repository.activity.lock().unwrap(), before_activity);
        assert_eq!(after.revision(), before.revision());
        assert_eq!(
            notifier.worktree_paths.lock().unwrap().as_slice(),
            notifications_before
        );
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_claudeのstop_failureは活動だけをawaiting_instructionへ戻す(// Given
    ) {
        let mut session = AgentSession::create(
            "agent-stop-failure",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            Default::default(),
            workflow_location("workflow-stop-failure", "node-stop-failure"),
        )
        .unwrap();

        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Mutex::new(Some(AgentSessionActivity::Working)),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let transaction = Arc::new(MemoryWorkflowStops::default());
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let notifier = Arc::new(RecordingChangeNotifier::default());
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                agent_repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (agent_repository.clone(), transaction.clone()),
            notifier.subscriptions.clone(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-stop-failure").unwrap();
        let scope = ProviderLifecycleScope::new("agent-stop-failure").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Claude, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Claude,
                    scope.clone(),
                    "claude-session-stop-failure",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        let stop_failure = || {
            ProviderLifecycleSignal::stop_failed(
                armed.binding_id(),
                ProviderKind::Claude,
                scope.clone(),
                "claude-session-stop-failure",
                None,
                "provider request failed",
            )
            .unwrap()
        };
        let revision_before = agent_repository.stored.lock().unwrap().revision();
        // When / Then
        assert_eq!(
            ingress
                .receive(&slot_id, armed.capability(), stop_failure())
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        assert_eq!(
            agent_repository.activity.lock().unwrap().unwrap(),
            AgentSessionActivity::AwaitingInstruction
        );
        assert_eq!(
            agent_repository.stored.lock().unwrap().revision(),
            revision_before + 1
        );
        assert!(transaction.commits.lock().unwrap().is_empty());
        assert_eq!(
            notifier.worktree_paths.lock().unwrap().as_slice(),
            ["/repo"]
        );

        let revision_after_transition = agent_repository.stored.lock().unwrap().revision();
        ingress
            .receive(&slot_id, armed.capability(), stop_failure())
            .await
            .unwrap();
        assert_eq!(
            agent_repository.stored.lock().unwrap().revision(),
            revision_after_transition
        );
        assert!(transaction.commits.lock().unwrap().is_empty());
        assert_eq!(
            notifier.worktree_paths.lock().unwrap().as_slice(),
            ["/repo"]
        );
    }

    #[tokio::test]
    async fn test_単独会話の停止_実行木と同じトランザクションで保存する() {
        // Given
        let mut session = AgentSession::create(
            "agent-standalone-stop",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            Default::default(),
            session_location("agent-standalone-stop"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let transaction = Arc::new(MemoryWorkflowStops::default());
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            Arc::new(AgentSessionUsecase::new(
                agent_repository.clone(),
                Arc::new(FakeThreadRepository::default()),
                AgentSessionService::new(
                    Arc::new(RecordingTerminal::default()),
                    Arc::new(RecordingTerminalInput::default()),
                ),
                crate::usecase::workspace_state::test_support::test_session_tabs(),
            )),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (agent_repository, transaction.clone()),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-standalone-stop").unwrap();
        let scope = ProviderLifecycleScope::new("agent-standalone-stop").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Claude, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Claude,
                    scope.clone(),
                    "claude-session-1",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        // When
        let result = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::stop_observed(
                    armed.binding_id(),
                    ProviderKind::Claude,
                    scope,
                    "claude-session-1",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();

        // Then
        assert_eq!(result, ProviderLifecycleIngressResult::Applied);
        let commits = transaction.commits.lock().unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(
            commits[0].0.conversation_after_stop.agent_session_id(),
            "agent-standalone-stop"
        );
        assert_eq!(commits[0].0.tree_id, "agent-standalone-stop");
        assert_eq!(commits[0].0.node_execution_id, "agent-standalone-stop");
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_session_startでwarningを解除しsession_idを所有する() {
        // Given
        let mut session = AgentSession::create(
            "agent-1",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            session_location("agent-1"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let sessions = Arc::new(AgentSessionUsecase::new(
            agent_repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        ));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        )));
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            sessions,
            health.clone(),
            (
                agent_repository.clone(),
                Arc::new(MemoryWorkflowStops::default()),
            ),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-1").unwrap();
        let scope = ProviderLifecycleScope::new("agent-1").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        health
            .record_launch(
                ProviderKind::Codex,
                slot_id.as_str(),
                "launch-before-unavailable",
            )
            .await
            .unwrap();
        health
            .record_unavailable(
                ProviderKind::Codex,
                slot_id.as_str(),
                ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed,
                "hook-delivery-unconfirmed",
            )
            .await
            .unwrap();
        assert_eq!(health.warnings().await.unwrap().len(), 1);

        let signal = ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Codex,
            scope,
            "codex-session-1",
            Some("/provider/rollout.jsonl"),
        )
        .unwrap();
        // When
        ingress
            .receive(&slot_id, armed.capability(), signal)
            .await
            .unwrap();

        // Then
        assert!(health.warnings().await.unwrap().is_empty());
        let stored = agent_repository.stored.lock().unwrap();
        assert_eq!(
            stored.session().provider_session_id(),
            Some("codex-session-1")
        );
        assert_eq!(
            stored.session().transcript_ref(),
            Some("/provider/rollout.jsonl")
        );
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_session関連付け失敗時はwarningを解除しない() {
        // Given
        let mut session = AgentSession::create(
            "agent-1",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            session_location("agent-1"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: true,
            fail_activity_save: false,
            save_observed: None,
        });
        let sessions = Arc::new(AgentSessionUsecase::new(
            agent_repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        ));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        )));
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            sessions,
            health.clone(),
            (agent_repository, Arc::new(MemoryWorkflowStops::default())),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-failed-association").unwrap();
        let scope = ProviderLifecycleScope::new("agent-1").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        health
            .record_launch(
                ProviderKind::Codex,
                slot_id.as_str(),
                "launch-before-warning",
            )
            .await
            .unwrap();
        health
            .record_unavailable(
                ProviderKind::Codex,
                slot_id.as_str(),
                ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed,
                "warning-before-session-start",
            )
            .await
            .unwrap();

        // When
        let error = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope,
                    "codex-session-1",
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await
            .unwrap_err();

        // Then
        assert_eq!(
            error,
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        );
        assert_eq!(health.warnings().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_session関連付け拒否時にlifecycleを確定しない() {
        // Given
        let mut session = AgentSession::create(
            "agent-consistent",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            Default::default(),
            session_location("agent-consistent"),
        )
        .unwrap();
        session.take_uncommitted_events();
        session
            .associate_provider_session("codex-session-correct", None)
            .unwrap();
        session.take_uncommitted_events();
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 2)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: None,
        });
        let sessions = Arc::new(AgentSessionUsecase::new(
            agent_repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        ));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let ingress = ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            sessions,
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (agent_repository, Arc::new(MemoryWorkflowStops::default())),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        let slot_id = ProviderLifecycleSlotId::new("slot-consistent").unwrap();
        let scope = ProviderLifecycleScope::new("agent-consistent").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();

        // When
        let wrong = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope.clone(),
                    "codex-session-wrong",
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await;
        // Then
        assert_eq!(
            wrong.unwrap_err(),
            ProviderLifecycleIngressUsecaseError::InvalidInput
        );

        let correct = ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Codex,
                    scope,
                    "codex-session-correct",
                    Some("/provider/rollout.jsonl"),
                )
                .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(correct, ProviderLifecycleIngressResult::Applied);
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_session操作lock解放後にsession_startを関連付ける() {
        // Given
        let mut session = AgentSession::create(
            "agent-locked",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            Default::default(),
            session_location("agent-locked"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let save_observed = Arc::new(tokio::sync::Notify::new());
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: Some(save_observed.clone()),
        });
        let sessions = Arc::new(AgentSessionUsecase::new(
            agent_repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        ));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        )));
        let ingress = Arc::new(ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            sessions.clone(),
            health,
            (agent_repository, Arc::new(MemoryWorkflowStops::default())),
            crate::test_support::state_subscription::test_subscriptions(),
        ));
        let slot_id = ProviderLifecycleSlotId::new("slot-locked").unwrap();
        let scope = ProviderLifecycleScope::new("agent-locked").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Claude, scope.clone())
            .await
            .unwrap();
        let operation = sessions.lock_operation("agent-locked").await.unwrap();
        // When
        let receive = ingress.receive(
            &slot_id,
            armed.capability(),
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Claude,
                scope,
                "claude-session-locked",
                None,
            )
            .unwrap(),
        );
        tokio::pin!(receive);
        // Then
        assert!(futures_util::poll!(&mut receive).is_pending());
        assert!(
            futures_util::poll!(std::pin::pin!(save_observed.notified())).is_pending(),
            "同じAgentSessionの操作lock中にSessionStartを保存してはならない"
        );

        drop(operation);
        assert_eq!(
            receive.await.unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        assert!(futures_util::poll!(std::pin::pin!(save_observed.notified())).is_ready());
    }

    #[tokio::test]
    async fn test_provider_lifecycle_ingress_session操作lock解放後に活動観測を保存する() {
        // Given: provider session を関連付け済みで、保存通知を観測できる AgentSession
        let mut session = AgentSession::create(
            "agent-activity-locked",
            WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Claude,
            Default::default(),
            session_location("agent-activity-locked"),
        )
        .unwrap();
        session.take_uncommitted_events();
        let save_observed = Arc::new(tokio::sync::Notify::new());
        let agent_repository = Arc::new(MemoryAgentSessions {
            reads: Default::default(),
            activity: Default::default(),
            stored: Mutex::new(VersionedAgentSession::restored(session, 1)),
            fail_save: false,
            fail_activity_save: false,
            save_observed: Some(save_observed.clone()),
        });
        let sessions = Arc::new(AgentSessionUsecase::new(
            agent_repository.clone(),
            Arc::new(FakeThreadRepository::default()),
            AgentSessionService::new(
                Arc::new(RecordingTerminal::default()),
                Arc::new(RecordingTerminalInput::default()),
            ),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
        ));
        let lifecycle = Arc::new(ProviderLifecycleUsecase::new(
            Arc::new(LocalProviderLifecycleCredentialGateway),
            Arc::new(MemoryLifecycleEvents),
        ));
        let ingress = Arc::new(ProviderLifecycleIngressUsecase::new(
            unused_interpreter(),
            std::sync::Arc::new(crate::usecase::test_helpers::TestIdentity),
            lifecycle.clone(),
            sessions.clone(),
            Arc::new(ProviderHookHealthUsecase::new(Arc::new(
                MemoryHookHealth::default(),
            ))),
            (
                agent_repository.clone(),
                Arc::new(MemoryWorkflowStops::default()),
            ),
            crate::test_support::state_subscription::test_subscriptions(),
        ));
        let slot_id = ProviderLifecycleSlotId::new("slot-activity-locked").unwrap();
        let scope = ProviderLifecycleScope::new("agent-activity-locked").unwrap();
        let armed = lifecycle
            .arm(slot_id.clone(), ProviderKind::Claude, scope.clone())
            .await
            .unwrap();
        ingress
            .receive(
                &slot_id,
                armed.capability(),
                ProviderLifecycleSignal::session_started(
                    armed.binding_id(),
                    ProviderKind::Claude,
                    scope.clone(),
                    "claude-session-activity-locked",
                    None,
                )
                .unwrap(),
            )
            .await
            .unwrap();
        assert!(futures_util::poll!(std::pin::pin!(save_observed.notified())).is_ready());

        // When: operation lock を外部で保持したまま活動 signal を受信する
        let operation = sessions
            .lock_operation("agent-activity-locked")
            .await
            .unwrap();
        let receive = ingress.receive(
            &slot_id,
            armed.capability(),
            ProviderLifecycleSignal::activity_observed(
                armed.binding_id(),
                ProviderKind::Claude,
                scope,
                "claude-session-activity-locked",
                None,
                AgentSessionActivity::Working,
            )
            .unwrap(),
        );
        tokio::pin!(receive);
        // Then
        assert!(futures_util::poll!(&mut receive).is_pending());
        assert!(
            futures_util::poll!(std::pin::pin!(save_observed.notified())).is_pending(),
            "同じAgentSessionの操作lock中に活動状態を保存してはならない"
        );
        drop(operation);
        assert_eq!(
            receive.await.unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        assert_eq!(
            agent_repository.activity.lock().unwrap().unwrap(),
            AgentSessionActivity::Working
        );
    }
}

impl ProviderLifecycleIngressUsecase {
    pub(crate) async fn hold_session_operation(
        &self,
        id: &str,
    ) -> tokio::sync::OwnedMutexGuard<()> {
        self.sessions.lock_operation(id).await.unwrap()
    }
}

#[tokio::test]
async fn test_端末通知_排他を待つ間に交代した世代の状態を読む() {
    use std::sync::atomic::Ordering;
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, ingress) = program_status_fixture(terminal.clone(), false);
    let guard = ingress.sessions.lock_operation("session").await.unwrap();
    let owner = usecase.owner_for_change("key", 2).unwrap();
    let receive = usecase.reflect(&owner, "change");
    tokio::pin!(receive);
    // When
    assert!(futures_util::poll!(&mut receive).is_pending());
    let versions_while_waiting = terminal.version_reads.load(Ordering::SeqCst);
    let reads_while_waiting = terminal.status_reads.load(Ordering::SeqCst);
    terminal.changed.store(true, Ordering::SeqCst);
    drop(guard);
    receive.await.unwrap();
    // Then
    assert_eq!(versions_while_waiting, 1);
    assert_eq!(reads_while_waiting, 0);
    assert_eq!(terminal.status_reads.load(Ordering::SeqCst), 1);
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

async fn receive_codex_stop(
    ingress: &ProviderLifecycleIngressUsecase,
    repository: &MemoryAgentSessions,
) {
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let armed = ingress
        .lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let start = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Codex,
        scope.clone(),
        "provider",
        Some("/transcript"),
    )
    .unwrap();
    ingress
        .receive(&slot, armed.capability(), start)
        .await
        .unwrap();
    let revision = repository.stored.lock().unwrap().revision();
    let stop = ProviderLifecycleSignal::stop_observed(
        armed.binding_id(),
        ProviderKind::Codex,
        scope,
        "provider",
        None,
    )
    .unwrap();
    let result = ingress
        .receive(&slot, armed.capability(), stop)
        .await
        .unwrap();
    assert_eq!(result, ProviderLifecycleIngressResult::Applied);
    assert_eq!(repository.stored.lock().unwrap().revision(), revision);
}

#[tokio::test]
async fn test_停止の受け付け_停止前の通知では指示待ちを保ち停止後の変更を反映する() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, ingress) = program_status_fixture(terminal.clone(), false);
    // When
    receive_codex_stop(&ingress, &repository).await;
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "late")
        .await
        .unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
    // When
    terminal
        .changed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "changed")
        .await
        .unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

#[tokio::test]
async fn test_停止の受け付け_実行木がなければ未反映の版を読み直して反映する() {
    // Given
    let (usecase, repository, ingress, _) = program_status_fixture_with_tree(
        Arc::new(Terminal::default()),
        ProviderKind::Codex,
        false,
        true,
    );
    receive_codex_stop(&ingress, &repository).await;
    assert_eq!(*repository.activity.lock().unwrap(), None);
    // When
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
        .await
        .unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
}

#[tokio::test]
async fn test_停止の受け付け_停止の記録直後に同じ世代が知らせた状態を反映する() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, ingress, stops) =
        program_status_fixture_with_tree(terminal.clone(), ProviderKind::Codex, false, false);
    *stops.after_commit.lock().unwrap() = Some(Box::new(move || {
        terminal
            .blocked
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    // When
    receive_codex_stop(&ingress, &repository).await;
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "changed")
        .await
        .unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

#[tokio::test]
async fn test_端末通知_隔離先の削除中は活動を保存せず競合を返す() {
    // Given
    let (usecase, repository, _, stops) = program_status_fixture_with_tree(
        Arc::new(Terminal::default()),
        ProviderKind::Codex,
        false,
        false,
    );
    let _deletion = stops.operations.delete("/repo/worktree").await.unwrap();
    // When
    let result = usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "change")
        .await;
    // Then
    assert_eq!(result, Err(ProviderLifecycleIngressUsecaseError::Conflict));
    assert_eq!(*repository.activity.lock().unwrap(), None);
}

#[tokio::test]
async fn test_端末通知_未反映の版だけ会話と活動を一度ずつ読む() {
    // Given
    let (usecase, repository, _) = program_status_fixture(Arc::new(Terminal::default()), false);
    // When
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "first")
        .await
        .unwrap();
    let first = std::mem::take(&mut repository.reads.lock().unwrap().calls);
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "repeat")
        .await
        .unwrap();
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
        .await
        .unwrap();
    // Then
    assert_eq!(
        first,
        [
            ("find", "session".into()),
            ("find_for_activity", "session".into())
        ]
    );
    assert!(repository.reads.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn test_端末通知_次の版では会話全体を復元せず活動の記録先を読み直す() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, _, stops) =
        program_status_fixture_with_tree(terminal.clone(), ProviderKind::Codex, false, false);
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "first")
        .await
        .unwrap();
    repository.reads.lock().unwrap().calls.clear();
    stops.accepted_paths.lock().unwrap().clear();
    // When
    terminal
        .blocked
        .store(true, std::sync::atomic::Ordering::SeqCst);
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "blocked")
        .await
        .unwrap();
    // Then
    assert_eq!(
        repository.reads.lock().unwrap().calls,
        [("find_for_activity", "session".into())]
    );
    assert_eq!(
        *stops.accepted_paths.lock().unwrap(),
        ["/repo", "/repo/worktree"]
    );
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

#[tokio::test]
async fn test_端末通知_会話の引き継ぎ後は旧worktreeの削除中でも新しい作業場所で反映する() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, _, stops) =
        program_status_fixture_with_tree(terminal.clone(), ProviderKind::Codex, false, false);
    repository.attach_workflow_session("first", "/repo/old");
    let owner = usecase.owner_for_change("key", 2).unwrap();
    usecase.reflect(&owner, "first").await.unwrap();
    stops.accepted_paths.lock().unwrap().clear();
    repository.attach_workflow_session("second", "/repo/new");
    terminal
        .changed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let _deletion = stops.operations.delete("/repo/old").await.unwrap();
    // When
    usecase.reflect(&owner, "second").await.unwrap();
    // Then
    assert_eq!(
        *stops.accepted_paths.lock().unwrap(),
        ["/repo", "/repo/new"]
    );
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

#[tokio::test]
async fn test_端末通知_排他待ちの間に作業場所が変われば新しいworktreeの削除中は反映しない() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, ingress, stops) =
        program_status_fixture_with_tree(terminal.clone(), ProviderKind::Codex, false, false);
    repository.attach_workflow_session("first", "/repo/old");
    let guard = ingress.sessions.lock_operation("session").await.unwrap();
    let owner = usecase.owner_for_change("key", 2).unwrap();
    let receive = usecase.reflect(&owner, "change");
    tokio::pin!(receive);
    assert!(futures_util::poll!(&mut receive).is_pending());
    repository.attach_workflow_session("second", "/repo/new");
    terminal
        .changed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let _deletion = stops.operations.delete("/repo/new").await.unwrap();
    // When
    drop(guard);
    let result = receive.await;
    // Then
    assert_eq!(result, Err(ProviderLifecycleIngressUsecaseError::Conflict));
    assert_eq!(*repository.activity.lock().unwrap(), None);
}

#[tokio::test]
async fn test_子の会話の再照合_引き継ぎ後は端末の前の作業場所を使わない() {
    // Given
    let (usecase, repository, ingress, stops) = program_status_fixture_with_tree(
        Arc::new(Terminal::default()),
        ProviderKind::Codex,
        false,
        false,
    );
    repository.attach_workflow_session("first", "/repo/old");
    usecase
        .reflect(&usecase.owner_for_change("key", 2).unwrap(), "first")
        .await
        .unwrap();
    repository.attach_workflow_session("second", "/repo/new");
    let _deletion = stops.operations.delete("/repo/new").await.unwrap();
    // When
    let result = ingress
        .observe_awaited_session_subagents("session", "read")
        .await;
    // Then
    assert_eq!(result, Err(ProviderLifecycleIngressUsecaseError::Conflict));
}

#[tokio::test]
async fn test_子の会話の再照合_同じ呼び出しの間は会話全体を復元せず記録先を照合する() {
    // Given
    let (_, repository, ingress) = program_status_fixture(Arc::new(Terminal::default()), false);
    ingress
        .observe_awaited_session_subagents("session", "first")
        .await
        .unwrap();
    repository.reads.lock().unwrap().calls.clear();
    // When
    ingress
        .observe_awaited_session_subagents("session", "second")
        .await
        .unwrap();
    // Then
    assert_eq!(
        repository.reads.lock().unwrap().calls,
        [("find_for_activity", "session".into())]
    );
}

#[tokio::test]
async fn test_端末通知_会話がなければ活動を読まず変更しない() {
    // Given
    let (usecase, repository, _) = program_status_fixture(
        Arc::new(Terminal {
            owners: vec![
                TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "missing").unwrap(),
            ],
            ..Default::default()
        }),
        false,
    );
    // When
    usecase
        .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
        .await
        .unwrap();
    // Then
    assert_eq!(
        repository.reads.lock().unwrap().calls,
        [("find", "missing".into())]
    );
    assert_eq!(*repository.activity.lock().unwrap(), None);
}

#[tokio::test]
async fn test_端末通知_claudeの確認画面を反映し同じ版の再通知と再照合で会話を読み直さない() {
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, _, _) =
        program_status_fixture_with_tree(terminal.clone(), ProviderKind::Claude, false, false);
    *repository.activity.lock().unwrap() = Some(AgentSessionActivity::AwaitingInstruction);
    for blocked in [false, true] {
        terminal
            .blocked
            .store(blocked, std::sync::atomic::Ordering::SeqCst);
        // When
        usecase
            .reflect(&usecase.owner_for_change("key", 2).unwrap(), "first")
            .await
            .unwrap();
        let first = std::mem::take(&mut repository.reads.lock().unwrap().calls);
        let activity = *repository.activity.lock().unwrap();
        usecase
            .reflect(&usecase.owner_for_change("key", 2).unwrap(), "repeat")
            .await
            .unwrap();
        usecase
            .reflect(&usecase.reconciliation_targets().next().unwrap(), "recover")
            .await
            .unwrap();
        // Then
        if blocked {
            assert_eq!(first, [("find_for_activity", "session".into())]);
            assert_eq!(activity, Some(AgentSessionActivity::AwaitingAnswer));
        } else {
            assert_eq!(
                first,
                [
                    ("find", "session".into()),
                    ("find_for_activity", "session".into())
                ]
            );
            assert_eq!(activity, Some(AgentSessionActivity::AwaitingInstruction));
        }
        assert!(repository.reads.lock().unwrap().calls.is_empty());
        assert_eq!(*repository.activity.lock().unwrap(), activity);
    }
}

#[tokio::test]
async fn test_端末通知_会話の排他を待つ前にworkspaceと隔離先の変更を受け付ける() {
    // Given
    let (usecase, repository, ingress, stops) = program_status_fixture_with_tree(
        Arc::new(Terminal::default()),
        ProviderKind::Codex,
        false,
        false,
    );
    let gate = Arc::new(tokio::sync::Notify::new());
    repository.reads.lock().unwrap().activity_gate = Some(gate.clone());
    let guard = ingress.sessions.lock_operation("session").await.unwrap();
    let owner = usecase.owner_for_change("key", 2).unwrap();
    let receive = usecase.reflect(&owner, "change");
    tokio::pin!(receive);
    // When
    assert!(futures_util::poll!(&mut receive).is_pending());
    let paths = stops.accepted_paths.lock().unwrap().clone();
    let before = *repository.activity.lock().unwrap();
    let deletion = stops.operations.delete("/repo/worktree");
    tokio::pin!(deletion);
    assert!(futures_util::poll!(&mut deletion).is_pending());
    drop(guard);
    assert!(futures_util::poll!(&mut receive).is_pending());
    assert!(futures_util::poll!(&mut deletion).is_pending());
    gate.notify_one();
    receive.await.unwrap();
    let deleted = futures_util::poll!(&mut deletion);
    // Then
    assert!(matches!(deleted, std::task::Poll::Ready(Ok(_))));
    assert_eq!(paths, ["/repo", "/repo/worktree"]);
    assert_eq!(before, None);
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
}

#[tokio::test]
async fn test_端末の再照合_反映済みか未通知の会話の排他を待たず次の会話に反映する() {
    use crate::domain::terminal_surface::{
        entities::TerminalProgramStatuses, ProgramStatus, ProgramStatusRecordId,
        ProgramStatusReport,
    };
    use crate::domain::workflow::ReceivedProviderStop;
    use std::sync::atomic::Ordering;
    for unreported in [false, true] {
        // Given
        let first =
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "first").unwrap();
        let second =
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session").unwrap();
        let report = |status| ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status,
        };
        let mut first_statuses = TerminalProgramStatuses::new(1.into());
        if !unreported {
            first_statuses.apply(report(ProgramStatus::Working));
        }
        let mut second_statuses = TerminalProgramStatuses::new(2.into());
        second_statuses.apply(report(ProgramStatus::Working));
        second_statuses.apply(report(ProgramStatus::Error));
        let terminal = Arc::new(Terminal {
            owners: vec![first.clone(), second.clone()],
            records: [(first.clone(), first_statuses), (second, second_statuses)].into(),
            ..Default::default()
        });
        let (usecase, repository, ingress) = program_status_fixture(terminal.clone(), false);
        *repository.activity.lock().unwrap() = Some(AgentSessionActivity::Working);
        let guard = ingress.sessions.lock_operation("first").await.unwrap();
        if !unreported {
            ingress
                .sessions
                .stop_received(ReceivedProviderStop::for_test(
                    ingress.sessions.conversation_after_stop(
                        "first",
                        Some(&terminal.records[&first]),
                        BackgroundWorkAtStop::NotReported,
                    ),
                ));
        }
        // When
        for owner in usecase.reconciliation_targets() {
            let result = futures_util::poll!(Box::pin(usecase.reflect(&owner, "recover")));
            assert_eq!(result, std::task::Poll::Ready(Ok(())));
        }
        // Then
        assert_eq!(
            repository.reads.lock().unwrap().calls,
            [
                ("find", "session".into()),
                ("find_for_activity", "session".into())
            ]
        );
        assert_eq!(terminal.version_reads.load(Ordering::SeqCst), 2);
        assert_eq!(terminal.status_reads.load(Ordering::SeqCst), 1);
        assert_eq!(
            *repository.activity.lock().unwrap(),
            Some(AgentSessionActivity::AwaitingInstruction)
        );
        drop(guard);
    }
}

#[tokio::test]
async fn test_端末通知_同じ版の通知が並行して排他を待っても活動を一度だけ記録する() {
    // Given
    let (usecase, repository, ingress) =
        program_status_fixture(Arc::new(Terminal::default()), false);
    let guard = ingress.sessions.lock_operation("session").await.unwrap();
    let revision = repository.stored.lock().unwrap().revision();
    let owner = usecase.owner_for_change("key", 2).unwrap();
    let first = usecase.reflect(&owner, "first");
    let second = usecase.reflect(&owner, "second");
    tokio::pin!(first, second);
    // When
    assert!(futures_util::poll!(&mut first).is_pending());
    assert!(futures_util::poll!(&mut second).is_pending());
    drop(guard);
    first.await.unwrap();
    second.await.unwrap();
    // Then
    assert_eq!(
        repository.reads.lock().unwrap().calls,
        [
            ("find", "session".into()),
            ("find", "session".into()),
            ("find_for_activity", "session".into()),
        ]
    );
    assert_eq!(repository.stored.lock().unwrap().revision(), revision + 1);
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
}

#[tokio::test]
async fn test_端末通知_排他を待つ間に停止を受領した版で指示待ちを上書きしない() {
    use crate::domain::workflow::ReceivedProviderStop;
    // Given
    let terminal = Arc::new(Terminal::default());
    let (usecase, repository, ingress) = program_status_fixture(terminal.clone(), false);
    let owner = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session").unwrap();
    let guard = ingress.sessions.lock_operation("session").await.unwrap();
    let receive = usecase.reflect(&owner, "late");
    tokio::pin!(receive);
    // When
    assert!(futures_util::poll!(&mut receive).is_pending());
    let statuses = terminal.current_program_statuses(&owner).unwrap();
    *repository.activity.lock().unwrap() = Some(AgentSessionActivity::AwaitingInstruction);
    ingress
        .sessions
        .stop_received(ReceivedProviderStop::for_test(
            ingress.sessions.conversation_after_stop(
                "session",
                Some(&statuses),
                BackgroundWorkAtStop::NotReported,
            ),
        ));
    drop(guard);
    receive.await.unwrap();
    // Then
    assert_eq!(
        repository.reads.lock().unwrap().calls,
        [("find", "session".into())]
    );
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
}

#[tokio::test]
async fn test_子の記録_停止前の読取失敗でも停止を保存し次の照合で終了を反映する() {
    use crate::domain::agent_session::SubagentTurn;
    use crate::domain::failure::TechnicalFailure;
    struct Reader(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl ProviderSubagentTranscriptReader for Reader {
        async fn current_turn(
            &self,
            _: ProviderKind,
            _: &str,
        ) -> Result<Option<SubagentTurn>, TechnicalFailure> {
            if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                Err(TechnicalFailure {
                    nature: TechnicalFailureNature::Other,
                    message: "test".into(),
                })
            } else {
                Ok(Some(SubagentTurn::Ended))
            }
        }
    }
    // Given
    let (ingress, repo, slot, capability, stop) =
        ProviderLifecycleIngressUsecase::with_running_child(Arc::new(Reader(0.into()))).await;
    // When
    let result = ingress.receive(&slot, &capability, stop).await;
    // Then
    assert_eq!(result, Ok(ProviderLifecycleIngressResult::Applied));
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    // When
    let failures = ingress.observe_awaited_subagents("first").await;
    // Then
    assert!(matches!(
        failures.as_slice(),
        [ProviderLifecycleIngressUsecaseError::Technical(_)]
    ));
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    // When
    let failures = ingress.observe_awaited_subagents("read").await;
    // Then
    assert!(failures.is_empty());
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
    assert!(ingress.sessions.sessions_awaiting_subagents().is_empty());
}

#[tokio::test]
async fn test_子の通知_認可した許可待ちと進行と終了だけを記録する() {
    use crate::domain::provider_lifecycle::ProviderPayloadInterpretation;
    // Given
    let (status, repo, ingress, _) = program_status_fixture_with_tree(
        Arc::new(Terminal::default()),
        ProviderKind::Claude,
        false,
        false,
    );
    drop(status);
    let mut ingress = Arc::into_inner(ingress).unwrap();
    let slot = ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let armed = ingress
        .lifecycle
        .arm(slot.clone(), ProviderKind::Claude, scope.clone())
        .await
        .unwrap();
    let start = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        scope.clone(),
        "provider",
        Some("/transcript"),
    )
    .unwrap();
    ingress
        .receive(&slot, armed.capability(), start)
        .await
        .unwrap();
    for notice in [
        SubagentNotice::AwaitsPermission,
        SubagentNotice::Progressed,
        SubagentNotice::AwaitsPermission,
        SubagentNotice::Stopped,
    ] {
        let waiting = notice == SubagentNotice::AwaitsPermission;
        ingress.interpreter = Arc::new(PayloadInterpreter {
            calls: Default::default(),
            result: Ok(ProviderPayloadInterpretation::SubagentNoticed {
                subagent: SubagentId::parse("child").unwrap(),
                notice,
            }),
        });
        let input = || ProviderPayloadInput {
            provider: ProviderKind::Claude,
            binding_id: armed.binding_id(),
            scope: scope.clone(),
            payload: b"child",
        };
        let before = *repo.activity.lock().unwrap();
        // When
        let denied = ingress
            .receive_payload(&slot, "invalid", input())
            .await
            .unwrap();
        // Then
        assert!(matches!(
            denied,
            (ProviderLifecycleIngressResult::Rejected(_), false)
        ));
        assert_eq!(*repo.activity.lock().unwrap(), before);
        // When
        let accepted = ingress
            .receive_payload(&slot, armed.capability(), input())
            .await
            .unwrap();
        // Then
        assert_eq!(accepted, (ProviderLifecycleIngressResult::Applied, false));
        assert_eq!(
            *repo.activity.lock().unwrap(),
            Some(if waiting {
                AgentSessionActivity::AwaitingAnswer
            } else {
                AgentSessionActivity::AwaitingInstruction
            })
        );
    }
}

impl ProviderLifecycleIngressUsecase {
    pub(crate) async fn stopped_with_child(
        reader: Arc<dyn ProviderSubagentTranscriptReader>,
    ) -> (
        Arc<Self>,
        Arc<MemoryAgentSessions>,
        Result<ProviderLifecycleIngressResult, ProviderLifecycleIngressUsecaseError>,
    ) {
        let (ingress, repo, slot, capability, stop) = Self::with_running_child(reader).await;
        let result = ingress.receive(&slot, &capability, stop).await;
        (Arc::new(ingress), repo, result)
    }

    async fn with_running_child(
        reader: Arc<dyn ProviderSubagentTranscriptReader>,
    ) -> (
        Self,
        Arc<MemoryAgentSessions>,
        ProviderLifecycleSlotId,
        String,
        ProviderLifecycleSignal,
    ) {
        let (status, repo, ingress) = program_status_fixture(Arc::new(Terminal::default()), false);
        drop(status);
        let ingress = Arc::into_inner(ingress)
            .unwrap()
            .with_subagent_transcripts(reader);
        let slot = ProviderLifecycleSlotId::new("slot").unwrap();
        let scope = ProviderLifecycleScope::new("session").unwrap();
        let armed = ingress
            .lifecycle
            .arm(slot.clone(), ProviderKind::Codex, scope.clone())
            .await
            .unwrap();
        let start = ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Codex,
            scope.clone(),
            "provider",
            Some("/transcript"),
        )
        .unwrap();
        ingress
            .receive(&slot, armed.capability(), start)
            .await
            .unwrap();
        ingress
            .receive_subagent_notice(
                &slot,
                armed.capability(),
                ProviderKind::Codex,
                armed.binding_id(),
                &scope,
                SubagentId::parse("child").unwrap(),
                SubagentNotice::Started {
                    transcript_ref: "child.jsonl".into(),
                },
            )
            .await
            .unwrap();
        let stop = ProviderLifecycleSignal::stop_observed(
            armed.binding_id(),
            ProviderKind::Codex,
            scope,
            "provider",
            None,
        )
        .unwrap();
        (ingress, repo, slot, armed.capability().to_owned(), stop)
    }
}

#[tokio::test]
async fn test_停止の認可_無効な通知では子の記録を読まず活動を変えない() {
    struct Reader;
    #[async_trait::async_trait]
    impl ProviderSubagentTranscriptReader for Reader {
        async fn current_turn(
            &self,
            _: ProviderKind,
            _: &str,
        ) -> Result<
            Option<crate::domain::agent_session::SubagentTurn>,
            crate::domain::failure::TechnicalFailure,
        > {
            panic!("拒否する通知で会話の記録を読んだ")
        }
    }
    // Given
    let (ingress, repo, slot, _, stop) =
        ProviderLifecycleIngressUsecase::with_running_child(Arc::new(Reader)).await;
    let activity = *repo.activity.lock().unwrap();
    // When
    let result = ingress.receive(&slot, "invalid", stop).await.unwrap();
    // Then
    assert!(matches!(
        result,
        ProviderLifecycleIngressResult::Rejected(_)
    ));
    assert_eq!(*repo.activity.lock().unwrap(), activity);
}

#[tokio::test(start_paused = true)]
async fn test_子の照合_先の会話の排他待ちが次の会話の終了を妨げない() {
    use crate::domain::agent_session::SubagentTurn;
    #[derive(Default)]
    struct Reader(std::sync::Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl ProviderSubagentTranscriptReader for Reader {
        async fn current_turn(
            &self,
            _: ProviderKind,
            path: &str,
        ) -> Result<Option<SubagentTurn>, crate::domain::failure::TechnicalFailure> {
            let mut reads = self.0.lock().unwrap();
            reads.push(path.to_owned());
            Ok(Some(if reads.len() == 1 {
                SubagentTurn::Running
            } else {
                SubagentTurn::Ended
            }))
        }
    }
    // Given
    let (status, repo, ingress) = program_status_fixture(Arc::new(Terminal::default()), false);
    drop(status);
    let reader = Arc::new(Reader::default());
    let ingress = Arc::into_inner(ingress)
        .unwrap()
        .with_subagent_transcripts(reader.clone());
    repo.add_waiting_session("other", false);
    for id in ["session", "other"] {
        ingress
            .sessions
            .observe_subagent_notice(
                id,
                SubagentId::parse("child").unwrap(),
                SubagentNotice::Started {
                    transcript_ref: id.into(),
                },
                "start",
            )
            .await
            .unwrap();
        let stop =
            ingress
                .sessions
                .conversation_after_stop(id, None, BackgroundWorkAtStop::NotReported);
        ingress
            .sessions
            .stop_received(ReceivedProviderStop::for_test(stop));
    }
    let ids = ingress.sessions.sessions_awaiting_subagents();
    assert_eq!(ids.len(), 2);
    let guard = ingress.hold_session_operation(&ids[0]).await;
    // When
    for (request, expected) in [("running", &ids[..]), ("ended", &ids[..1])] {
        let failures = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            ingress.observe_awaited_subagents(request),
        )
        .await
        .expect("別の会話の排他待ちで照合が止まった");
        // Then
        assert!(failures.is_empty());
        assert!(reader.0.lock().unwrap().iter().all(|path| path == &ids[1]));
        assert_eq!(ingress.sessions.sessions_awaiting_subagents(), expected);
    }
    // When
    drop(guard);
    let failures = ingress.observe_awaited_subagents("retry").await;
    // Then
    assert!(failures.is_empty());
    assert!(ingress.sessions.sessions_awaiting_subagents().is_empty());
}

#[tokio::test]
async fn test_子の照合_終了と再開をまとめて反映し途中の指示待ちを保存も通知もしない() {
    use crate::domain::agent_session::SubagentTurn;
    use crate::test_support::state_subscription::{changes, take_changes};
    struct Reader;
    #[async_trait::async_trait]
    impl ProviderSubagentTranscriptReader for Reader {
        async fn current_turn(
            &self,
            _: ProviderKind,
            path: &str,
        ) -> Result<Option<SubagentTurn>, crate::domain::failure::TechnicalFailure> {
            Ok(Some(match path {
                "a" => SubagentTurn::Ended,
                "b" => SubagentTurn::Running,
                _ => panic!("unexpected transcript"),
            }))
        }
    }
    // Given
    let (status, repo, ingress) = program_status_fixture(Arc::new(Terminal::default()), false);
    drop(status);
    let ingress = Arc::into_inner(ingress)
        .unwrap()
        .with_subagent_transcripts(Arc::new(Reader));
    for id in ["a", "b"] {
        ingress
            .sessions
            .observe_subagent_notice(
                "session",
                SubagentId::parse(id).unwrap(),
                SubagentNotice::Started {
                    transcript_ref: id.into(),
                },
                "start",
            )
            .await
            .unwrap();
    }
    ingress
        .sessions
        .observe_subagent_turns(
            "session",
            &[(SubagentId::parse("b").unwrap(), SubagentTurn::Ended)],
            "end",
        )
        .await
        .unwrap();
    let stop = ingress.sessions.conversation_after_stop(
        "session",
        None,
        BackgroundWorkAtStop::NotReported,
    );
    assert_eq!(stop.activity(), AgentSessionActivity::Working);
    *repo.activity.lock().unwrap() = Some(stop.activity());
    ingress
        .sessions
        .stop_received(ReceivedProviderStop::for_test(stop));
    let mut notifications = changes(&ingress.subscriptions);
    let revision = repo.stored.lock().unwrap().revision();
    let reads = repo.reads_for("session");
    // When
    let failures = ingress.observe_awaited_subagents("swap").await;
    // Then
    assert!(failures.is_empty());
    assert_eq!(repo.reads_for("session"), reads + 2);
    assert_eq!(repo.stored.lock().unwrap().revision(), revision);
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    assert!(take_changes(&mut notifications).is_empty());
    // When
    let last = ingress
        .sessions
        .observe_subagent_turns(
            "session",
            &[(SubagentId::parse("b").unwrap(), SubagentTurn::Ended)],
            "last",
        )
        .await
        .unwrap();
    // Then
    assert!(last.is_some());
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
    assert!(ingress.sessions.sessions_awaiting_subagents().is_empty());
}
