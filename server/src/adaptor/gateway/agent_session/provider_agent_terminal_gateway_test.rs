use std::sync::Arc;

use crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub;
use crate::domain::agent_session::aggregates::ManagedPtyPresence;
use crate::domain::agent_session::ProviderAgentTerminalGateway;
use crate::domain::agent_session::ProviderAgentTerminalGatewayError;
use crate::domain::agent_session::ProviderAgentTerminalInputGateway;
use crate::domain::terminal_surface::entities::TerminalSurface;
use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
use crate::domain::terminal_surface::{
    TerminalProcessState, TerminalSurfaceCheckpoint, TerminalSurfaceOwner,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::terminal_surface::application::TerminalSurfaceApplication;
use crate::usecase::terminal_surface::test_helpers::FakePtyGateway;

fn surface_for(
    owner: &TerminalSurfaceOwner,
    registered_owner: TerminalSurfaceOwner,
    process_state: TerminalProcessState,
) -> TerminalSurface {
    TerminalSurface {
        session_key: owner.stable_key(),
        owner: registered_owner,
        worktree_path: Some("/repo".to_string()),
        label: None,
        runtime_generation: 1.into(),
        process_state,
        checkpoint: TerminalSurfaceCheckpoint::empty(80, 24),
        latest_sequence: 0,
        last_output_at: None,
    }
}

fn application_with(surface: Option<TerminalSurface>) -> TerminalSurfaceApplication {
    let gateway = Arc::new(
        crate::adaptor::gateway::terminal_surface::runtime_gateway_impl::TerminalSurfaceRuntimeGatewayFor::default(),
    );
    if let Some(surface) = surface {
        gateway.insert_surface(surface);
    }
    application_with_gateway(gateway)
}

fn application_with_gateway(
    gateway: Arc<dyn TerminalSurfaceGateway + Send + Sync>,
) -> TerminalSurfaceApplication {
    let hub = Arc::new(TerminalSurfaceEventHub::new());
    TerminalSurfaceApplication::new(
        std::sync::Arc::new(crate::adaptor::gateway::telemetry::TelemetryGateway),
        gateway,
        Arc::new(crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender())),
        hub,
        crate::test_support::terminal_config(""),
    )
}

#[test]
fn test_指示入力_複数行を一つの本文として宛先に渡す() {
    // Given
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let gateway = Arc::new(FakePtyGateway::new());
    let application = application_with_gateway(gateway.clone());

    // When
    application
        .write_instruction(&owner, "  修正してください\n次の行\r\n末尾の空白  ")
        .unwrap();

    // Then
    assert_eq!(
        *gateway.pastes.lock(),
        vec![(
            owner.stable_key(),
            "  修正してください\n次の行\n末尾の空白  ".to_string()
        )]
    );
}

#[test]
fn test_指示入力_本文の制御文字を除き改行とtabを保持する() {
    // Given
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let gateway = Arc::new(FakePtyGateway::new());
    let application = application_with_gateway(gateway.clone());
    let instruction = "本文\u{1b}[201~\r操作\u{0}\u{7}\u{8}\u{7f}\u{85}\u{9b}\n\t続き";

    // When
    application.write_instruction(&owner, instruction).unwrap();

    // Then
    let writes = gateway.pastes.lock();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, owner.stable_key());
    let content = writes[0].1.as_str();
    assert_eq!(content, "本文[201~操作\n\t続き");
    assert!(content
        .chars()
        .all(|c| !c.is_control() || matches!(c, '\n' | '\t')));
}

#[test]
fn test_指示入力_末尾の改行を除いた本文を渡す() {
    for instruction in [
        "修正してください\r",
        "修正してください\n",
        "修正してください\r\n",
        "修正してください\r\n\n\r",
    ] {
        // Given
        let owner =
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1")
                .unwrap();
        let gateway = Arc::new(FakePtyGateway::new());
        let application = application_with_gateway(gateway.clone());

        // When
        application.write_instruction(&owner, instruction).unwrap();

        // Then
        assert_eq!(
            *gateway.pastes.lock(),
            vec![(owner.stable_key(), "修正してください".to_string())],
            "instruction: {instruction:?}"
        );
    }
}

#[test]
fn test_指示入力_書き込み失敗をgatewayのエラーとして返す() {
    // Given
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let application = application_with(None);

    // When
    let result = application.write_instruction(&owner, "修正してください");

    // Then
    assert_eq!(
        result,
        Err(ProviderAgentTerminalGatewayError::NotFound(format!(
            "Terminal Surface not found for owner {}",
            owner.stable_key()
        )))
    );
}

#[test]
fn test_terminal失敗_設定と操作の分類と技術的失敗の性質と本文を保持する() {
    let cases = [
        (
            crate::usecase::terminal_surface::error::UsecaseError::AppConfig(
                crate::domain::app_config::AppConfigError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Other,
                        message: "config unavailable".into(),
                    },
                ),
            ),
            ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "config unavailable".into(),
                },
            ),
        ),
        (
            crate::usecase::terminal_surface::error::UsecaseError::AppConfig(
                crate::domain::app_config::AppConfigError::InvalidInput("invalid config".into()),
            ),
            ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "invalid config".into(),
                },
            ),
        ),
        (
            crate::usecase::terminal_surface::error::UsecaseError::OwnerConflict,
            ProviderAgentTerminalGatewayError::OwnerConflict,
        ),
        (
            crate::usecase::terminal_surface::error::UsecaseError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "openpty failed".to_string(),
                },
            ),
            ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "openpty failed".to_string(),
                },
            ),
        ),
        (
            crate::usecase::terminal_surface::error::UsecaseError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "checkpoint failed".to_string(),
                },
            ),
            ProviderAgentTerminalGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "checkpoint failed".to_string(),
                },
            ),
        ),
        (
            crate::usecase::terminal_surface::error::UsecaseError::InvalidOperation(
                "runtime is shutting down".to_string(),
            ),
            ProviderAgentTerminalGatewayError::InvalidOperation("runtime is shutting down".into()),
        ),
    ];

    for (source, expected) in cases {
        assert_eq!(super::map_terminal_error(source), expected);
    }
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    use crate::usecase::terminal_surface::error::UsecaseError;
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        // Given
        let failure = TechnicalFailure {
            nature,
            message: "terminal failure".into(),
        };
        // When
        let mapped = super::map_terminal_error(UsecaseError::Technical(failure.clone()));
        // Then
        assert_eq!(
            mapped,
            ProviderAgentTerminalGatewayError::Technical(failure)
        );
    }
}

#[test]
fn test_provider_agent_terminal_presence_未登録は不在確定を返す() {
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let application = application_with(None);

    assert_eq!(
        application.presence(&owner),
        Ok(ManagedPtyPresence::ConfirmedAbsent)
    );
}

#[test]
fn test_provider_agent_terminal_presence_owner不整合は不在確定にしない() {
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let registered_owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/other-repo"), "agent-session-1")
            .unwrap();
    let application = application_with(Some(surface_for(
        &owner,
        registered_owner,
        TerminalProcessState::Running,
    )));

    assert_eq!(
        application.presence(&owner),
        Ok(ManagedPtyPresence::Unknown)
    );
}

#[test]
fn test_provider_agent_terminal_presence_稼働中は生存を返し終了後は不在確定を返す() {
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let running = application_with(Some(surface_for(
        &owner,
        owner.clone(),
        TerminalProcessState::Running,
    )));
    assert_eq!(running.presence(&owner), Ok(ManagedPtyPresence::Live));

    let exited = application_with(Some(surface_for(
        &owner,
        owner.clone(),
        TerminalProcessState::Exited { exit_code: Some(0) },
    )));
    assert_eq!(
        exited.presence(&owner),
        Ok(ManagedPtyPresence::ConfirmedAbsent)
    );
}

#[test]
fn test_provider_agent_terminal_exit_code_終了済みsurfaceのexit_codeを返す() {
    use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;

    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let application = application_with(Some(surface_for(
        &owner,
        owner.clone(),
        TerminalProcessState::Exited {
            exit_code: Some(137),
        },
    )));

    assert_eq!(application.session_exit_code(&owner), Some(137));
    assert_eq!(
        application.exited_session_owners(),
        vec![(1, owner.clone(), Some(137))]
    );
}

#[test]
fn test_指示入力_制御文字だけなら空の本文と宛先を渡し結果を変換する() {
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGatewayError;

    for (result, expected) in [
        (Ok(()), Ok(())),
        (
            Err(TerminalSurfaceGatewayError::InvalidOperation(
                "exited".into(),
            )),
            Err(ProviderAgentTerminalGatewayError::InvalidOperation(
                "exited".into(),
            )),
        ),
        (
            Err(TerminalSurfaceGatewayError::NotFound("missing".into())),
            Err(ProviderAgentTerminalGatewayError::NotFound(
                "missing".into(),
            )),
        ),
    ] {
        // Given
        let owner =
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1")
                .unwrap();
        let mut gateway = FakePtyGateway::new();
        gateway.paste_result = result;
        let gateway = Arc::new(gateway);
        let application = application_with_gateway(gateway.clone());

        // When
        let actual = application.write_instruction(&owner, "\x1b\r\n");

        // Then
        assert_eq!(
            *gateway.pastes.lock(),
            [(owner.stable_key(), String::new())]
        );
        assert_eq!(actual, expected);
    }
}

#[test]
fn test_端末の再照合_終了済みも含めて所有者を列挙する() {
    use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
    // Given
    let gateway = Arc::new(crate::adaptor::gateway::terminal_surface::runtime_gateway_impl::TerminalSurfaceRuntimeGatewayFor::default());
    let running =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "running").unwrap();
    let exited = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "exited").unwrap();
    gateway.insert_surface(surface_for(
        &running,
        running.clone(),
        TerminalProcessState::Running,
    ));
    let mut stopped = surface_for(
        &exited,
        exited.clone(),
        TerminalProcessState::Exited { exit_code: Some(0) },
    );
    stopped.runtime_generation = 2.into();
    gateway.insert_surface(stopped);
    let application = application_with_gateway(gateway);
    // When
    let owners = application.terminal_owners();
    // Then
    assert_eq!(owners.len(), 2);
    assert!(owners.contains(&running));
    assert!(owners.contains(&exited));
}

#[test]
fn test_端末の再照合_終了した世代の最後の記録を返す() {
    use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
    use crate::domain::terminal_surface::{
        entities::TerminalProgramStatuses, ProgramStatus, ProgramStatusRecordId,
        ProgramStatusReport,
    };
    // Given
    let mut gateway = FakePtyGateway::new();
    let exited = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "exited").unwrap();
    let mut stopped = surface_for(
        &exited,
        exited.clone(),
        TerminalProcessState::Exited { exit_code: Some(0) },
    );
    stopped.runtime_generation = 2.into();
    gateway.additional_surfaces.push(stopped);
    let mut statuses = TerminalProgramStatuses::new(2.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Done,
    });
    gateway.statuses = Some(statuses.clone());
    let application = application_with_gateway(Arc::new(gateway));
    // When
    let version = application.current_program_statuses_version(&exited);
    let last = application.current_program_statuses(&exited);
    // Then
    assert_eq!(version, Some(statuses.version()));
    assert_eq!(last, Some(statuses));
}

#[test]
fn test_端末の再照合_登録された所有者が異なるときは記録の版を返さない() {
    use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
    use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
    // Given
    let owner = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session").unwrap();
    let registered =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/other"), "session").unwrap();
    let mut gateway = FakePtyGateway::new();
    gateway.surface = Some(surface_for(
        &owner,
        registered,
        TerminalProcessState::Running,
    ));
    gateway.statuses = Some(TerminalProgramStatuses::new(1.into()));
    let application = application_with_gateway(Arc::new(gateway));
    // When
    let version = application.current_program_statuses_version(&owner);
    // Then
    assert_eq!(version, None);
}
