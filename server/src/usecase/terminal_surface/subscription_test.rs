use super::*;
use crate::usecase::terminal_surface::test_helpers::subscription::*;
#[test]
fn test_terminalのclient管理_二重openを拒否し閉じた購読の処理報告を拒否する() {
    // Given
    let usecase = TerminalSubscriptionUsecase::new(
        Arc::new(FakeOutput::default()),
        None,
        crate::test_support::state_subscription::terminal_driver(),
    );

    usecase.open_client("client".into()).unwrap();
    // When / Then
    assert_eq!(
        usecase.open_client("client".into()),
        Err(SubscriptionError::AlreadyExists)
    );
    usecase.close_client("client");
    let error = usecase.terminal_processed("client", 5000).unwrap_err();
    assert!(matches!(
        error.source,
        StateReadFailure::TerminalSubscriptionEnded
    ));
    assert_eq!(error.message, "Terminal subscription ended");
    usecase.open_client("client".into()).unwrap();
    usecase.schedule_terminal_refresh(
        vec!["client".into()],
        SubscriptionTarget::TerminalStartupCommand,
    );
    assert!(usecase.terminal_resets.lock().is_empty());
    assert_eq!(usecase.test_worker_count(), 0);
}

#[test]
fn test_terminal停止_購読者が全員止まれば対象のreset記録とworkerを消す() {
    // Given
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(output.clone(), None, requests);

    let target = SubscriptionTarget::from_parts("terminal", &["/repo"]).unwrap();
    usecase.open_client("client".into()).unwrap();
    usecase
        .clients
        .lock()
        .get_mut("client")
        .unwrap()
        .insert(target.clone(), vec!["input".into()]);
    usecase
        .terminal_resets
        .lock()
        .insert(target.clone(), HashSet::from(["client".into()]));
    usecase.schedule_terminal_refresh(vec![], target.clone());
    let mut request = receiver.try_recv().unwrap();
    // When
    usecase
        .stop_delivery(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .unwrap();
    // Then
    assert_ended(&usecase, "client", &target, "input");
    assert!(!usecase.terminal_resets.lock().contains_key(&target));
    assert_eq!(usecase.test_worker_count(), 0);
    assert!(matches!(
        request.cancelled.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Closed)
    ));
    // Given / When: a failed worker has already removed itself.
    usecase
        .terminal_resets
        .lock()
        .insert(target.clone(), HashSet::from(["client".into()]));
    usecase
        .stop_delivery(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .unwrap();
    // Then
    assert!(!usecase.terminal_resets.lock().contains_key(&target));
}

#[test]
fn test_terminal作り直し予約_駆動部が終了したら失敗を配信する() {
    // Given
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        None,
        tokio::sync::mpsc::unbounded_channel().0,
    );
    let target = SubscriptionTarget::from_parts("terminal", &["/repo"]).unwrap();
    // When
    usecase.schedule_terminal_refresh(vec!["client".into()], target);
    // Then
    assert_eq!(usecase.test_worker_count(), 0);
    let failures = output.failures.lock();
    assert_eq!(failures.len(), 1);
    assert!(
        matches!(&failures[0].source, StateReadFailure::Subscription(error)
        if **error == SubscriptionError::StreamEnded)
    );
}

#[test]
fn test_terminal作り直し予約_異常終了したworkerを再登録する() {
    // Given
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let usecase = TerminalSubscriptionUsecase::new(Arc::new(FakeOutput::default()), None, requests);
    let target = SubscriptionTarget::from_parts("terminal", &["/repo"]).unwrap();
    usecase.schedule_terminal_refresh(vec!["client".into()], target.clone());
    drop(receiver.try_recv().unwrap());
    // When
    usecase.schedule_terminal_refresh(vec!["client".into()], target.clone());
    // Then
    let request = receiver.try_recv().unwrap();
    assert_eq!(request.target, target);
    assert_eq!(usecase.test_worker_count(), 1);
    assert!(!usecase.workers.lock()[&target].is_closed());
}

#[test]
fn test_terminal作り直し予約_一つのworkerで追加clientのresetも併合する() {
    // Given
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let usecase = TerminalSubscriptionUsecase::new(Arc::new(FakeOutput::default()), None, requests);
    let target = SubscriptionTarget::from_parts("terminal", &["/repo"]).unwrap();
    usecase.schedule_terminal_refresh(vec!["first".into()], target.clone());
    let request = receiver.try_recv().unwrap();
    // When
    usecase.schedule_terminal_refresh(vec!["second".into()], target.clone());
    // Then
    assert_eq!(request.target, target);
    assert!(matches!(
        receiver.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    assert_eq!(usecase.test_worker_count(), 1);
    assert!(!usecase.workers.lock()[&target].is_closed());
    assert_eq!(
        usecase.terminal_resets.lock()[&target],
        HashSet::from(["first".into(), "second".into()])
    );
}

fn resizable_terminal(
    gateway: Arc<crate::usecase::terminal_surface::test_helpers::FakePtyGateway>,
) -> Arc<super::super::application::TerminalSurfaceApplication> {
    let hub =
        Arc::new(crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::new());
    Arc::new(super::super::application::TerminalSurfaceApplication::new(
        Arc::new(crate::usecase::test_helpers::NoopPerformance),
        gateway,
        Arc::new(
            crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(
                hub.event_sender(),
            ),
        ),
        hub,
        crate::test_support::terminal_config(""),
    ))
}

#[tokio::test]
async fn test_端末サイズ更新_寸法が変わったときだけ再送を要求する() {
    use crate::usecase::terminal_surface::test_helpers::{workspace_owner, FakePtyGateway};
    // Given
    let owner = workspace_owner("/repo");
    let gateway = Arc::new(FakePtyGateway::new());
    let output = Arc::new(FakeOutput::default());
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(resizable_terminal(gateway.clone())),
        requests,
    );
    for _ in 0..2 {
        // When
        usecase.prepare_resize(owner.clone(), 30, 100).unwrap()().unwrap();
        // Then
        assert_eq!(
            gateway.resizes.lock().as_slice(),
            [(owner.stable_key(), 30, 100)]
        );
        assert_eq!(
            output.required.lock().as_slice(),
            [SubscriptionTarget::Terminal(owner.clone())]
        );
        assert!(matches!(
            receiver.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }
}

async fn snapshot_shell_state(
    state: Option<crate::domain::terminal_surface::TerminalShellState>,
    exited: bool,
) -> super::super::application::TerminalSurfaceSnapshotDto {
    use crate::usecase::terminal_surface::test_helpers::{workspace_owner, FakePtyGateway};
    // Given
    let owner = workspace_owner("/repo");
    let mut gateway = FakePtyGateway::new();
    gateway.surface = Some(
        crate::domain::terminal_surface::entities::TerminalSurface::new(1, owner.clone(), None),
    );
    if exited {
        gateway
            .surface
            .as_mut()
            .unwrap()
            .mark_exited(1.into(), Some(0))
            .unwrap();
    }
    gateway.shell_state = state;
    let terminal = resizable_terminal(Arc::new(gateway));
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );
    // When
    usecase
        .refresh_terminal(&SubscriptionTarget::Terminal(owner))
        .await
        .unwrap();
    let values = output.snapshots.lock();
    let StateValue::Terminal(TerminalSurfaceStreamItem::Snapshot(snapshot)) = &values[0].2 else {
        panic!("snapshot expected")
    };
    snapshot.clone()
}

#[tokio::test]
async fn test_端末の画面_シェル状態の有無をそのまま配信する() {
    // Given
    let state = crate::domain::terminal_surface::TerminalShellState {
        cwd: Some("/next".into()),
        has_foreground_process: true,
    };
    for expected in [Some(state), None] {
        // When
        let snapshot = snapshot_shell_state(expected.clone(), false).await;
        // Then
        assert_eq!(snapshot.shell_state, expected);
    }
}

#[tokio::test]
async fn test_terminal_snapshot_終了後の前面処理無しの状態を配信する() {
    // Given
    let mut status = crate::domain::terminal_surface::entities::TerminalShellStatus::default();
    status.observe(None, false, "/last".into(), true);
    status.mark_exited();
    // When
    let snapshot = snapshot_shell_state(status.latest(), true).await;
    // Then
    assert!(snapshot.is_exited);
    assert_eq!(snapshot.exit_code, Some(0));
    assert_eq!(
        snapshot.shell_state,
        Some(crate::domain::terminal_surface::TerminalShellState {
            cwd: Some("/last".into()),
            has_foreground_process: false,
        })
    );
}

#[tokio::test]
async fn test_terminal入力識別子_明示した購読識別子で開始する() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, _, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    // When
    usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await
        .unwrap();
    // Then
    assert_eq!(
        usecase.test_input_id("client", &target).as_deref(),
        Some("input")
    );
    gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .unwrap();
}

#[tokio::test]
async fn test_terminal開始_配信登録前の停止を検出し全登録を戻す() {
    // Given
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(12);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    let stopped = usecase.clone();
    let stopping_target = target.clone();
    let stopping_output = output.clone();
    *gateway.before_output_order.lock() = Some(Box::new(move || {
        stopped
            .stop_delivery(
                "client",
                &stopping_target,
                "input",
                &FakeDelivery {
                    output: &stopping_output,
                    client: "client",
                    target: &stopping_target,
                    input: "input",
                },
            )
            .unwrap()
    }));
    // When
    let result = usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await;
    // Then
    assert!(
        matches!(result.unwrap_err().source, StateReadFailure::Subscription(error) if *error == SubscriptionError::StreamEnded)
    );
    assert_ended(&usecase, "client", &target, "input");
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    assert!(gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .is_err());
    assert_eq!(*output.starts.lock(), 1);
    assert_eq!(*output.stops.lock(), 2);
}

#[tokio::test]
async fn test_terminal開始_出力順序区間後の停止を検出し二重解除できる() {
    // Given
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(12);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    let stopped = usecase.clone();
    let stopping_target = target.clone();
    let stopping_hub = hub.clone();
    let session = surface.session_key.clone();
    let stopping_output = output.clone();
    *gateway.after_output_order.lock() = Some(Box::new(move || {
        assert!(stopping_hub.test_subscribed(&session, "client"));
        assert_eq!(stopping_output.subscribed.lock().len(), 1);
        stopped
            .stop_delivery(
                "client",
                &stopping_target,
                "input",
                &FakeDelivery {
                    output: &stopping_output,
                    client: "client",
                    target: &stopping_target,
                    input: "input",
                },
            )
            .unwrap();
    }));
    // When
    let result = usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await;
    // Then
    assert!(
        matches!(result.unwrap_err().source, StateReadFailure::Subscription(error) if *error == SubscriptionError::StreamEnded)
    );
    assert_ended(&usecase, "client", &target, "input");
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    assert!(gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .is_err());
    assert_eq!(*output.stops.lock(), 2);
}

#[tokio::test]
async fn test_terminal開始_世代の再作成時は新しい出力順序で開始し直す() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, _, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner.clone());
    usecase.open_client("client".into()).unwrap();
    let recreated =
        crate::domain::terminal_surface::entities::TerminalSurface::new(2, surface.owner, None);
    let replacement = gateway.clone();
    *gateway.before_output_order.lock() = Some(Box::new(move || {
        replacement.remove_surface(1).unwrap();
        replacement.insert_surface(recreated);
    }));
    // When
    usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await
        .unwrap();
    // Then
    assert_eq!(*output.starts.lock(), 1);
    assert_eq!(
        usecase.test_input_id("client", &target).as_deref(),
        Some("input")
    );
    gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .unwrap();
}

#[tokio::test]
async fn test_terminal開始_順序区間内の世代変化でも新しい世代で開始する() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, _, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner.clone());
    usecase.open_client("client".into()).unwrap();
    let recreated =
        crate::domain::terminal_surface::entities::TerminalSurface::new(2, surface.owner, None);
    let replacement = gateway.clone();
    *gateway.during_output_order.lock() = Some(Box::new(move || {
        replacement.remove_surface(1).unwrap();
        replacement.insert_surface(recreated);
    }));
    // When
    usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await
        .unwrap();
    // Then
    assert_eq!(*output.starts.lock(), 1);
    assert_eq!(
        usecase.test_input_id("client", &target).as_deref(),
        Some("input")
    );
}

#[tokio::test]
async fn test_terminal開始失敗_summary取得失敗で記録と配信を戻す() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    let removed = gateway.clone();
    *gateway.during_output_order.lock() = Some(Box::new(move || {
        removed.remove_surface(1).unwrap();
    }));
    // When
    assert!(usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input"
            }
        )
        .await
        .is_err());
    // Then
    assert_ended(&usecase, "client", &target, "input");
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
    assert_eq!(*output.starts.lock(), 0);
    assert_eq!(*output.stops.lock(), 1);
    assert!(gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .is_err());
}

#[tokio::test]
async fn test_terminal開始失敗_配信の失敗で記録と出力購読を戻す() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.start_error.lock() = Some(SubscriptionError::UnknownTarget);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    // When
    let error = usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await
        .unwrap_err();
    // Then
    assert!(
        matches!(error.source, StateReadFailure::Subscription(error) if *error == SubscriptionError::UnknownTarget)
    );
    assert_ended(&usecase, "client", &target, "input");
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
    assert_eq!(*output.stops.lock(), 1);
    assert!(gateway
        .write_attached(&surface.session_key, "input", 1, "input")
        .is_err());
}

#[tokio::test]
async fn test_terminal処理報告_購読中の流量制御へ渡し停止後は拒む() {
    // Given
    let (terminal, _, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(6000);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );

    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .await
        .unwrap();
    // When
    usecase.terminal_processed("input", 5000).unwrap();
    // Then
    assert_eq!(
        hub.test_pending_amount(&surface.session_key, "client"),
        Some(1000)
    );
    usecase
        .stop_delivery(
            "client",
            &target,
            "input",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "input",
            },
        )
        .unwrap();
    assert_ended(&usecase, "client", &target, "input");
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
}

#[tokio::test]
async fn test_terminal処理報告_同じclientの購読が複数でも量は最後の購読の報告だけで引く() {
    // Given
    let (terminal, _, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(6000);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );
    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    for input in ["first", "second"] {
        usecase
            .start_subscription(
                "client",
                &target,
                input,
                &FakeDelivery {
                    output: &output,
                    client: "client",
                    target: &target,
                    input,
                },
            )
            .await
            .unwrap();
    }
    // When
    usecase.terminal_processed("first", 5000).unwrap();
    assert_eq!(
        hub.test_pending_amount(&surface.session_key, "client"),
        Some(6000)
    );
    usecase.terminal_processed("second", 5000).unwrap();
    // Then
    assert_eq!(
        hub.test_pending_amount(&surface.session_key, "client"),
        Some(1000)
    );
}

#[tokio::test]
async fn test_terminal作り直し失敗_失敗を配信してworkerを消す() {
    // Given
    use crate::usecase::terminal_surface::test_helpers::FakePtyGateway;
    let (_, _, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let mut gateway = FakePtyGateway::new();
    gateway.surface = Some(surface.clone());
    *gateway.snapshot_unavailable.lock() = true;
    let terminal = crate::test_support::state_subscription::terminal_application_with_gateway(
        Arc::new(gateway),
        hub,
    );
    let output = Arc::new(FakeOutput::default());
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let usecase = TerminalSubscriptionUsecase::new(output.clone(), Some(terminal), requests);
    // When
    usecase.schedule_terminal_refresh(
        vec!["client".into()],
        SubscriptionTarget::Terminal(surface.owner),
    );
    let request = receiver.try_recv().unwrap();
    assert!(!usecase.refresh_terminal_once(&request.target).await);
    assert_eq!(usecase.test_worker_count(), 0);
    // Then
    assert!(output.snapshots.lock().is_empty());
    let failures = output.failures.lock();
    assert_eq!(failures.len(), 1);
    assert!(failures[0].message.contains("snapshot unavailable"));
}

#[tokio::test]
async fn test_terminal切断_閉じたclientをreset記録から消し残る購読者を保持する() {
    // Given
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let (requests, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(6000);
    let usecase = TerminalSubscriptionUsecase::new(output.clone(), Some(terminal), requests);

    let target = SubscriptionTarget::Terminal(surface.owner);
    for client in ["closed", "active"] {
        usecase.open_client(client.into()).unwrap();
        usecase
            .start_subscription(
                client,
                &target,
                client,
                &FakeDelivery {
                    output: &output,
                    client,
                    target: &target,
                    input: client,
                },
            )
            .await
            .unwrap();
    }
    reset_clients(&usecase).lock().insert(
        target.clone(),
        HashSet::from(["closed".into(), "active".into()]),
    );
    usecase.schedule_terminal_refresh(vec![], target.clone());
    let mut request = receiver.recv().await.unwrap();
    // When
    usecase.close_client("closed");
    // Then
    assert_ended(&usecase, "closed", &target, "closed");
    assert!(!hub.test_subscribed(&surface.session_key, "closed"));
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    assert!(gateway
        .write_attached(&surface.session_key, "closed", 1, "input")
        .is_err());
    assert_eq!(
        reset_clients(&usecase).lock()[&target],
        HashSet::from(["active".into()])
    );
    assert_eq!(usecase.test_worker_count(), 1);
    assert!(matches!(
        request.cancelled.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));
    // When
    usecase.close_client("active");
    // Then
    assert_ended(&usecase, "active", &target, "active");
    assert!(!hub.test_subscribed(&surface.session_key, "active"));
    assert!(reset_clients(&usecase).lock().is_empty());
    assert_eq!(usecase.test_worker_count(), 0);
    assert!(matches!(
        request.cancelled.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Closed)
    ));
}

#[tokio::test]
async fn test_terminal購読共有_片方の停止で出力と新しい入力の宛先を外さない() {
    // Given
    use crate::domain::terminal_surface::gateway::TerminalSurfaceGateway;
    let (terminal, gateway, hub, surface) =
        crate::test_support::state_subscription::terminal_application_fixture();
    let output = Arc::new(FakeOutput::default());
    *output.pending.lock() = Some(12);
    let usecase = TerminalSubscriptionUsecase::new(
        output.clone(),
        Some(terminal),
        crate::test_support::state_subscription::terminal_driver(),
    );
    let target = SubscriptionTarget::Terminal(surface.owner);
    usecase.open_client("client".into()).unwrap();
    usecase
        .start_subscription(
            "client",
            &target,
            "x",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "x",
            },
        )
        .await
        .unwrap();
    usecase
        .start_subscription(
            "client",
            &target,
            "y",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "y",
            },
        )
        .await
        .unwrap();
    assert!(gateway
        .write_attached(&surface.session_key, "x", 0, "old")
        .is_err());
    // When
    usecase
        .stop_delivery(
            "client",
            &target,
            "x",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "x",
            },
        )
        .unwrap();
    // Then
    assert!(hub.test_subscribed(&surface.session_key, "client"));
    assert_eq!(output.subscribed.lock().len(), 1);
    gateway
        .write_attached(&surface.session_key, "y", 1, "new")
        .unwrap();
    usecase.terminal_processed("y", 5000).unwrap();
    usecase
        .stop_delivery(
            "client",
            &target,
            "y",
            &FakeDelivery {
                output: &output,
                client: "client",
                target: &target,
                input: "y",
            },
        )
        .unwrap();
    assert!(!hub.test_subscribed(&surface.session_key, "client"));
    assert!(output.subscribed.lock().is_empty());
    assert!(gateway
        .write_attached(&surface.session_key, "y", 2, "stopped")
        .is_err());
}

#[tokio::test]
async fn test_terminal対象なし_購読開始とsnapshot読取と配信でnot_foundを保持する() {
    use crate::adaptor::presenter::connect::ConnectFailure;
    use crate::adaptor::presenter::state_subscription::{PublishedState, StateSubscriptionEvent};
    use crate::infrastructure::state_subscription::Event;
    use crate::usecase::state_subscription::{
        StateReadFailure, StateSubscriptionUsecase, SubscriptionTarget,
    };
    use crate::usecase::terminal_surface::error::UsecaseError;
    use crate::usecase::terminal_surface::output::TerminalSurfaceStateSink;
    use crate::usecase::terminal_surface::subscription::TerminalSubscriptionOutput;
    use crate::usecase::terminal_surface::test_helpers::{workspace_owner, FakePtyGateway};
    use futures_util::StreamExt;
    // Given
    let terminal = resizable_terminal(Arc::new(FakePtyGateway::new()));
    let subscriptions = StateSubscriptionUsecase::new(
        vec![],
        crate::test_support::state_subscription::read_driver(),
    )
    .with_terminal(terminal.clone());
    let presenter = subscriptions.test_presenter().unwrap();
    let mut stream = Box::pin(subscriptions.open("client".into()).unwrap());
    stream.next().await;
    let target = SubscriptionTarget::Terminal(workspace_owner("/repo"));
    // When
    let start = subscriptions
        .deps()
        .start_subscription("client", &target, "input")
        .await
        .unwrap_err();
    let snapshot = subscriptions
        .terminal
        .refresh_terminal(&target)
        .await
        .unwrap_err();
    // Then
    for error in [&start, &snapshot] {
        assert!(
            matches!(&error.source, StateReadFailure::Terminal(inner) if matches!(**inner, UsecaseError::NotFound(_)))
        );
        assert_eq!(error.connect_code(), connectrpc::ErrorCode::NotFound);
    }
    presenter
        .initialize(&crate::test_support::state_subscription::registration(
            "key", "/repo", None, 1, 0,
        ))
        .unwrap();
    presenter.publish_failure(&target, snapshot).unwrap();
    let delivery = subscriptions
        .usecase
        .test_presenter()
        .unwrap()
        .reserve_delivery("client", "input", &target.to_string())
        .unwrap();
    crate::usecase::state_subscription::StateSubscriptionDelivery::start(&delivery).unwrap();
    let event = stream.next().await.unwrap();
    assert!(
        matches!(event, StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))
        if matches!(&*value, PublishedState::Failure(failure) if failure.code == connectrpc::ErrorCode::NotFound.grpc_code() as i32))
    );
}
