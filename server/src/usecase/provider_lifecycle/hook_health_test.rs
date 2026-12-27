mod error_tests {
    use super::super::*;

    struct FailingHealthRepository {
        failure: ProviderHookHealthRepositoryError,
        loads: std::sync::atomic::AtomicUsize,
        saves: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl ProviderHookHealthRepository for FailingHealthRepository {
        async fn load(
            &self,
            provider: ProviderKind,
        ) -> Result<
            crate::domain::provider_lifecycle::VersionedProviderHookHealth,
            ProviderHookHealthRepositoryError,
        > {
            self.loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut health = crate::domain::provider_lifecycle::ProviderHookHealth::new(provider);
            health.observe_launch("existing");
            health.take_uncommitted_events();
            Ok(crate::domain::provider_lifecycle::VersionedProviderHookHealth::restored(health, 1))
        }

        async fn save(
            &self,
            _: crate::domain::provider_lifecycle::VersionedProviderHookHealth,
            _: &str,
        ) -> Result<
            crate::domain::provider_lifecycle::VersionedProviderHookHealth,
            ProviderHookHealthRepositoryError,
        > {
            self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(self.failure.clone())
        }
    }

    #[tokio::test]
    async fn test_hookの状態記録_競合を保持し一時的な失敗だけ最大4回試す() {
        // Given / When
        let error = map_error(ProviderHookHealthRepositoryError::Conflict);
        // Then
        assert_eq!(error, ProviderHookHealthUsecaseError::Conflict);
        // Given
        for failure in [
            ProviderHookHealthRepositoryError::Conflict,
            ProviderHookHealthRepositoryError::Store(
                (crate::domain::local_event::CommitBatchError::TreeHeadConflict).into(),
            ),
            ProviderHookHealthRepositoryError::StorageUnavailable,
            ProviderHookHealthRepositoryError::Store(
                (crate::domain::local_event::CommitBatchError::QueueBusy).into(),
            ),
            ProviderHookHealthRepositoryError::Store(
                (crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "failure".into(),
                })
                .into(),
            ),
            ProviderHookHealthRepositoryError::Store(
                (crate::domain::local_event::CommitBatchError::PayloadConflict).into(),
            ),
            ProviderHookHealthRepositoryError::Store(
                (crate::domain::local_event::CommitBatchError::Corrupt {
                    correlation_id: "id".into(),
                })
                .into(),
            ),
        ] {
            for operation in 0..3 {
                let repository = Arc::new(FailingHealthRepository {
                    failure: failure.clone(),
                    loads: Default::default(),
                    saves: Default::default(),
                });
                let usecase = ProviderHookHealthUsecase::new(repository.clone());
                // When
                let result = match operation {
                    0 => {
                        usecase
                            .record_launch_with_warning(
                                ProviderKind::Codex,
                                "next",
                                Some(ProviderLifecycleUnavailableReason::LocalApiUnavailable),
                                "request",
                            )
                            .await
                    }
                    1 => {
                        usecase
                            .record_unavailable(
                                ProviderKind::Codex,
                                "existing",
                                ProviderLifecycleUnavailableReason::LocalApiUnavailable,
                                "request",
                            )
                            .await
                    }
                    _ => {
                        usecase
                            .record_session_started(ProviderKind::Codex, "existing", "request")
                            .await
                    }
                };
                // Then
                let attempts = if matches!(
                    &failure,
                    ProviderHookHealthRepositoryError::StorageUnavailable
                        | ProviderHookHealthRepositoryError::Store(
                            crate::domain::failure::StorageFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Transient,
                                ..
                            }
                        )
                ) {
                    4
                } else {
                    1
                };
                let expected = match &failure {
                    ProviderHookHealthRepositoryError::Conflict => {
                        ProviderHookHealthUsecaseError::Conflict
                    }
                    ProviderHookHealthRepositoryError::StorageUnavailable => {
                        ProviderHookHealthUsecaseError::StorageUnavailable
                    }
                    ProviderHookHealthRepositoryError::Store(failure)
                        if failure.nature
                            == crate::domain::failure::TechnicalFailureNature::Transient =>
                    {
                        ProviderHookHealthUsecaseError::StorageUnavailable
                    }
                    ProviderHookHealthRepositoryError::Store(failure) => {
                        ProviderHookHealthUsecaseError::Store(failure.clone())
                    }
                    error => panic!("unexpected test input: {error:?}"),
                };
                assert_eq!(result.unwrap_err(), expected);
                assert_eq!(
                    repository.saves.load(std::sync::atomic::Ordering::SeqCst),
                    attempts
                );
                assert_eq!(
                    repository.loads.load(std::sync::atomic::Ordering::SeqCst),
                    attempts
                );
            }
        }
    }
}

mod warnings {
    use super::super::*;
    use crate::usecase::provider_lifecycle::test_helpers::MemoryHookHealth;

    #[tokio::test]
    async fn test_provider_hook_health_usecase_異常を警告し後続session_startで解除する() {
        // Given
        let repository = Arc::new(MemoryHookHealth::default());
        let usecase = ProviderHookHealthUsecase::new(repository);

        usecase
            .record_launch(ProviderKind::Codex, "launch-1", "launch-request-1")
            .await
            .unwrap();
        // When
        usecase
            .record_unavailable(
                ProviderKind::Codex,
                "launch-1",
                ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed,
                "warning-request-1",
            )
            .await
            .unwrap();
        // Then
        assert_eq!(
            usecase.warnings().await.unwrap(),
            vec![ProviderHookHealthWarning {
                provider: ProviderKind::Codex,
                launch_id: "launch-1".to_string(),
                reason: ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed,
            }]
        );

        usecase
            .record_launch(ProviderKind::Codex, "launch-2", "launch-request-2")
            .await
            .unwrap();
        usecase
            .record_session_started(ProviderKind::Codex, "launch-2", "clear-request-1")
            .await
            .unwrap();
        assert!(usecase.warnings().await.unwrap().is_empty());
    }

    struct FixedHookDeliveryFailures {
        observations:
            Vec<Result<ProviderHookHealthFailureObservation, ProviderHookHealthFailureQueryError>>,
    }

    #[async_trait::async_trait]
    impl ProviderHookHealthFailureQuery for FixedHookDeliveryFailures {
        async fn list(
            &self,
            _limit: usize,
        ) -> Result<
            Vec<Result<ProviderHookHealthFailureObservation, ProviderHookHealthFailureQueryError>>,
            ProviderHookHealthFailureQueryError,
        > {
            Ok(self.observations.clone())
        }
    }

    #[tokio::test]
    async fn test_provider_hook_health_read_local_api配送失敗を最新launchの警告へ反映する() {
        // Given
        let repository = Arc::new(MemoryHookHealth::default());
        let health = Arc::new(ProviderHookHealthUsecase::new(repository));
        health
            .record_launch(
                ProviderKind::Claude,
                "launch-latest",
                "launch-latest-request",
            )
            .await
            .unwrap();
        let read = ProviderHookHealthReadUsecase::new(
            health,
            Arc::new(FixedHookDeliveryFailures {
                observations: vec![
                    Ok(ProviderHookHealthFailureObservation {
                        provider: ProviderKind::Claude,
                        launch_id: "launch-old".to_string(),
                        reason: ProviderLifecycleUnavailableReason::LocalApiUnavailable,
                    }),
                    Ok(ProviderHookHealthFailureObservation {
                        provider: ProviderKind::Claude,
                        launch_id: "launch-latest".to_string(),
                        reason: ProviderLifecycleUnavailableReason::LocalApiUnavailable,
                    }),
                ],
            }),
        );

        // When
        let result = read.warnings().await.unwrap();
        // Then
        assert_eq!(
            result.warnings,
            vec![ProviderHookHealthWarning {
                provider: ProviderKind::Claude,
                launch_id: "launch-latest".to_string(),
                reason: ProviderLifecycleUnavailableReason::LocalApiUnavailable,
            }]
        );
    }

    #[tokio::test]
    async fn test_provider警告_正常session_start後の同一launch欠落報告を無視する() {
        // Given
        let repository = Arc::new(MemoryHookHealth::default());
        let health = ProviderHookHealthUsecase::new(repository);
        health
            .record_launch(ProviderKind::Claude, "launch-1", "launch-1-request")
            .await
            .unwrap();

        // When
        health
            .record_unavailable(
                ProviderKind::Claude,
                "launch-1",
                ProviderLifecycleUnavailableReason::SessionStartDeadlineExceeded,
                "missing-1-request",
            )
            .await
            .unwrap();
        let before = health.warnings().await.unwrap();

        health
            .record_session_started(ProviderKind::Claude, "launch-1", "session-started-request")
            .await
            .unwrap();
        health
            .record_unavailable(
                ProviderKind::Claude,
                "launch-1",
                ProviderLifecycleUnavailableReason::SessionStartDeadlineExceeded,
                "missing-after-success-request",
            )
            .await
            .unwrap();
        let after = health.warnings().await.unwrap();
        // Then
        assert_eq!(before.len(), 1);
        assert!(after.is_empty());
    }

    #[tokio::test]
    async fn test_provider警告読取_正常な警告と記録ごとの失敗を一緒に返す() {
        // Given
        let health = Arc::new(ProviderHookHealthUsecase::new(Arc::new(
            MemoryHookHealth::default(),
        )));
        health
            .record_launch(ProviderKind::Claude, "launch", "launch-request")
            .await
            .unwrap();
        let read = ProviderHookHealthReadUsecase::new(
            health,
            Arc::new(FixedHookDeliveryFailures {
                observations: vec![
                    Err(ProviderHookHealthFailureQueryError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    )),
                    Ok(ProviderHookHealthFailureObservation {
                        provider: ProviderKind::Claude,
                        launch_id: "launch".into(),
                        reason: ProviderLifecycleUnavailableReason::LocalApiUnavailable,
                    }),
                    Err(ProviderHookHealthFailureQueryError::Corrupt),
                ],
            }),
        );
        // When
        let result = read.warnings().await.unwrap();
        // Then
        assert_eq!(
            result.warnings,
            vec![ProviderHookHealthWarning {
                provider: ProviderKind::Claude,
                launch_id: "launch".into(),
                reason: ProviderLifecycleUnavailableReason::LocalApiUnavailable
            }]
        );
        assert_eq!(
            result.failures,
            vec![
                ProviderHookHealthFailureQueryError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into()
                    }
                ),
                ProviderHookHealthFailureQueryError::Corrupt
            ]
        );
    }
}
