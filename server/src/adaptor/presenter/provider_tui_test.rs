use super::*;
use crate::domain::failure::{StorageFailure, TechnicalFailure, TechnicalFailureNature};

#[test]
fn test_store失敗_内部の詳細を表示せず文字列と転送コードを保持する() {
    // Given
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
        let failure = StorageFailure::from(TechnicalFailure {
            nature,
            message: "private source details".into(),
        })
        .with_message("private context details");
        // When
        let errors = [
            (
                launch_error(
                    AgentSessionLaunchUsecaseError::Store(failure.clone()),
                    AgentSessionLaunchOperation::Start,
                ),
                "Releash could not access saved AgentSession data. Try again.",
            ),
            (
                lifecycle_error(AgentSessionLifecycleUsecaseError::Store(failure)),
                "Releash could not access saved AgentSession data. Try again.",
            ),
        ];
        // Then
        for (error, message) in errors {
            assert_eq!(error.connect_code(), code);
            assert_eq!(
                serde_json::to_value(&error).unwrap(),
                serde_json::json!(message)
            );
        }
    }
}

#[test]
fn test_providerとterminal失敗_元のメッセージと表示文言をそれぞれ保持する() {
    use crate::domain::agent_session::{
        ProviderAgentLaunchGatewayError, ProviderAgentTerminalGatewayError,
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
            message: "original provider failure".into(),
        };
        let cases = [
            (launch_error(AgentSessionLaunchUsecaseError::Launch(ProviderAgentLaunchGatewayError::Technical(failure.clone())), AgentSessionLaunchOperation::Start), "Releash could not complete the Provider operation for this AgentSession. Try again."),
            (lifecycle_error(AgentSessionLifecycleUsecaseError::Launch(ProviderAgentLaunchGatewayError::Technical(failure.clone()))), "Releash could not complete the Provider operation for this AgentSession. Try again."),
            (launch_error(AgentSessionLaunchUsecaseError::Terminal(ProviderAgentTerminalGatewayError::Technical(failure.clone())), AgentSessionLaunchOperation::Start), "Releash could not complete the Terminal operation for this AgentSession. Try again."),
            (lifecycle_error(AgentSessionLifecycleUsecaseError::Terminal(ProviderAgentTerminalGatewayError::Technical(failure.clone()))), "Releash could not complete the Terminal operation for this AgentSession. Try again."),
        ];
        for (error, display) in cases {
            // When
            let wire: crate::adaptor::presenter::client::CommandFailure = error.clone().into();
            let connect = crate::adaptor::presenter::connect::command_error(wire);
            // Then
            assert_eq!(connect.code, code);
            assert_eq!(
                connect.message.as_deref(),
                Some("original provider failure")
            );
            assert_eq!(serde_json::to_value(error).unwrap()["message"], display);
            assert_eq!(connect.details.len(), 1);
        }
    }
}

#[test]
fn test_agent_session_resume_provider利用不可は既存の文言とstatusを返す() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    // Given / When
    let error = super::lifecycle_error(
        crate::usecase::agent_session::AgentSessionLifecycleUsecaseError::ProviderUnavailable,
    );
    // Then
    assert_eq!(
        error.to_string(),
        "Releash could not complete the Provider operation for this AgentSession. Try again."
    );
    assert_eq!(
        error.connect_code(),
        connectrpc::ErrorCode::FailedPrecondition
    );
    assert_eq!(error.cause(), None);
}

#[test]
fn test_agent_session_terminal_spawn詳細を既存の利用者向けerrorへ変換する() {
    // Given
    let internal_error = "Failed to spawn shell: Permission denied (os error 13)";

    // When
    let error = launch_error(
        AgentSessionLaunchUsecaseError::Terminal(
            crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: internal_error.to_string(),
                },
            ),
        ),
        AgentSessionLaunchOperation::Start,
    );

    // Then
    let value = serde_json::to_value(error).unwrap();
    assert_eq!(value["code"], "AGENT_SESSION_TERMINAL_UNAVAILABLE");
    assert_eq!(
        value["message"],
        "Releash could not complete the Terminal operation for this AgentSession. Try again."
    );
    assert!(!value.to_string().contains(internal_error));
}

#[test]
fn test_agent_session_起動と設定と更新の失敗を利用者向け英語文言へ変換する() {
    // Given
    let cases = [
        (
            provider_availability_error(ProviderAvailabilityUsecaseError::InvalidInput),
            "PROVIDER_AVAILABILITY_INVALID_EXECUTABLE",
            "Enter a Provider executable command name or path.",
        ),
        (
            provider_availability_error(ProviderAvailabilityUsecaseError::Config(crate::domain::app_config::AppConfigError::Technical(crate::domain::failure::TechnicalFailure { nature: crate::domain::failure::TechnicalFailureNature::Transient, message: "unavailable".into() }))),
            "PROVIDER_AVAILABILITY_CONFIG_UNAVAILABLE",
            "Releash could not access the Provider executable setting. Try again.",
        ),
        (
            provider_availability_error(ProviderAvailabilityUsecaseError::Refresh(crate::domain::agent_session::ProviderExecutableProbeGatewayError::Technical(crate::domain::failure::TechnicalFailure { nature: crate::domain::failure::TechnicalFailureNature::Transient, message: "unavailable".into() }))),
            "PROVIDER_AVAILABILITY_REFRESH_UNAVAILABLE",
            "Releash could not refresh Provider CLI availability. Try again.",
        ),
        (
            provider_availability_error(ProviderAvailabilityUsecaseError::Corrupt),
            "PROVIDER_AVAILABILITY_CORRUPT",
            "Releash could not read Provider CLI availability. Restart Releash and try again.",
        ),
        (
            launch_error(
                AgentSessionLaunchUsecaseError::ProviderUnavailable,
                AgentSessionLaunchOperation::Start,
            ),
            "AGENT_SESSION_PROVIDER_UNAVAILABLE",
            "The selected Provider is unavailable. Check its executable and try again.",
        ),
        (
            lifecycle_error(AgentSessionLifecycleUsecaseError::NotFound),
            "AGENT_SESSION_NOT_FOUND",
            "The AgentSession is no longer available.",
        ),
        (
            lifecycle_error(AgentSessionLifecycleUsecaseError::InvalidOperation),
            "AGENT_SESSION_INVALID_OPERATION",
            "This operation is not available for the AgentSession in its current state. Refresh and try again.",
        ),
    ];

    // When / Then
    for (error, expected_code, expected_message) in cases {
        assert_coded_error(error, expected_code, expected_message);
    }
}

#[test]
fn test_agent_session_操作依存codeを操作ごとの固定文言へ変換する() {
    // Given
    let cases = [
        (
            launch_error(
                AgentSessionLaunchUsecaseError::InvalidInput,
                AgentSessionLaunchOperation::Start,
            ),
            "AGENT_SESSION_INVALID_INPUT",
            "Releash could not start the AgentSession because the request is invalid.",
        ),
        (
            launch_error(
                AgentSessionLaunchUsecaseError::InvalidInput,
                AgentSessionLaunchOperation::ResumeHistory,
            ),
            "AGENT_SESSION_INVALID_INPUT",
            "Releash could not resume the AgentSession because the request is invalid.",
        ),
        (
            launch_error(
                AgentSessionLaunchUsecaseError::Conflict((crate::domain::local_event::CommitBatchError::TreeHeadConflict).into()),
                AgentSessionLaunchOperation::Start,
            ),
            "AGENT_SESSION_CONFLICT",
            "The AgentSession could not be started because the request conflicts with current state or its Provider session is already in use. Refresh and try again.",
        ),
        (
            launch_error(
                AgentSessionLaunchUsecaseError::Conflict((crate::domain::local_event::CommitBatchError::TreeHeadConflict).into()),
                AgentSessionLaunchOperation::ResumeHistory,
            ),
            "AGENT_SESSION_CONFLICT",
            "The AgentSession could not be resumed because it changed or its Provider session is already in use. Refresh and try again.",
        ),
        (
            lifecycle_error(AgentSessionLifecycleUsecaseError::Conflict((crate::domain::local_event::CommitBatchError::TreeHeadConflict).into())),
            "AGENT_SESSION_CONFLICT",
            "The AgentSession could not be updated because it changed or its Provider session is already in use. Refresh and try again.",
        ),
    ];

    // When / Then
    for (error, expected_code, expected_message) in cases {
        assert_coded_error(error, expected_code, expected_message);
    }
}

#[test]
fn test_agent_session_共有codeは全usecase_error経路で同じ文言になる() {
    // Given / When / Then
    assert_coded_errors(
        [
            launch_error(
                AgentSessionLaunchUsecaseError::StorageUnavailable,
                AgentSessionLaunchOperation::Start,
            ),
            lifecycle_error(AgentSessionLifecycleUsecaseError::StorageUnavailable),
        ],
        "AGENT_SESSION_STORAGE_UNAVAILABLE",
        "Releash could not access saved AgentSession data. Try again.",
    );
    assert_coded_errors(
        [
            launch_error(
                AgentSessionLaunchUsecaseError::Launch(
                    crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                ),
                AgentSessionLaunchOperation::Start,
            ),
            lifecycle_error(AgentSessionLifecycleUsecaseError::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
            )),
        ],
        "AGENT_SESSION_LAUNCH_UNAVAILABLE",
        "Releash could not complete the Provider operation for this AgentSession. Try again.",
    );
    assert_coded_errors(
        [
            launch_error(
                AgentSessionLaunchUsecaseError::Terminal(
                    crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::Transient,
                            message: "unavailable".into(),
                        },
                    ),
                ),
                AgentSessionLaunchOperation::Start,
            ),
            lifecycle_error(AgentSessionLifecycleUsecaseError::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
            )),
        ],
        "AGENT_SESSION_TERMINAL_UNAVAILABLE",
        "Releash could not complete the Terminal operation for this AgentSession. Try again.",
    );
    assert_coded_errors(
        [
            launch_error(
                AgentSessionLaunchUsecaseError::Corrupt,
                AgentSessionLaunchOperation::Start,
            ),
            lifecycle_error(AgentSessionLifecycleUsecaseError::Corrupt),
        ],
        "AGENT_SESSION_CORRUPT",
        "Releash could not continue because the AgentSession data is invalid.",
    );
}

fn assert_coded_errors<const N: usize>(
    errors: [AppError; N],
    expected_code: &str,
    expected_message: &str,
) {
    for error in errors {
        assert_coded_error(error, expected_code, expected_message);
    }
}

fn assert_coded_error(error: AppError, expected_code: &str, expected_message: &str) {
    assert_eq!(
        serde_json::to_value(error).unwrap(),
        serde_json::json!({
            "code": expected_code,
            "message": expected_message,
        })
    );
}

#[test]
fn test_provider失敗分類_表示コードの生成時に理由を保持する() {
    use super::ProviderTuiCodedError as E;
    use crate::adaptor::presenter::connect::ConnectFailure;
    use connectrpc::ErrorCode as F;
    // Given
    let cases = [
        (E::ProviderAvailabilityInvalidExecutable, F::InvalidArgument),
        (E::ProviderAvailabilityConfigUnavailable, F::Unavailable),
        (E::ProviderAvailabilityRefreshUnavailable, F::Unavailable),
        (E::ProviderAvailabilityCorrupt, F::DataLoss),
        (
            E::AgentSessionInvalidProvider(super::ProviderParseOperation::Start),
            F::InvalidArgument,
        ),
        (E::AgentSessionProviderUnavailable, F::FailedPrecondition),
        (
            E::AgentSessionInvalidInput(super::AgentSessionLaunchOperation::Start),
            F::InvalidArgument,
        ),
        (
            E::AgentSessionConflict(
                crate::adaptor::presenter::provider_tui::AgentSessionConflictOperation::Start,
            ),
            F::Aborted,
        ),
        (E::AgentSessionStorageUnavailable, F::Unavailable),
        (
            E::AgentSessionLaunchUnavailable(F::FailedPrecondition),
            F::FailedPrecondition,
        ),
        (
            E::AgentSessionTerminalUnavailable(F::FailedPrecondition),
            F::FailedPrecondition,
        ),
        (E::AgentSessionCorrupt, F::DataLoss),
        (E::AgentSessionNotFound, F::NotFound),
        (E::AgentSessionInvalidOperation, F::FailedPrecondition),
    ];
    for (error, expected) in cases {
        // When
        let error = super::provider_tui_coded_error(error);
        // Then
        assert_eq!(error.connect_code(), expected);
    }
}

#[test]
fn test_provider操作失敗_各経路の分類がconnectまで一致する() {
    use crate::adaptor::presenter::connect::classified_error;
    use crate::adaptor::presenter::connect::ConnectFailure;
    use connectrpc::ErrorCode;
    // Given
    for (error, code) in [
        launch_error(
            AgentSessionLaunchUsecaseError::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
            ),
            AgentSessionLaunchOperation::Start,
        ),
        lifecycle_error(AgentSessionLifecycleUsecaseError::Launch(
            crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            ),
        )),
        launch_error(
            AgentSessionLaunchUsecaseError::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "unavailable".into(),
                    },
                ),
            ),
            AgentSessionLaunchOperation::Start,
        ),
        lifecycle_error(AgentSessionLifecycleUsecaseError::Terminal(
            crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            ),
        )),
        launch_error(
            AgentSessionLaunchUsecaseError::Conflict(
                (crate::domain::local_event::CommitBatchError::PayloadConflict).into(),
            ),
            AgentSessionLaunchOperation::Start,
        ),
        lifecycle_error(AgentSessionLifecycleUsecaseError::Conflict(
            (crate::domain::local_event::CommitBatchError::PayloadConflict).into(),
        )),
    ]
    .into_iter()
    .zip([
        ErrorCode::Unavailable,
        ErrorCode::Unavailable,
        ErrorCode::Unavailable,
        ErrorCode::Unavailable,
        ErrorCode::FailedPrecondition,
        ErrorCode::FailedPrecondition,
    ]) {
        // When / Then
        assert_eq!(error.connect_code(), code);
        assert_eq!(classified_error(error).code, code);
    }
}

#[test]
fn test_workflow失敗_session経由でも非storeの原因表示と分類を保持する() {
    use crate::adaptor::presenter::connect::classified_error;
    use crate::domain::workflow::WorkflowError as W;
    // Given
    for (source, expected) in [
        (
            W::Validation("input".into()),
            connectrpc::ErrorCode::InvalidArgument,
        ),
        (
            W::UnauthorizedApprovalTarget("target".into()),
            connectrpc::ErrorCode::PermissionDenied,
        ),
        (
            W::IncompatibleStoredEvent("version".into()),
            connectrpc::ErrorCode::FailedPrecondition,
        ),
        (W::technical("external"), connectrpc::ErrorCode::Internal),
    ] {
        let expected_message = source.to_string();
        // When
        let error = lifecycle_error(AgentSessionLifecycleUsecaseError::Workflow(source));
        // Then
        assert_eq!(error.to_string(), expected_message);
        assert!(!error.to_string().contains("Storage failure"));
        assert_eq!(classified_error(error).code, expected);
    }
}

#[test]
fn test_provider起動準備_停止分類をrpcまで保持する() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    use crate::common::operation_context::OperationStopped;
    // Given
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        // When
        let error = launch_error(
            AgentSessionLaunchUsecaseError::Technical(stopped.into()),
            AgentSessionLaunchOperation::Start,
        );
        // Then
        assert_eq!(
            error.connect_code(),
            crate::domain::failure::TechnicalFailure::from(stopped).connect_code()
        );
    }
}
