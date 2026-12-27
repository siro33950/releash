mod provider_lifecycle_usecase_tests {
    use std::sync::atomic::{AtomicU8, Ordering};

    use tokio::sync::Notify;

    use super::super::*;
    use crate::domain::provider_lifecycle::{
        IssuedProviderLifecycleCredential, ProviderLifecycleCapabilityHash,
    };

    #[derive(Default)]
    struct FakeCredentials {
        next: AtomicU8,
    }

    impl ProviderLifecycleCredentialGateway for FakeCredentials {
        fn issue(&self) -> IssuedProviderLifecycleCredential {
            let sequence = self.next.fetch_add(1, Ordering::SeqCst) + 1;
            IssuedProviderLifecycleCredential::new(
                format!("binding-{sequence}"),
                format!("capability-{sequence}"),
                ProviderLifecycleCapabilityHash::from_digest([sequence; 32]),
            )
        }

        fn hash(&self, capability: &str) -> ProviderLifecycleCapabilityHash {
            let sequence = capability
                .strip_prefix("capability-")
                .and_then(|value| value.parse::<u8>().ok())
                .unwrap_or(0);
            ProviderLifecycleCapabilityHash::from_digest([sequence; 32])
        }
    }

    #[derive(Default)]
    struct RecordingEvents {
        batches: Mutex<Vec<Vec<ScopedProviderLifecycleEvent>>>,
        failure: Mutex<Option<ProviderLifecycleRepositoryError>>,
    }

    impl RecordingEvents {
        fn fail_with(&self, error: ProviderLifecycleRepositoryError) {
            *self.failure.lock().unwrap() = Some(error);
        }

        fn clear_failure(&self) {
            *self.failure.lock().unwrap() = None;
        }

        fn batch_count(&self) -> usize {
            self.batches.lock().unwrap().len()
        }
    }

    #[async_trait::async_trait]
    impl ProviderLifecycleEventRepository for RecordingEvents {
        async fn append(
            &self,
            events: Vec<ScopedProviderLifecycleEvent>,
        ) -> Result<(), ProviderLifecycleRepositoryError> {
            if let Some(error) = self.failure.lock().unwrap().clone() {
                return Err(error);
            }
            self.batches.lock().unwrap().push(events);
            Ok(())
        }

        async fn load_scope(
            &self,
            scope: &ProviderLifecycleScope,
        ) -> Result<Vec<ScopedProviderLifecycleEvent>, ProviderLifecycleRepositoryError> {
            Ok(self
                .batches
                .lock()
                .unwrap()
                .iter()
                .flatten()
                .filter_map(|event| {
                    let (event_scope, event) = event.clone().into_parts();
                    (event_scope == *scope)
                        .then(|| ScopedProviderLifecycleEvent::new(event_scope, event))
                })
                .collect())
        }
    }

    struct ConcurrentEvents {
        blocked_entered: Notify,
        independent_entered: Notify,
        release_blocked: Notify,
    }

    impl ConcurrentEvents {
        fn new() -> Self {
            Self {
                blocked_entered: Notify::new(),
                independent_entered: Notify::new(),
                release_blocked: Notify::new(),
            }
        }
    }

    #[async_trait::async_trait]
    impl ProviderLifecycleEventRepository for ConcurrentEvents {
        async fn append(
            &self,
            events: Vec<ScopedProviderLifecycleEvent>,
        ) -> Result<(), ProviderLifecycleRepositoryError> {
            let agent_session_id = events
                .into_iter()
                .next()
                .map(ScopedProviderLifecycleEvent::into_parts)
                .map(|(scope, _)| scope.agent_session_id().to_string())
                .unwrap();
            match agent_session_id.as_str() {
                "agent-blocked" => {
                    self.blocked_entered.notify_one();
                    self.release_blocked.notified().await;
                }
                "agent-independent" => self.independent_entered.notify_one(),
                _ => {}
            }
            Ok(())
        }

        async fn load_scope(
            &self,
            _scope: &ProviderLifecycleScope,
        ) -> Result<Vec<ScopedProviderLifecycleEvent>, ProviderLifecycleRepositoryError> {
            Ok(Vec::new())
        }
    }

    fn slot_id(value: &str) -> ProviderLifecycleSlotId {
        ProviderLifecycleSlotId::new(value).unwrap()
    }

    fn scope(session: &str) -> ProviderLifecycleScope {
        ProviderLifecycleScope::new(session).unwrap()
    }

    fn session_start(
        armed: &ArmedProviderLifecycle,
        provider_session_id: &str,
    ) -> ProviderLifecycleSignal {
        ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            armed.provider(),
            armed.scope().clone(),
            provider_session_id,
            Some("/provider/rollout.jsonl"),
        )
        .unwrap()
    }

    fn usecase() -> (
        ProviderLifecycleUsecase,
        Arc<RecordingEvents>,
        Arc<FakeCredentials>,
    ) {
        let events = Arc::new(RecordingEvents::default());
        let credentials = Arc::new(FakeCredentials::default());
        (
            ProviderLifecycleUsecase::new(credentials.clone(), events.clone()),
            events,
            credentials,
        )
    }

    #[tokio::test]
    async fn test_signal記録_commitをlock内で待ち返却時にlockを解放する() {
        // Given
        let (usecase, _, _) = usecase();
        let slot = slot_id("slot-commit");
        let armed = usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent"))
            .await
            .unwrap();
        let live = usecase.find_slot(&slot).unwrap().unwrap();
        for expected in [
            ProviderLifecycleIngressResult::Applied,
            ProviderLifecycleIngressResult::Duplicate,
        ] {
            // When
            let result = usecase
                .receive_with_commit(
                    &slot,
                    armed.capability(),
                    session_start(&armed, "provider"),
                    |events| {
                        assert_eq!(
                            events.is_empty(),
                            expected == ProviderLifecycleIngressResult::Duplicate
                        );
                        async {
                            assert!(live.try_lock().is_err());
                            tokio::task::yield_now().await;
                            assert!(live.try_lock().is_err());
                            Ok::<_, ProviderLifecycleUsecaseError>(String::from("committed"))
                        }
                    },
                )
                .await
                .unwrap();
            // Then
            assert_eq!(result, (expected, Some(String::from("committed"))));
            assert!(live.try_lock().is_ok());
        }
    }

    #[tokio::test]
    async fn test_signal記録_拒否時はcommitを呼ばず値を返さない() {
        // Given
        let (usecase, _, _) = usecase();
        let slot = slot_id("slot-rejected");
        let armed = usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent"))
            .await
            .unwrap();
        for target in [slot.clone(), slot_id("missing")] {
            // When
            let (result, value) = usecase
                .receive_with_commit(
                    &target,
                    "invalid-capability",
                    session_start(&armed, "provider"),
                    |_| std::future::ready(Err::<(), _>(ProviderLifecycleUsecaseError::Corrupt)),
                )
                .await
                .unwrap();
            // Then
            assert!(matches!(
                result,
                ProviderLifecycleIngressResult::Rejected(_)
            ));
            assert_eq!(value, None);
        }
    }

    #[tokio::test]
    async fn test_signal記録_commit失敗を返し再送で適用できる() {
        // Given
        let (usecase, _, _) = usecase();
        let slot = slot_id("slot-failure");
        let armed = usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent"))
            .await
            .unwrap();
        // When
        let result = usecase
            .receive_with_commit(
                &slot,
                armed.capability(),
                session_start(&armed, "provider"),
                |_| async { Err::<(), _>(ProviderLifecycleUsecaseError::StorageUnavailable) },
            )
            .await;
        // Then
        assert_eq!(
            result,
            Err(ProviderLifecycleUsecaseError::StorageUnavailable)
        );
        assert_eq!(
            usecase
                .receive(&slot, armed.capability(), session_start(&armed, "provider"))
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_session一覧のロック破損をcorruptで返す() {
        // Given
        let (usecase, _, _) = usecase();
        {
            assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = usecase.slots.lock().unwrap();
                std::panic::resume_unwind(Box::new("poison fixture"));
            }))
            .is_err());
        }
        // When
        let error = usecase
            .provider_sessions(ProviderKind::Codex)
            .await
            .unwrap_err();
        // Then
        assert_eq!(error, ProviderLifecycleUsecaseError::Corrupt);
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_永続化失敗時は直前bindingをcurrentに保つ() {
        let (usecase, events, _) = usecase();
        let slot = slot_id("slot-1");
        let previous = usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent-previous"))
            .await
            .unwrap();
        events.fail_with(ProviderLifecycleRepositoryError::StorageUnavailable);

        assert_eq!(
            usecase
                .arm(slot.clone(), ProviderKind::Codex, scope("agent-current"),)
                .await,
            Err(ProviderLifecycleUsecaseError::StorageUnavailable)
        );
        events.clear_failure();

        assert_eq!(
            usecase
                .receive(
                    &slot,
                    previous.capability(),
                    session_start(&previous, "provider-session-previous"),
                )
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        assert_eq!(events.batch_count(), 2);
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_同一slotの再起動が旧bindingを拒否する() {
        let (usecase, events, _) = usecase();
        let slot = slot_id("slot-1");
        let previous = usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent-previous"))
            .await
            .unwrap();
        usecase
            .arm(slot.clone(), ProviderKind::Codex, scope("agent-current"))
            .await
            .unwrap();

        assert_eq!(
            usecase
                .receive(
                    &slot,
                    previous.capability(),
                    session_start(&previous, "provider-session-previous"),
                )
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingExpired)
        );
        assert_eq!(events.batch_count(), 2);
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_異なるslotは互いのbindingを失効させない() {
        let (usecase, _, _) = usecase();
        let first_slot = slot_id("slot-1");
        let second_slot = slot_id("slot-2");
        let first = usecase
            .arm(first_slot.clone(), ProviderKind::Claude, scope("agent-1"))
            .await
            .unwrap();
        usecase
            .arm(second_slot, ProviderKind::Claude, scope("agent-2"))
            .await
            .unwrap();

        assert_eq!(
            usecase
                .receive(
                    &first_slot,
                    first.capability(),
                    session_start(&first, "provider-session-1"),
                )
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_一方のslot永続化中も別slotを処理する() {
        // Given
        let events = Arc::new(ConcurrentEvents::new());
        let usecase =
            ProviderLifecycleUsecase::new(Arc::new(FakeCredentials::default()), events.clone());
        let blocked = usecase.arm(
            slot_id("slot-blocked"),
            ProviderKind::Claude,
            scope("agent-blocked"),
        );
        tokio::pin!(blocked);
        assert!(futures_util::poll!(&mut blocked).is_pending());
        assert!(futures_util::poll!(std::pin::pin!(events.blocked_entered.notified())).is_ready());

        // When
        let independent = usecase.arm(
            slot_id("slot-independent"),
            ProviderKind::Codex,
            scope("agent-independent"),
        );
        tokio::pin!(independent);
        // Then
        assert!(matches!(
            futures_util::poll!(&mut independent),
            std::task::Poll::Ready(Ok(_))
        ));
        assert!(
            futures_util::poll!(std::pin::pin!(events.independent_entered.notified())).is_ready()
        );
        events.release_blocked.notify_one();
        blocked.await.unwrap();
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_明示releaseでlive_slotを除去する() {
        let (usecase, _, _) = usecase();
        let slot = slot_id("slot-1");
        let armed = usecase
            .arm(slot.clone(), ProviderKind::Claude, scope("agent-1"))
            .await
            .unwrap();
        assert_eq!(usecase.live_slot_count().unwrap(), 1);

        assert_eq!(
            usecase.release(&slot, armed.binding_id()).await.unwrap(),
            ProviderLifecycleIngressResult::Applied
        );
        assert_eq!(usecase.live_slot_count().unwrap(), 0);
        assert_eq!(
            usecase
                .receive(
                    &slot,
                    armed.capability(),
                    session_start(&armed, "provider-session-1"),
                )
                .await
                .unwrap(),
            ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingNotActive)
        );
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_agent_session終了でscopeのbindingを全て失効する() {
        let (usecase, _, _) = usecase();
        let target_scope = scope("agent-1");
        let first = usecase
            .arm(
                slot_id("slot-1"),
                ProviderKind::Claude,
                target_scope.clone(),
            )
            .await
            .unwrap();
        let second = usecase
            .arm(
                slot_id("slot-2"),
                ProviderKind::Claude,
                target_scope.clone(),
            )
            .await
            .unwrap();
        usecase
            .arm(
                slot_id("slot-other"),
                ProviderKind::Codex,
                scope("agent-other"),
            )
            .await
            .unwrap();

        assert_eq!(usecase.release_scope(&target_scope).await.unwrap(), 2);
        assert_eq!(usecase.live_slot_count().unwrap(), 1);
        for armed in [first, second] {
            assert_eq!(
                usecase
                    .receive(
                        armed.slot_id(),
                        armed.capability(),
                        session_start(&armed, "provider-session-1"),
                    )
                    .await
                    .unwrap(),
                ProviderLifecycleIngressResult::Rejected(
                    ProviderLifecycleRejection::BindingNotActive
                )
            );
        }
    }

    #[tokio::test]
    async fn test_providerライフサイクルusecase_再起動後もscopeのbindingを失効する() {
        let events = Arc::new(RecordingEvents::default());
        let credentials = Arc::new(FakeCredentials::default());
        let before_restart = ProviderLifecycleUsecase::new(credentials.clone(), events.clone());
        let target_scope = scope("agent-restarted");
        before_restart
            .arm(
                slot_id("slot-before-restart"),
                ProviderKind::Codex,
                target_scope.clone(),
            )
            .await
            .unwrap();

        let after_restart = ProviderLifecycleUsecase::new(credentials, events.clone());
        assert_eq!(after_restart.release_scope(&target_scope).await.unwrap(), 1);

        let persisted = events.load_scope(&target_scope).await.unwrap();
        assert!(matches!(
            persisted.last().cloned().map(|event| event.into_parts().1),
            Some(ProviderLifecycleEvent::BindingExpired { .. })
        ));
        assert_eq!(after_restart.release_scope(&target_scope).await.unwrap(), 0);
    }

    #[test]
    fn test_providerライフサイクルusecase_repository_errorをusecase_errorへ変換する() {
        for (repository_error, expected) in [
            (
                ProviderLifecycleRepositoryError::InvalidInput,
                ProviderLifecycleUsecaseError::InvalidInput,
            ),
            (
                ProviderLifecycleRepositoryError::StorageUnavailable,
                ProviderLifecycleUsecaseError::StorageUnavailable,
            ),
            (
                ProviderLifecycleRepositoryError::Corrupt,
                ProviderLifecycleUsecaseError::Corrupt,
            ),
        ] {
            assert_eq!(
                ProviderLifecycleUsecaseError::from(repository_error),
                expected
            );
        }
    }
}
