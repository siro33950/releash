use super::TerminalSurfaceSnapshotDto;
use std::sync::Arc;

use crate::domain::terminal_surface::gateway::{
    TerminalSurfaceEventSource, TerminalSurfaceEventStream,
};
use crate::domain::terminal_surface::{
    entities::TerminalSurface, TerminalProcessState, TerminalSurfaceCheckpoint,
    TerminalSurfaceOwner,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::terminal_surface::output::{
    TerminalSurfaceOutputControl, TerminalSurfaceStateSink,
};

struct Noop;

impl crate::usecase::telemetry::TerminalLaunchCompletion for Noop {
    fn finish(self: Box<Self>) {}
}

impl crate::usecase::telemetry::PerformanceOutput for Noop {
    fn start_terminal_launch_phase(
        &self,
        _: crate::usecase::telemetry::TerminalLaunch,
    ) -> Box<dyn crate::usecase::telemetry::TerminalLaunchCompletion> {
        Box::new(Self)
    }
}

impl TerminalSurfaceEventSource for Noop {
    fn subscribe(&self) -> TerminalSurfaceEventStream {
        unreachable!()
    }
}

impl TerminalSurfaceOutputControl for Noop {
    fn set_state_sink(
        &self,
        _: Arc<dyn TerminalSurfaceStateSink>,
    ) -> Result<(), crate::usecase::terminal_surface::error::UsecaseError> {
        Ok(())
    }
    fn initialize(
        &self,
        _: crate::usecase::terminal_surface::output::TerminalRegistration,
    ) -> Result<(), crate::usecase::terminal_surface::error::UsecaseError> {
        Ok(())
    }
    fn subscribe_output(&self, _: &str, _: &str, _: usize) {}
    fn unsubscribe_output(&self, _: &str, _: &str) {}
    fn processed_output(&self, _: &str, _: &str, _: usize) {}
}

fn make_application(
    gateway: Arc<crate::usecase::terminal_surface::test_helpers::FakePtyGateway>,
) -> super::TerminalSurfaceApplication {
    super::TerminalSurfaceApplication::new(
        Arc::new(Noop),
        gateway,
        Arc::new(Noop),
        Arc::new(Noop),
        crate::test_support::terminal_config(""),
    )
}

#[test]
fn test_ターミナル画面_所有者概要lookup_不在とowner不整合を区別する() {
    // Given
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let gateway = Arc::new(crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new());
    let application = make_application(gateway);

    // When / Then
    assert_eq!(
        application.find_owned_summary(&owner),
        super::OwnedTerminalSummaryLookup::Absent
    );

    let mut gateway = crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new();
    gateway.surface = Some(TerminalSurface {
        session_key: owner.stable_key(),
        owner: TerminalSurfaceOwner::session(
            WorkspaceIdentity::new("/other-repo"),
            "agent-session-1",
        )
        .unwrap(),
        worktree_path: Some("/other-repo".to_string()),
        label: None,
        runtime_generation: 1.into(),
        process_state: TerminalProcessState::Running,
        checkpoint: TerminalSurfaceCheckpoint::empty(80, 24),
        latest_sequence: 0,
        last_output_at: None,
    });
    let application = make_application(Arc::new(gateway));

    assert_eq!(
        application.find_owned_summary(&owner),
        super::OwnedTerminalSummaryLookup::OwnerMismatch
    );
    assert!(matches!(
        application.get_summary(&owner),
        Err(super::UsecaseError::NotFound(_))
    ));
}

#[test]
fn test_summary系読み取りはsnapshot全量再構築を伴わない() {
    // Given
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-session-1").unwrap();
    let mut gateway = crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new();
    gateway.surface = Some(TerminalSurface {
        session_key: owner.stable_key(),
        owner: owner.clone(),
        worktree_path: Some("/repo".to_string()),
        label: None,
        runtime_generation: 1.into(),
        process_state: TerminalProcessState::Running,
        checkpoint: TerminalSurfaceCheckpoint::empty(80, 24),
        latest_sequence: 0,
        last_output_at: None,
    });
    let gateway = Arc::new(gateway);
    let application = make_application(gateway.clone());
    let (started, observed) = std::sync::mpsc::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    release.send(()).unwrap();
    *gateway.snapshot_gate.lock() = Some((started, blocked));

    // When / Then
    assert!(matches!(
        application.find_owned_summary(&owner),
        super::OwnedTerminalSummaryLookup::Found(summary)
            if summary.session_key == owner.stable_key()
    ));
    let summary = application
        .get_summary(&owner)
        .expect("summary for registered owner");
    assert_eq!(summary.session_key, owner.stable_key());
    assert!(!summary.process_state.is_exited());
    assert!(gateway.snapshot_gate.lock().is_some());
    assert_eq!(
        observed.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    );
}

#[test]
fn test_サイズ更新_別入口からも予約順を守り別terminalを待たせない() {
    // Given
    let gateway = Arc::new(crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new());
    let application = make_application(gateway.clone());
    let other_entry = application.clone();
    let owner = TerminalSurfaceOwner::workspace(WorkspaceIdentity::new("/repo")).unwrap();
    let other_owner = TerminalSurfaceOwner::workspace(WorkspaceIdentity::new("/other")).unwrap();
    let first = application.prepare_resize(owner.clone(), 40, 80);
    let second = other_entry.prepare_resize(owner.clone(), 50, 100);
    // When
    let second = std::thread::spawn(second);
    other_entry.resize(&other_owner, 20, 60).unwrap();
    assert_eq!(gateway.resizes.lock().len(), 1);
    first().unwrap();
    second.join().unwrap().unwrap();
    // Then
    assert_eq!(
        gateway
            .resizes
            .lock()
            .iter()
            .map(|(_, rows, cols)| (*rows, *cols))
            .collect::<Vec<_>>(),
        [(20, 60), (40, 80), (50, 100)]
    );
    assert!(application.resize_tails.lock().unwrap().is_empty());
}

#[test]
fn test_サイズ更新_最後の完了で待機列を解放し後続予約は保持する() {
    // Given
    let gateway = Arc::new(crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new());
    let application = make_application(gateway.clone());
    // When / Then
    for id in 0..10 {
        let owner =
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), format!("session-{id}"))
                .unwrap();
        let first = application.prepare_resize(owner.clone(), 40, 80);
        let second = application.prepare_resize(owner, 50, 100);
        first().unwrap();
        assert_eq!(application.resize_tails.lock().unwrap().len(), 1);
        second().unwrap();
        assert!(application.resize_tails.lock().unwrap().is_empty());
    }
    assert_eq!(gateway.resizes.lock().len(), 20);
}

#[test]
fn test_サイズ更新_予約の破棄と受付失敗でも待機列を解放する() {
    // Given
    let gateway = Arc::new(crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new());
    let application = make_application(gateway.clone());
    let owner = TerminalSurfaceOwner::workspace(WorkspaceIdentity::new("/repo")).unwrap();
    // When / Then
    let resize = application.prepare_resize(owner.clone(), 40, 80);
    drop(resize);
    assert!(application.resize_tails.lock().unwrap().is_empty());
    let resize = application.prepare_resize(owner, 50, 100);
    application.shutdown().unwrap();
    assert_eq!(
        resize(),
        Err(super::UsecaseError::InvalidOperation(
            "Terminal Surface runtime is shutting down".into()
        ))
    );
    assert!(application.resize_tails.lock().unwrap().is_empty());
    assert!(gateway.resizes.lock().is_empty());
}

#[test]
fn test_終了保存_停止と出力排出の失敗後も別terminalと保存へ進む() {
    crate::test_support::install_capturing_logger();
    for failures in [
        vec![],
        vec![("stop", 1)],
        vec![("drain", 1)],
        vec![("flush", 0)],
        vec![("stop", 1), ("drain", 2), ("flush", 0)],
    ] {
        // Given
        let mut gateway = crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new();
        gateway.shutdown_failures = failures.clone();
        gateway.shutdown_surfaces = (1..=3)
            .map(|generation| {
                let owner = TerminalSurfaceOwner::session(
                    WorkspaceIdentity::new("/repo"),
                    format!("session-{generation}"),
                )
                .unwrap();
                TerminalSurface {
                    session_key: owner.stable_key(),
                    owner,
                    worktree_path: Some("/repo".into()),
                    label: None,
                    runtime_generation: generation.into(),
                    process_state: TerminalProcessState::Running,
                    checkpoint: TerminalSurfaceCheckpoint::empty(80, 24),
                    latest_sequence: 0,
                    last_output_at: None,
                }
            })
            .collect();
        let gateway = Arc::new(gateway);
        let application = make_application(gateway.clone());
        // When
        let result = application.shutdown();
        // Then
        assert_eq!(result.is_err(), !failures.is_empty());
        let messages = crate::test_support::captured_error_messages()
            .into_iter()
            .filter(|message| message.contains(&gateway.shutdown_failure_id))
            .collect::<Vec<_>>();
        let expected_messages = failures
            .iter()
            .map(|(stage, generation)| {
                let context = match *stage {
                    "stop" | "drain" => format!("terminal {generation} {stage}"),
                    "flush" => "terminal checkpoint flush".into(),
                    _ => unreachable!(),
                };
                format!(
                    "application shutdown: {context} failed: {stage} failed {}",
                    gateway.shutdown_failure_id
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(messages, expected_messages);
        let mut expected = vec![("stop", 1), ("stop", 2), ("stop", 3)];
        if !failures.contains(&("stop", 1)) {
            expected.push(("drain", 1));
        }
        expected.extend([("drain", 2), ("drain", 3), ("flush", 0)]);
        assert_eq!(*gateway.shutdown_calls.lock(), expected);
    }
}

#[test]
fn test_terminal復元点_終了済みの全項目を購読用出力へ写す() {
    // Given
    let owner = crate::domain::terminal_surface::TerminalSurfaceOwner::workspace(
        crate::domain::workspace_tree::WorkspaceIdentity::new("/repo"),
    )
    .unwrap();
    let mut surface = crate::domain::terminal_surface::entities::TerminalSurface::with_checkpoint(
        1,
        owner,
        Some("Shell".into()),
        crate::domain::terminal_surface::TerminalSurfaceCheckpoint {
            replay: "replay".into(),
            sequence: 17,
            cols: 100,
            rows: 30,
        },
    );
    let expected_key = surface.session_key.clone();
    surface.mark_exited(surface.runtime_generation, Some(9));

    // When
    let output = TerminalSurfaceSnapshotDto::from(surface);

    // Then
    assert_eq!(output.session_key, expected_key);
    assert_eq!(output.replay, "replay");
    assert_eq!(output.sequence, 17);
    assert_eq!(output.cols, 100);
    assert_eq!(output.rows, 30);
    assert!(output.is_exited);
    assert_eq!(output.exit_code, Some(9));
    assert_eq!(output.label.as_deref(), Some("Shell"));
}

#[test]
fn test_terminal復元点_新規surfaceの画面の値を写す() {
    // Given
    let owner = crate::domain::terminal_surface::TerminalSurfaceOwner::workspace(
        crate::domain::workspace_tree::WorkspaceIdentity::new("/repo"),
    )
    .unwrap();
    let surface = crate::domain::terminal_surface::entities::TerminalSurface::new(
        1,
        owner,
        Some("Shell".into()),
    );
    let expected_key = surface.session_key.clone();

    // When
    let output = crate::usecase::terminal_surface::application::TerminalSurfaceStreamItem::Snapshot(
        surface.into(),
    );

    // Then
    assert!(
        matches!(output, crate::usecase::terminal_surface::application::TerminalSurfaceStreamItem::Snapshot(snapshot)
        if snapshot.session_key == expected_key && snapshot.cols == 80
        && snapshot.rows == 24 && snapshot.label.as_deref() == Some("Shell")
        && !snapshot.is_exited)
    );
}

#[test]
fn test_貼り付け_所有者の端末に渡し終了処理後は受け付けない() {
    // Given
    let gateway = Arc::new(crate::usecase::terminal_surface::test_helpers::FakePtyGateway::new());
    let application = make_application(gateway.clone());
    let owner = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session").unwrap();

    // When
    application.submit_paste(&owner, "first").unwrap();
    application.shutdown().unwrap();
    let result = application.submit_paste(&owner, "second");

    // Then
    assert!(matches!(
        result,
        Err(super::UsecaseError::InvalidOperation(_))
    ));
    assert_eq!(
        *gateway.pastes.lock(),
        [(owner.stable_key(), "first".into())]
    );
}

#[test]
fn test_端末状態_版の取得を省略したgatewayでも記録がある世代だけその版を返す() {
    use crate::domain::terminal_surface::{
        entities::TerminalProgramStatuses, ProgramStatus, ProgramStatusRecordId,
        ProgramStatusReport,
    };
    use crate::usecase::terminal_surface::test_helpers::FakePtyGateway;
    // Given
    let mut gateway = FakePtyGateway::new();
    let mut statuses = TerminalProgramStatuses::new(2.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Working,
    });
    gateway.statuses = Some(statuses);
    let application = make_application(Arc::new(gateway));
    // When
    let current = application.program_statuses_version(2);
    let missing = application.program_statuses_version(1);
    // Then
    assert_eq!(
        current,
        Some(application.program_statuses(2).unwrap().version())
    );
    assert_eq!(missing, None);
}
