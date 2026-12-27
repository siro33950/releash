use super::*;
use crate::adaptor::presenter::connect::ConnectFailure;
use crate::adaptor::presenter::error::AppError;
use connectrpc::ErrorCode;

#[test]
fn test_失敗分類を単一の対応表でconnectへ変換する() {
    // Given
    for kind in [
        ErrorCode::Unavailable,
        ErrorCode::Aborted,
        ErrorCode::FailedPrecondition,
        ErrorCode::DeadlineExceeded,
        ErrorCode::DataLoss,
        ErrorCode::Internal,
        ErrorCode::InvalidArgument,
        ErrorCode::NotFound,
        ErrorCode::AlreadyExists,
        ErrorCode::PermissionDenied,
        ErrorCode::ResourceExhausted,
        ErrorCode::Unimplemented,
        ErrorCode::Canceled,
        ErrorCode::Unknown,
        ErrorCode::OutOfRange,
        ErrorCode::Unauthenticated,
    ] {
        let error = AppError::new("failure").with_status(kind);
        let coded = AppError::coded("SAME_CODE", "failure", kind);
        // When
        let classified = classified_error(error.clone());
        let command = command_error(error.into());
        let with_code = command_error(coded.clone().into());
        // Then
        assert_eq!(classified.code, kind);
        assert_eq!(coded.connect_code(), kind);
        assert_eq!(with_code.code, kind);
        assert_eq!(command.code, kind);
        assert_eq!(command.details.len(), 1);
    }
}

#[test]
fn test_技術的な失敗_自身の性質だけから転送コードを決める() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature as N};
    use connectrpc::ErrorCode as C;
    // Given
    for (nature, code) in [
        (N::Transient, C::Unavailable),
        (N::TimedOut, C::DeadlineExceeded),
        (N::Cancelled, C::Canceled),
        (N::Other, C::Internal),
    ] {
        // When
        let error = classified_error(TechnicalFailure {
            nature,
            message: "failure".into(),
        });
        // Then
        assert_eq!(error.code, code);
        assert_eq!(error.message.as_deref(), Some("failure"));
    }
}

#[test]
fn test_作業手順の失敗_storeに包んでも転送コードを保持する() {
    use crate::domain::failure::{StorageFailure, TechnicalFailure, TechnicalFailureNature};
    use crate::domain::workflow::WorkflowError;
    use crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError;

    // Given
    for (error, expected) in [
        (
            WorkflowError::Technical(
                TechnicalFailure {
                    nature: TechnicalFailureNature::TimedOut,
                    message: "expired".into(),
                }
                .into(),
            ),
            ErrorCode::DeadlineExceeded,
        ),
        (
            WorkflowError::Technical(
                TechnicalFailure {
                    nature: TechnicalFailureNature::Cancelled,
                    message: "cancelled".into(),
                }
                .into(),
            ),
            ErrorCode::Canceled,
        ),
        (WorkflowError::technical("internal"), ErrorCode::Internal),
        (
            WorkflowError::Editor(crate::domain::external_editor::EditorError::Launch(
                "launch".into(),
            )),
            ErrorCode::FailedPrecondition,
        ),
        (
            WorkflowError::Technical(
                crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                    StorageFailure::from(crate::domain::local_event::CommitBatchError::QueueBusy),
                ),
            ),
            ErrorCode::Unavailable,
        ),
        (
            WorkflowError::Technical(
                crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                    StorageFailure::from(TechnicalFailure {
                        nature: TechnicalFailureNature::TimedOut,
                        message: "expired".into(),
                    }),
                ),
            ),
            ErrorCode::DeadlineExceeded,
        ),
        (
            WorkflowError::Technical(
                crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                    StorageFailure::from(
                        crate::domain::local_event::CommitBatchError::PayloadConflict,
                    ),
                ),
            ),
            ErrorCode::FailedPrecondition,
        ),
    ] {
        // When
        let failure = StorageFailure::from(error);
        let failure_code = failure.connect_code();
        let usecase_code = ProviderLifecycleIngressUsecaseError::Store(failure).connect_code();
        // Then
        assert_eq!(failure_code, expected);
        assert_eq!(usecase_code, expected);
    }
}

#[test]
fn test_ワークフローの停止_期限切れと取消を通信コードに変換する() {
    use crate::common::operation_context::OperationStopped;
    // Given
    for (stopped, code) in [
        (OperationStopped::Expired, ErrorCode::DeadlineExceeded),
        (OperationStopped::Cancelled, ErrorCode::Canceled),
    ] {
        // When
        let error = crate::domain::workflow::WorkflowError::from(stopped);
        // Then
        assert_eq!(error.connect_code(), code);
        assert_eq!(
            error.connect_code(),
            crate::domain::failure::TechnicalFailure::from(stopped).connect_code()
        );
    }
}

#[test]
fn test_保存の失敗_事実の追記と照会と所有競合を通信コードに変換する() {
    use crate::adaptor::gateway::shared::storage_failure::workflow_storage_error;
    use crate::domain::failure::TechnicalFailure;
    use crate::domain::local_event::{CommitBatchError, LocalEventQueryError};
    use crate::domain::workflow::WorkflowError;

    // Given
    let cases = [
        (
            workflow_storage_error(
                CommitBatchError::Corrupt {
                    correlation_id: "id".into(),
                },
                "node append failed",
            ),
            ErrorCode::DataLoss,
        ),
        (
            workflow_storage_error(CommitBatchError::AppendOutcomeUnknown, "node append failed"),
            ErrorCode::Aborted,
        ),
        (
            workflow_storage_error(CommitBatchError::QueueBusy, "node append failed"),
            ErrorCode::Unavailable,
        ),
        (
            workflow_storage_error(
                TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "timeout".into(),
                },
                "node append failed",
            ),
            ErrorCode::DeadlineExceeded,
        ),
        (
            workflow_storage_error(CommitBatchError::QueueBusy, "commit"),
            ErrorCode::Unavailable,
        ),
        (
            WorkflowError::from(CommitBatchError::TreeHeadConflict),
            ErrorCode::Aborted,
        ),
        (
            workflow_storage_error(LocalEventQueryError::QueryBusy, "query"),
            ErrorCode::Unavailable,
        ),
        (
            workflow_storage_error(
                TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "deadline".into(),
                },
                "archive",
            ),
            ErrorCode::DeadlineExceeded,
        ),
        (
            workflow_storage_error(
                WorkflowError::Editor(crate::domain::external_editor::EditorError::Launch(
                    "editor".into(),
                )),
                "editor",
            ),
            ErrorCode::FailedPrecondition,
        ),
        (
            WorkflowError::Technical(
                crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                    crate::domain::failure::StorageFailure::from(WorkflowError::Conflict(
                        "advanced".into(),
                    ))
                    .with_message("reconcile"),
                ),
            ),
            ErrorCode::Aborted,
        ),
    ];
    for (error, code) in cases {
        // When / Then
        assert_eq!(error.connect_code(), code);
        assert_eq!(classified_error(error).code, code);
    }
}

mod connect_mapping_tests {
    fn storage_cases<E>(
        wrap: fn(crate::domain::failure::StorageFailure) -> E,
    ) -> [(E, connectrpc::ErrorCode); 11] {
        use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
        use crate::domain::local_event::{CommitBatchError, LocalEventQueryError};
        use crate::domain::workflow::WorkflowError;
        use connectrpc::ErrorCode as F;
        [
            (wrap((CommitBatchError::QueueBusy).into()), F::Unavailable),
            (
                wrap((CommitBatchError::TreeHeadConflict).into()),
                F::Aborted,
            ),
            (
                wrap((CommitBatchError::PayloadConflict).into()),
                F::FailedPrecondition,
            ),
            (
                wrap((LocalEventQueryError::InvalidRequest).into()),
                F::InvalidArgument,
            ),
            (
                wrap(
                    (TechnicalFailure {
                        nature: TechnicalFailureNature::TimedOut,
                        message: "failure".into(),
                    })
                    .into(),
                ),
                F::DeadlineExceeded,
            ),
            (
                wrap((WorkflowError::NotFound("missing".into())).into()),
                F::NotFound,
            ),
            (
                wrap((WorkflowError::UnauthorizedApprovalTarget("denied".into())).into()),
                F::PermissionDenied,
            ),
            (
                wrap((CommitBatchError::CapacityExceeded).into()),
                F::ResourceExhausted,
            ),
            (
                wrap(
                    (TechnicalFailure {
                        nature: TechnicalFailureNature::Other,
                        message: "failure".into(),
                    })
                    .into(),
                ),
                F::Internal,
            ),
            (
                wrap(
                    (CommitBatchError::Corrupt {
                        correlation_id: "id".into(),
                    })
                    .into(),
                ),
                F::DataLoss,
            ),
            (
                wrap(
                    (TechnicalFailure {
                        nature: TechnicalFailureNature::Cancelled,
                        message: "failure".into(),
                    })
                    .into(),
                ),
                F::Canceled,
            ),
        ]
    }

    mod usecase_repository_state_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::repository_state::error::RepositoryStateError::ScanInvalidated,
                    F::Aborted,
                ),
                (
                    crate::usecase::repository_state::error::RepositoryStateError::Background {
                        kind: crate::usecase::failure::Failure::Technical(
                            crate::domain::failure::TechnicalFailureNature::Transient,
                        ),
                        message: "worker".into(),
                    },
                    F::Unavailable,
                ),
                (
                    crate::usecase::repository_state::error::RepositoryStateError::Background {
                        kind: crate::usecase::failure::Failure::Technical(
                            crate::domain::failure::TechnicalFailureNature::TimedOut,
                        ),
                        message: "deadline".into(),
                    },
                    F::DeadlineExceeded,
                ),
                (
                    crate::usecase::repository_state::error::RepositoryStateError::Watcher(
                        "watch".into(),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::repository_state::error::RepositoryStateError::Repository(
                        crate::usecase::repository_error::UsecaseError::Repository(
                            crate::domain::git::GitError::External("io".into()),
                        ),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::repository_state::error::RepositoryStateError::Code(
                        crate::usecase::code_error::CodeUsecaseError::Code(
                            crate::domain::code::CodeError::External("io".into()),
                        ),
                    ),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_provider_lifecycle_hook_health_error_test {
        #[test]
        fn test_失敗分類_usecase_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::provider_lifecycle::ProviderHookHealthUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (ProviderHookHealthUsecaseError::Conflict, F::Aborted),
                (
                    ProviderHookHealthUsecaseError::InvalidInput,
                    F::InvalidArgument,
                ),
                (
                    ProviderHookHealthUsecaseError::StorageUnavailable,
                    F::Unavailable,
                ),
                (ProviderHookHealthUsecaseError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(ProviderHookHealthUsecaseError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_provider_lifecycle_hook_health_error_test_2 {
        #[test]
        fn test_失敗分類_query_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
            (
                crate::usecase::provider_lifecycle::ProviderHookHealthFailureQueryError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
                F::Unavailable,
            ),
            (
                crate::usecase::provider_lifecycle::ProviderHookHealthFailureQueryError::Corrupt,
                F::DataLoss,
            ),
        ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_provider_lifecycle_provider_lifecycle_ingress_test {
        #[test]
        fn test_失敗分類_usecase_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
        (
            ProviderLifecycleIngressUsecaseError::Store(
                crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id: "owner".into() }.into(),
            ),
            F::FailedPrecondition,
        ),
        (
            ProviderLifecycleIngressUsecaseError::InvalidInput,
            F::InvalidArgument,
        ),
        (ProviderLifecycleIngressUsecaseError::Conflict, F::Aborted),
        (
            ProviderLifecycleIngressUsecaseError::StorageUnavailable,
            F::Unavailable,
        ),
        (ProviderLifecycleIngressUsecaseError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases.into_iter().chain(super::storage_cases(
                ProviderLifecycleIngressUsecaseError::Store,
            )) {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
                assert_eq!(error.connect_code().http_status(), expected.http_status());
            }
        }
    }

    mod usecase_provider_lifecycle_provider_lifecycle_usecase_test {
        #[test]
        fn test_失敗分類_usecase_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::provider_lifecycle::ProviderLifecycleUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    ProviderLifecycleUsecaseError::InvalidInput,
                    F::InvalidArgument,
                ),
                (
                    ProviderLifecycleUsecaseError::StorageUnavailable,
                    F::Unavailable,
                ),
                (ProviderLifecycleUsecaseError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(ProviderLifecycleUsecaseError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_notion_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::notion::error::NotionUsecaseError::ConfigNotFound,
                    F::FailedPrecondition,
                ),
                (
                    crate::usecase::notion::error::NotionUsecaseError::AppConfig(
                        crate::domain::app_config::AppConfigError::InvalidInput("input".into()),
                    ),
                    F::InvalidArgument,
                ),
                (
                    crate::usecase::notion::error::NotionUsecaseError::AppConfig(
                        crate::domain::app_config::AppConfigError::Technical(
                            crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Other,
                                message: "io".into(),
                            },
                        ),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::notion::error::NotionUsecaseError::Notion(
                        crate::domain::notion::NotionError::RequestFailed("network".into()),
                    ),
                    F::Unavailable,
                ),
                (
                    crate::usecase::notion::error::NotionUsecaseError::Notion(
                        crate::domain::notion::NotionError::ApiError("api".into()),
                    ),
                    F::FailedPrecondition,
                ),
                (
                    crate::usecase::notion::error::NotionUsecaseError::Notion(
                        crate::domain::notion::NotionError::ParseError("parse".into()),
                    ),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_app_config_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::app_config::error::UsecaseError::InvalidInput("input".into()),
                    F::InvalidArgument,
                ),
                (
                    crate::usecase::app_config::error::UsecaseError::AppConfig(
                        crate::domain::app_config::AppConfigError::InvalidInput("input".into()),
                    ),
                    F::InvalidArgument,
                ),
                (
                    crate::usecase::app_config::error::UsecaseError::AppConfig(
                        crate::domain::app_config::AppConfigError::Technical(
                            crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Other,
                                message: "io".into(),
                            },
                        ),
                    ),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_initial_instruction_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionInitialInstructionError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    AgentSessionInitialInstructionError::InvalidInput,
                    F::InvalidArgument,
                ),
                (AgentSessionInitialInstructionError::NotFound, F::NotFound),
                (
                    AgentSessionInitialInstructionError::Conflict(
                        (crate::domain::local_event::CommitBatchError::TreeHeadConflict).into(),
                    ),
                    F::Aborted,
                ),
                (
                    AgentSessionInitialInstructionError::StorageUnavailable,
                    F::Unavailable,
                ),
                (AgentSessionInitialInstructionError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases.into_iter().chain(super::storage_cases(
                AgentSessionInitialInstructionError::Store,
            )) {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (AgentSessionUsecaseError::NotFound, F::NotFound),
                (
                    AgentSessionUsecaseError::InvalidOperation,
                    F::FailedPrecondition,
                ),
                (AgentSessionUsecaseError::Conflict, F::Aborted),
                (
                    AgentSessionUsecaseError::ProviderSessionAlreadyOwned {
                        agent_session_id: "session".into(),
                    },
                    F::FailedPrecondition,
                ),
                (AgentSessionUsecaseError::Unavailable, F::Unavailable),
                (AgentSessionUsecaseError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionUsecaseError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_lifecycle_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionLifecycleUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (AgentSessionLifecycleUsecaseError::NotFound, F::NotFound),
                (
                    AgentSessionLifecycleUsecaseError::InvalidOperation,
                    F::FailedPrecondition,
                ),
                (
                    AgentSessionLifecycleUsecaseError::Conflict(
                        (crate::domain::local_event::CommitBatchError::TreeHeadConflict).into(),
                    ),
                    F::Aborted,
                ),
                (
                    AgentSessionLifecycleUsecaseError::StorageUnavailable,
                    F::Unavailable,
                ),
                (
                    AgentSessionLifecycleUsecaseError::Launch(
                        crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                            crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Transient,
                                message: "unavailable".into(),
                            },
                        ),
                    ),
                    F::Unavailable,
                ),
                (
                    AgentSessionLifecycleUsecaseError::Terminal(
                        crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                            crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Transient,
                                message: "unavailable".into(),
                            },
                        ),
                    ),
                    F::Unavailable,
                ),
                (AgentSessionLifecycleUsecaseError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases.into_iter().chain(super::storage_cases(
                AgentSessionLifecycleUsecaseError::Store,
            )) {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_query_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionQueryError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (AgentSessionQueryError::InvalidRequest, F::InvalidArgument),
                (AgentSessionQueryError::Unavailable, F::Unavailable),
                (AgentSessionQueryError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionQueryError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_rename_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionRenameError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (AgentSessionRenameError::NotFound, F::NotFound),
                (
                    AgentSessionRenameError::InvalidOperation,
                    F::FailedPrecondition,
                ),
                (AgentSessionRenameError::Conflict, F::Aborted),
                (
                    AgentSessionRenameError::ProviderSessionAlreadyOwned,
                    F::FailedPrecondition,
                ),
                (AgentSessionRenameError::Unavailable, F::Unavailable),
                (AgentSessionRenameError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionRenameError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_read_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionReadUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
            (
                AgentSessionReadUsecaseError::InvalidRequest,
                F::InvalidArgument,
            ),
            (
                AgentSessionReadUsecaseError::StorageUnavailable,
                F::Unavailable,
            ),
            (
                AgentSessionReadUsecaseError::Lifecycle(crate::usecase::agent_session::AgentSessionLifecycleUsecaseError::Terminal(crate::domain::agent_session::ProviderAgentTerminalGatewayError::InvalidOperation("exited".into()))),
                F::FailedPrecondition,
            ),
            (
                AgentSessionReadUsecaseError::Corrupt,
                F::DataLoss,
            ),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionReadUsecaseError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_launch_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionLaunchUsecaseError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
            (
                AgentSessionLaunchUsecaseError::ProviderUnavailable,
                F::FailedPrecondition,
            ),
            (
                AgentSessionLaunchUsecaseError::InvalidInput,
                F::InvalidArgument,
            ),
            (
                AgentSessionLaunchUsecaseError::Conflict(
                    (crate::domain::local_event::CommitBatchError::TreeHeadConflict).into(),
                ),
                F::Aborted,
            ),
            (
                AgentSessionLaunchUsecaseError::StorageUnavailable,
                F::Unavailable,
            ),
            (
                AgentSessionLaunchUsecaseError::Launch(
                    crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                ),
                F::Unavailable,
            ),
            (
                AgentSessionLaunchUsecaseError::Terminal(
                    crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                ),
                F::Unavailable,
            ),
            (
                AgentSessionLaunchUsecaseError::Corrupt,
                F::DataLoss,
            ),
            (
                AgentSessionLaunchUsecaseError::Terminal(
                    crate::domain::agent_session::ProviderAgentTerminalGatewayError::OwnerConflict,
                ),
                F::FailedPrecondition,
            ),
            (
                AgentSessionLaunchUsecaseError::Terminal(
                    crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "pty".into(),
                        },
                    ),
                ),
                F::Internal,
            ),
            (
                AgentSessionLaunchUsecaseError::Terminal(
                    crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "spawn".into(),
                        },
                    ),
                ),
                F::Internal,
            ),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionLaunchUsecaseError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_agent_session_agent_session_history_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use crate::usecase::agent_session::AgentSessionHistoryQueryError;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    AgentSessionHistoryQueryError::InvalidRequest,
                    F::InvalidArgument,
                ),
                (
                    AgentSessionHistoryQueryError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                    F::Unavailable,
                ),
                (AgentSessionHistoryQueryError::Corrupt, F::DataLoss),
            ];
            for (error, expected) in cases
                .into_iter()
                .chain(super::storage_cases(AgentSessionHistoryQueryError::Store))
            {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_terminal_surface_error_test {
        #[test]
        fn test_端末操作の失敗_技術障害と所有競合と接続失効を区別する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::terminal_surface::error::UsecaseError::StaleAttachment,
                    F::FailedPrecondition,
                ),
                (
                    crate::usecase::terminal_surface::error::UsecaseError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "io".into(),
                        },
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::terminal_surface::error::UsecaseError::OwnerConflict,
                    F::FailedPrecondition,
                ),
                (
                    crate::usecase::terminal_surface::error::UsecaseError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "pty".into(),
                        },
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::terminal_surface::error::UsecaseError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "spawn".into(),
                        },
                    ),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_code_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::code_error::CodeUsecaseError::Code(
                        crate::domain::code::CodeError::External("io".into()),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::code_error::CodeUsecaseError::Code(
                        crate::domain::code::CodeError::Rule("state".into()),
                    ),
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_repository_error_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::repository_error::UsecaseError::Repository(
                        crate::domain::git::GitError::External("io".into()),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::repository_error::UsecaseError::Repository(
                        crate::domain::git::GitError::Rule("state".into()),
                    ),
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod usecase_watcher_test {
        #[test]
        fn test_失敗分類_全変種と委譲した理由を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::watcher::UsecaseError::Repository(
                        crate::usecase::repository_state::RepositoryStateError::Watcher(
                            "io".into(),
                        ),
                    ),
                    F::Internal,
                ),
                (
                    crate::usecase::watcher::UsecaseError::File("io".into()),
                    F::Internal,
                ),
                (
                    crate::usecase::watcher::UsecaseError::RepositoryUnavailable,
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_state_subscription_subscriptions_test {
        #[test]
        fn test_失敗分類_subscription_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::usecase::state_subscription::SubscriptionError::InvalidId,
                    F::InvalidArgument,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::AlreadyExists,
                    F::AlreadyExists,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::StreamEnded,
                    F::NotFound,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::UnknownTarget,
                    F::NotFound,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::VersionExhausted,
                    F::Internal,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::EncodingFailed,
                    F::Internal,
                ),
                (
                    crate::usecase::state_subscription::SubscriptionError::SnapshotRequired,
                    F::NotFound,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_provider_lifecycle_repository_test {
        #[test]
        fn test_失敗分類_provider_lifecycle_repository_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
        (
            crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::InvalidInput,
            F::InvalidArgument,
        ),
        (
            crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::StorageUnavailable,
            F::Unavailable,
        ),
        (crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::Corrupt, F::DataLoss),
        (
            crate::domain::provider_lifecycle::ProviderLifecycleRepositoryError::Store(
                (crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "failure".into(),
                })
                .into(),
            ),
            F::DeadlineExceeded,
        ),
    ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_provider_lifecycle_repository_test_2 {
        #[test]
        fn test_失敗分類_provider_hook_health_repository_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
        (
            crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError::InvalidInput,
            F::InvalidArgument,
        ),
        (crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError::Conflict, F::Aborted),
        (
            crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError::StorageUnavailable,
            F::Unavailable,
        ),
        (crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError::Corrupt, F::DataLoss),
        (
            crate::domain::provider_lifecycle::ProviderHookHealthRepositoryError::Store(
                (crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "failure".into(),
                })
                .into(),
            ),
            F::DeadlineExceeded,
        ),
    ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_workflow_error_test {
        #[test]
        fn test_ワークフローの失敗_診断と状態と権限と保存失敗を区別する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::workflow::WorkflowError::Diagnostics(Vec::new()),
                    F::InvalidArgument,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::technical("reason"),
                    F::Internal,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Editor(
                        crate::domain::external_editor::EditorError::Launch("launch".into()),
                    ),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Editor(
                        crate::domain::external_editor::EditorError::InvalidInput("input".into()),
                    ),
                    F::InvalidArgument,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Editor(
                        crate::domain::external_editor::EditorError::Settings(
                            crate::domain::app_config::AppConfigError::Technical(
                                crate::domain::failure::TechnicalFailure {
                                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                                    message: "settings".into(),
                                },
                            ),
                        ),
                    ),
                    F::Internal,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::CorruptStoredState(
                        "reason".into(),
                    ),
                    F::DataLoss,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::IncompatibleStoredEvent(
                        "reason".into(),
                    ),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::InvalidState("reason".into()),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::NoNodes,
                    F::InvalidArgument,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Validation("reason".into()),
                    F::InvalidArgument,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Conflict("reason".into()),
                    F::Aborted,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::NotFound("reason".into()),
                    F::NotFound,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::UnauthorizedApprovalTarget(
                        "reason".into(),
                    ),
                    F::PermissionDenied,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Technical(
                        crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                            (crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                                message: "failure".into(),
                            })
                            .into(),
                        ),
                    ),
                    F::DeadlineExceeded,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Technical(
                        crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                            crate::domain::failure::StorageFailure::from(
                                crate::domain::local_event::CommitBatchError::QueueBusy,
                            )
                            .with_message("busy"),
                        ),
                    ),
                    F::Unavailable,
                ),
                (
                    crate::domain::workflow::error::WorkflowError::Technical(
                        crate::domain::workflow::error::WorkflowTechnicalFailure::Store(
                            crate::domain::failure::StorageFailure::from(
                                crate::domain::local_event::CommitBatchError::PayloadConflict,
                            )
                            .with_message("repair"),
                        ),
                    ),
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_notion_error_test {
        #[test]
        fn test_失敗分類_notion_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::notion::error::NotionError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "Operation deadline exceeded".into(),
                        },
                    ),
                    F::DeadlineExceeded,
                ),
                (
                    crate::domain::notion::error::NotionError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
                            message: "Operation cancelled".into(),
                        },
                    ),
                    F::Canceled,
                ),
                (
                    crate::domain::notion::error::NotionError::RequestFailed("network".into()),
                    F::Unavailable,
                ),
                (
                    crate::domain::notion::error::NotionError::ApiError("api".into()),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::notion::error::NotionError::ParseError("json".into()),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_local_event_batch_test {
        #[test]
        fn test_事実追記_競合と結果不明と混雑と期限切れを含む各理由を通信分類に変換する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
            (
                crate::domain::local_event::batch::CommitBatchError::PayloadConflict,
                F::FailedPrecondition,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::TreeHeadConflict,
                F::Aborted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::AppendOutcomeUnknown,
                F::Aborted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::QueueBusy,
                F::Unavailable,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::StreamHeadConflict {
                    current: crate::domain::local_event::StreamVersion::new(1).unwrap(),
                },
                F::Aborted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::OutcomeUnknown {
                    identity: crate::domain::local_event::CommitIdentity::parse("commit").unwrap(),
                },
                F::Aborted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::CapacityExceeded,
                F::ResourceExhausted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::SequenceExhausted,
                F::ResourceExhausted,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::Corrupt {
                    correlation_id: "id".into(),
                },
                F::DataLoss,
            ),
            (
                crate::domain::local_event::batch::CommitBatchError::StorageUnavailable {
                    failure: crate::domain::local_event::SafeOperationFailure::new(
                        crate::domain::local_event::SessionOperationFailureKind::StorageUnavailable,
                        crate::domain::failure::TechnicalFailureNature::TimedOut,
                        "busy",
                        "id",
                    ),
                },
                F::DeadlineExceeded,
            ),
            (
                crate::domain::local_event::CommitBatchError::StorageUnavailable {
                    failure: crate::domain::local_event::SafeOperationFailure::new(
                        crate::domain::local_event::SessionOperationFailureKind::StorageUnavailable,
                        crate::domain::failure::TechnicalFailureNature::TimedOut,
                        "expired",
                        "test",
                    ),
                },
                F::DeadlineExceeded,
            ),
        ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_local_event_query_test {
        #[test]
        fn test_失敗分類_local_event_query_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
            (
                crate::domain::local_event::query::LocalEventQueryError::InvalidRequest,
                F::InvalidArgument,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::QueryBusy,
                F::Unavailable,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                        message: "deadline exceeded".into(),
                    },
                ),
                F::DeadlineExceeded,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::ResponseTooLarge,
                F::ResourceExhausted,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::IncompatibleStoredEvent {
                    correlation_id: "id".into(),
                },
                F::FailedPrecondition,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::Corrupt {
                    correlation_id: "id".into(),
                },
                F::DataLoss,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::Internal {
                    correlation_id: "id".into(),
                },
                F::Internal,
            ),
            (
                crate::domain::local_event::query::LocalEventQueryError::StorageUnavailable {
                    failure: crate::domain::local_event::SafeOperationFailure::new(
                        crate::domain::local_event::SessionOperationFailureKind::StorageUnavailable,
                        crate::domain::failure::TechnicalFailureNature::TimedOut,
                        "busy",
                        "id",
                    ),
                },
                F::DeadlineExceeded,
            ),
        ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_external_editor_gateway_test {
        #[test]
        fn test_失敗分類_editor_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::external_editor::gateway::EditorError::InvalidInput(
                        "input".into(),
                    ),
                    F::InvalidArgument,
                ),
                (
                    crate::domain::external_editor::gateway::EditorError::Launch("launch".into()),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::external_editor::gateway::EditorError::Settings(
                        crate::domain::app_config::AppConfigError::Technical(
                            crate::domain::failure::TechnicalFailure {
                                nature: crate::domain::failure::TechnicalFailureNature::Other,
                                message: "store".into(),
                            },
                        ),
                    ),
                    F::Internal,
                ),
                (
                    crate::domain::external_editor::gateway::EditorError::Settings(
                        crate::domain::app_config::AppConfigError::InvalidInput("input".into()),
                    ),
                    F::InvalidArgument,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_code_error_test {
        #[test]
        fn test_失敗分類_code_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::code::error::CodeError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "Operation deadline exceeded".into(),
                        },
                    ),
                    F::DeadlineExceeded,
                ),
                (
                    crate::domain::code::error::CodeError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
                            message: "Operation cancelled".into(),
                        },
                    ),
                    F::Canceled,
                ),
                (
                    crate::domain::code::error::CodeError::External("io".into()),
                    F::Internal,
                ),
                (
                    crate::domain::code::error::CodeError::Rule("rule".into()),
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_app_config_error_test {
        #[test]
        fn test_失敗分類_app_config_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::app_config::error::AppConfigError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Other,
                            message: "store".into(),
                        },
                    ),
                    F::Internal,
                ),
                (
                    crate::domain::app_config::error::AppConfigError::InvalidInput("input".into()),
                    F::InvalidArgument,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_comment_mod_test {
        #[test]
        fn test_失敗分類_review_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::comment::Error::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "Operation deadline exceeded".into(),
                        },
                    ),
                    F::DeadlineExceeded,
                ),
                (
                    crate::domain::comment::Error::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
                            message: "Operation cancelled".into(),
                        },
                    ),
                    F::Canceled,
                ),
                (
                    crate::domain::comment::Error::InvalidInput("reason".into()),
                    F::InvalidArgument,
                ),
                (
                    crate::domain::comment::Error::NotFound("reason".into()),
                    F::NotFound,
                ),
                (
                    crate::domain::comment::Error::SessionNotOpen("reason".into()),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::comment::Error::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "reason".into(),
                        },
                    ),
                    F::Unavailable,
                ),
                (
                    crate::domain::comment::Error::AlreadyResolved("reason".into()),
                    F::FailedPrecondition,
                ),
                (
                    crate::domain::comment::Error::PermissionDenied("reason".into()),
                    F::PermissionDenied,
                ),
                (
                    crate::domain::comment::Error::Io("reason".into()),
                    F::Internal,
                ),
                (
                    crate::domain::comment::Error::Serialize("reason".into()),
                    F::Internal,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_git_host_git_host_test {
        #[test]
        fn test_失敗分類_内部失敗を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode;
            // Given
            let error = crate::domain::git_host::git_host::GitHostError::External("failure".into());
            // When / Then
            assert_eq!(error.connect_code(), ErrorCode::Internal);
        }
    }

    mod domain_agent_session_repository_test {
        #[test]
        fn test_失敗分類_agent_session_repository_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
        (crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict, F::Aborted),
        (
            crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                agent_session_id: "session".into(),
            },
            F::FailedPrecondition,
        ),
        (
            crate::domain::agent_session::repository::AgentSessionRepositoryError::InvalidRequest,
            F::InvalidArgument,
        ),
        (crate::domain::agent_session::repository::AgentSessionRepositoryError::Corrupt, F::DataLoss),
        (crate::domain::agent_session::repository::AgentSessionRepositoryError::Unavailable, F::Unavailable),
        (
            crate::domain::agent_session::repository::AgentSessionRepositoryError::Store(
                (crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "failure".into(),
                })
                .into(),
            ),
            F::DeadlineExceeded,
        ),
    ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_agent_session_provider_history_gateway_test {
        #[test]
        fn test_失敗分類_agent_session_history_gateway_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::agent_session::AgentSessionHistoryGatewayError::InvalidRequest,
                    F::InvalidArgument,
                ),
                (
                    crate::domain::agent_session::AgentSessionHistoryGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                    F::Unavailable,
                ),
                (
                    crate::domain::agent_session::AgentSessionHistoryGatewayError::Corrupt,
                    F::DataLoss,
                ),
                (
                    crate::domain::agent_session::AgentSessionHistoryGatewayError::Store(
                        (crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "failure".into(),
                        })
                        .into(),
                    ),
                    F::DeadlineExceeded,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_repository_error_test {
        #[test]
        fn test_失敗分類_repository_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::git::error::GitError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "Operation deadline exceeded".into(),
                        },
                    ),
                    F::DeadlineExceeded,
                ),
                (
                    crate::domain::git::error::GitError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Cancelled,
                            message: "Operation cancelled".into(),
                        },
                    ),
                    F::Canceled,
                ),
                (
                    crate::domain::git::error::GitError::External("io".into()),
                    F::Internal,
                ),
                (
                    crate::domain::git::error::GitError::Rule("rule".into()),
                    F::FailedPrecondition,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_workspace_state_error_test {
        #[test]
        fn test_失敗分類_workspace_state_error_理由に対応する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode as F;
            // Given
            let cases = [
                (
                    crate::domain::workspace_state::error::WorkspaceStateError::InvalidLayout,
                    F::InvalidArgument,
                ),
                (
                    crate::domain::workspace_state::error::WorkspaceStateError::VersionConflict,
                    F::Aborted,
                ),
            ];
            for (error, expected) in cases {
                // When / Then
                assert_eq!(error.connect_code(), expected, "{error:?}");
            }
        }
    }

    mod domain_application_lifecycle_test {
        #[test]
        fn test_失敗分類_内部失敗を保持する() {
            use crate::adaptor::presenter::connect::ConnectFailure;
            use connectrpc::ErrorCode;
            // Given
            let error =
                crate::domain::application_lifecycle::ApplicationLifecycleError("failure".into());
            // When / Then
            assert_eq!(error.connect_code(), ErrorCode::Internal);
        }
    }

    mod review_stopped_transfer_tests {
        use crate::adaptor::presenter::connect::classified_error;
        use crate::adaptor::presenter::error::AppError;
        use crate::domain::comment::Error as ReviewError;

        #[test]
        fn test_review停止_転送コードを保ちメッセージをjsonで包まない() {
            use crate::common::operation_context::OperationStopped;
            // Given
            for (stopped, code) in [
                (
                    OperationStopped::Expired,
                    connectrpc::ErrorCode::DeadlineExceeded,
                ),
                (OperationStopped::Cancelled, connectrpc::ErrorCode::Canceled),
            ] {
                let message = stopped.to_string();
                // When
                let app_error = AppError::from_failure(ReviewError::Technical(stopped.into()));
                // Then
                assert_eq!(
                    serde_json::to_value(&app_error).unwrap(),
                    serde_json::json!(message)
                );
                let error = classified_error(app_error);
                assert_eq!(error.code, code);
                assert_eq!(error.message.as_deref(), Some(message.as_str()));
            }
        }
    }

    #[test]
    fn test_技術的失敗_依存先の全ての性質でステータスを決める() {
        use crate::adaptor::presenter::connect::ConnectFailure;
        use crate::domain::agent_session::{
            ProviderAgentLaunchGatewayError, ProviderAgentTerminalGatewayError,
        };
        use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
        use crate::usecase::agent_session::{
            AgentSessionLaunchUsecaseError, AgentSessionLifecycleUsecaseError,
        };
        for (nature, code) in [
            (
                TechnicalFailureNature::Transient,
                connectrpc::ErrorCode::Unavailable,
            ),
            (
                TechnicalFailureNature::TimedOut,
                connectrpc::ErrorCode::DeadlineExceeded,
            ),
            (
                TechnicalFailureNature::Cancelled,
                connectrpc::ErrorCode::Canceled,
            ),
            (
                TechnicalFailureNature::Other,
                connectrpc::ErrorCode::Internal,
            ),
        ] {
            // Given
            let failure = TechnicalFailure {
                nature,
                message: "original failure".into(),
            };
            // When / Then
            assert_eq!(
                AgentSessionLaunchUsecaseError::Launch(ProviderAgentLaunchGatewayError::Technical(
                    failure.clone()
                ))
                .connect_code(),
                code
            );
            assert_eq!(
                AgentSessionLifecycleUsecaseError::Launch(
                    ProviderAgentLaunchGatewayError::Technical(failure.clone())
                )
                .connect_code(),
                code
            );
            assert_eq!(
                AgentSessionLifecycleUsecaseError::Terminal(
                    ProviderAgentTerminalGatewayError::Technical(failure.clone())
                )
                .connect_code(),
                code
            );
            assert_eq!(
                AgentSessionLaunchUsecaseError::Terminal(
                    ProviderAgentTerminalGatewayError::Technical(failure.clone())
                )
                .connect_code(),
                code
            );
            assert_eq!(
                crate::usecase::terminal_surface::error::UsecaseError::Technical(failure)
                    .connect_code(),
                code
            );
        }
        assert_eq!(
            ProviderAgentLaunchGatewayError::InvalidInput.connect_code(),
            connectrpc::ErrorCode::InvalidArgument
        );
        assert_eq!(
            crate::usecase::terminal_surface::error::UsecaseError::NotFound("missing".into())
                .connect_code(),
            connectrpc::ErrorCode::NotFound
        );
    }
}

#[test]
fn test_失敗の分類_domainと読取失敗を同じstatusへ写す() {
    use crate::domain::failure::{
        BusinessFailure, Failure, TechnicalFailure, TechnicalFailureNature,
    };
    use crate::usecase::state_subscription::StateReadError;
    use crate::usecase::watcher::UsecaseError;
    let error = UsecaseError::RepositoryUnavailable;
    assert_eq!(
        error.connect_code(),
        connectrpc::ErrorCode::FailedPrecondition
    );
    let read = StateReadError::from_error(error);
    assert_eq!(
        Failure::Business(BusinessFailure::Other).connect_code(),
        read.connect_code()
    );
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let read = StateReadError::from_error(TechnicalFailure {
            nature,
            message: "read failed".into(),
        });
        assert_eq!(
            Failure::Technical(nature).connect_code(),
            read.connect_code()
        );
    }
    let error = crate::domain::notion::NotionError::RequestFailed("request failed".into());
    assert_eq!(Failure::from(&error).connect_code(), error.connect_code());
}

#[test]
fn test_thread送信失敗_原因のconnect_codeと固定文言を返す() {
    use crate::domain::agent_session::aggregates::AgentSessionInstructionError;
    use crate::domain::agent_session::services::AgentSessionSendThreadError as Send;
    use crate::domain::agent_session::ProviderAgentTerminalGatewayError as Terminal;
    use crate::domain::comment::Error as Thread;
    use crate::domain::failure::{
        StorageFailure, StorageFailureSource, TechnicalFailure, TechnicalFailureNature as N,
    };
    use crate::usecase::agent_session::usecase::SendThreadUsecaseError as E;
    use crate::usecase::agent_session::AgentSessionUsecaseError as Session;
    // Given
    let session_data = "Releash could not access saved AgentSession data. Try again.";
    let thread_data = "Releash could not access saved Thread data. Try again.";
    let terminal = "Releash could not access the AgentSession terminal. Try again.";
    for (error, code, message) in [
        (
            E::SessionNotFound,
            ErrorCode::NotFound,
            "The AgentSession is no longer available.",
        ),
        (
            E::Session(Session::NotFound),
            ErrorCode::NotFound,
            session_data,
        ),
        (
            E::Session(Session::InvalidOperation),
            ErrorCode::FailedPrecondition,
            session_data,
        ),
        (
            E::Session(Session::Conflict),
            ErrorCode::Aborted,
            session_data,
        ),
        (
            E::Session(Session::Unavailable),
            ErrorCode::Unavailable,
            session_data,
        ),
        (
            E::Session(Session::Corrupt),
            ErrorCode::DataLoss,
            session_data,
        ),
        (
            E::Session(Session::ProviderSessionAlreadyOwned {
                agent_session_id: "internal session id".into(),
            }),
            ErrorCode::FailedPrecondition,
            session_data,
        ),
        (
            E::Session(Session::Store(StorageFailure {
                nature: N::Other,
                source: StorageFailureSource::Technical(TechnicalFailure {
                    nature: N::Other,
                    message: "internal storage details".into(),
                }),
                context: None,
            })),
            ErrorCode::Internal,
            session_data,
        ),
        (
            E::Thread(Thread::NotFound("missing".into())),
            ErrorCode::NotFound,
            "The Thread is no longer available. Refresh and try again.",
        ),
        (
            E::Thread(Thread::Serialize("invalid".into())),
            ErrorCode::Internal,
            thread_data,
        ),
        (
            E::Thread(Thread::Io("internal path".into())),
            ErrorCode::Internal,
            thread_data,
        ),
        (
            E::Thread(Thread::InvalidInput("internal input".into())),
            ErrorCode::InvalidArgument,
            thread_data,
        ),
        (
            E::Thread(Thread::PermissionDenied("internal permission".into())),
            ErrorCode::PermissionDenied,
            thread_data,
        ),
        (
            E::Thread(Thread::AlreadyResolved("internal thread id".into())),
            ErrorCode::FailedPrecondition,
            thread_data,
        ),
        (
            E::Thread(Thread::SessionNotOpen("internal session id".into())),
            ErrorCode::FailedPrecondition,
            thread_data,
        ),
        (
            E::Thread(Thread::Technical(TechnicalFailure {
                nature: N::Transient,
                message: "internal failure".into(),
            })),
            ErrorCode::Unavailable,
            thread_data,
        ),
        (
            E::Send(Send::Instruction(AgentSessionInstructionError::NotOpen)),
            ErrorCode::FailedPrecondition,
            "The AgentSession is not open. Open the Session and try again.",
        ),
        (
            E::Send(Send::ThreadOutsideWorkspace("outside".into())),
            ErrorCode::FailedPrecondition,
            "The Thread does not belong to the AgentSession workspace. Select a Thread from the same workspace.",
        ),
        (
            E::Send(Send::Terminal(Terminal::NotFound("missing".into()))),
            ErrorCode::NotFound,
            terminal,
        ),
        (
            E::Send(Send::Terminal(Terminal::Technical(TechnicalFailure {
                nature: N::TimedOut,
                message: "timeout".into(),
            }))),
            ErrorCode::DeadlineExceeded,
            terminal,
        ),
        (
            E::Send(Send::Terminal(Terminal::InvalidOperation(
                "internal state".into(),
            ))),
            ErrorCode::FailedPrecondition,
            terminal,
        ),
        (
            E::Send(Send::Terminal(Terminal::StaleAttachment)),
            ErrorCode::FailedPrecondition,
            terminal,
        ),
        (
            E::Send(Send::Terminal(Terminal::OwnerConflict)),
            ErrorCode::FailedPrecondition,
            terminal,
        ),
    ] {
        // When
        let error = send_thread_error(error);
        // Then
        assert_eq!(error.to_string(), message);
        let response = command_error(error.into());
        assert_eq!(response.code, code);
    }
}

#[test]
fn test_pr操作失敗_業務と外部とrepositoryのコードを保つ() {
    use crate::domain::git::GitError;
    use crate::domain::git_host::{GitHostError, PrCommentError, PullRequestCreationError};
    // Given
    let cases = [
        (
            AppError::from_failure(PullRequestCreationError::EmptyTitle),
            ErrorCode::InvalidArgument,
        ),
        (
            AppError::from_failure(PullRequestCreationError::NotGitHubRepository),
            ErrorCode::FailedPrecondition,
        ),
        (
            AppError::from_failure(PullRequestCreationError::HeadNotOnOrigin {
                branch: "topic".into(),
            }),
            ErrorCode::FailedPrecondition,
        ),
        (
            AppError::from_failure(PrCommentError::Empty),
            ErrorCode::InvalidArgument,
        ),
        (
            AppError::from_failure(GitHostError::External("offline".into())),
            ErrorCode::Internal,
        ),
        (
            AppError::from_failure(GitError::External("io".into())),
            ErrorCode::Internal,
        ),
        (
            AppError::from_failure(GitError::Rule("rule".into())),
            ErrorCode::FailedPrecondition,
        ),
        (
            AppError::from_failure(GitHostError::Technical(
                crate::common::operation_context::OperationStopped::Expired.into(),
            )),
            ErrorCode::DeadlineExceeded,
        ),
        (
            AppError::from_failure(GitError::Technical(
                crate::common::operation_context::OperationStopped::Cancelled.into(),
            )),
            ErrorCode::Canceled,
        ),
    ];
    // When / Then
    for (error, expected) in cases {
        assert_eq!(error.connect_code(), expected);
    }
}

#[test]
fn test_拒否_構造化エラーで段と理由を返す() {
    use crate::adaptor::presenter::client as wire;
    use prost::Message;
    // Given
    let rejection = crate::common::concurrency::Rejection {
        level: "default",
        reason: crate::common::concurrency::RejectReason::TimedOut,
    };
    // When
    let error = request_rejected(&rejection);
    // Then
    assert_eq!(error.code, connectrpc::ErrorCode::ResourceExhausted);
    assert_eq!(error.details.len(), 1);
    assert_eq!(error.details[0].type_url, "releash.client.v1.CommandError");
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(error.details[0].value.as_ref().unwrap())
        .unwrap();
    let detail = wire::CommandError::decode(bytes.as_slice()).unwrap();
    let Some(wire::command_error::Variant::Coded(detail)) = detail.variant else {
        panic!("coded error");
    };
    assert_eq!(detail.code.as_deref(), Some("CLIENT_REQUEST_LIMIT"));
    assert_eq!(
        detail.message.as_deref(),
        Some("default requests rejected: time-out")
    );
    assert_eq!(
        error.message.as_deref(),
        Some("default requests rejected: time-out")
    );
}

use crate::domain::provider_lifecycle::ProviderKind;
use std::sync::Arc;
#[derive(Clone, Copy, Debug)]
enum HistoryFailurePoint {
    Metadata,
    Ownership,
    Titles,
}

struct FailingHistoryPorts {
    point: HistoryFailurePoint,
    kind: crate::domain::failure::StorageFailure,
}

#[async_trait::async_trait]
impl crate::domain::agent_session::AgentSessionHistoryGateway for FailingHistoryPorts {
    async fn list_metadata(
        &self,
        provider: ProviderKind,
        worktree_path: &str,
        _: usize,
    ) -> Result<
        Vec<crate::domain::agent_session::AgentSessionHistoryMetadata>,
        crate::domain::agent_session::AgentSessionHistoryGatewayError,
    > {
        if matches!(self.point, HistoryFailurePoint::Metadata) {
            return Err(
                crate::domain::agent_session::AgentSessionHistoryGatewayError::Store(
                    self.kind.clone(),
                ),
            );
        }
        Ok(vec![
            crate::domain::agent_session::AgentSessionHistoryMetadata {
                provider,
                provider_session_id: "session".into(),
                worktree_path: worktree_path.into(),
                updated_at_ms: 1,
            },
        ])
    }

    async fn list_session_titles(
        &self,
        _: ProviderKind,
        _: &str,
        _: &[String],
    ) -> Result<
        Vec<crate::domain::agent_session::ProviderSessionTitleEntry>,
        crate::domain::agent_session::AgentSessionHistoryGatewayError,
    > {
        assert!(matches!(self.point, HistoryFailurePoint::Titles));
        Err(crate::domain::agent_session::AgentSessionHistoryGatewayError::Store(self.kind.clone()))
    }
}

#[async_trait::async_trait]
impl crate::domain::agent_session::AgentSessionOwnershipQuery for FailingHistoryPorts {
    async fn is_owned(
        &self,
        _: ProviderKind,
        _: &str,
    ) -> Result<bool, crate::domain::agent_session::AgentSessionHistoryGatewayError> {
        if matches!(self.point, HistoryFailurePoint::Ownership) {
            return Err(
                crate::domain::agent_session::AgentSessionHistoryGatewayError::Store(
                    self.kind.clone(),
                ),
            );
        }
        Ok(false)
    }
}

#[tokio::test]
async fn test_履歴失敗分類_全gateway経路から購読を通じconnectへ保持する() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    use connectrpc::ErrorCode as C;
    // Given
    for point in [
        HistoryFailurePoint::Metadata,
        HistoryFailurePoint::Ownership,
        HistoryFailurePoint::Titles,
    ] {
        for (kind, expected) in [
            (
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                    message: "timeout".into(),
                }
                .into(),
                C::DeadlineExceeded,
            ),
            (
                crate::domain::local_event::CommitBatchError::Corrupt {
                    correlation_id: "id".into(),
                }
                .into(),
                C::DataLoss,
            ),
            (
                crate::domain::local_event::CommitBatchError::QueueBusy.into(),
                C::Unavailable,
            ),
            (
                crate::domain::local_event::CommitBatchError::AppendOutcomeUnknown.into(),
                C::Aborted,
            ),
            (
                crate::domain::local_event::CommitBatchError::PayloadConflict.into(),
                C::FailedPrecondition,
            ),
        ] {
            let ports = Arc::new(FailingHistoryPorts { point, kind });
            let query = Arc::new(
                crate::adaptor::gateway::agent_session::LocalAgentSessionHistoryQueryService::new(
                    ports.clone(),
                    ports,
                ),
            );
            let usecase =
                Arc::new(crate::usecase::agent_session::AgentSessionHistoryReadUsecase::new(query));
            // When
            let error = usecase
                .list(crate::usecase::agent_session::AgentSessionHistoryRequest {
                    search: None,
                    worktree_path: "/repo".into(),
                    visible_count: 1,
                })
                .await
                .unwrap_err();
            // Then
            assert_eq!(error.connect_code(), expected, "{point:?}");
            let message = format!("{error:?}");
            let connect = crate::adaptor::presenter::connect::classified_error(
                crate::usecase::state_subscription::StateReadError {
                    message: message.clone(),
                    source: error.into(),
                },
            );
            assert_eq!(connect.code, expected, "{point:?}");
            assert_eq!(connect.message, Some(message));
        }
    }
}
