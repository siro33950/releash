use super::*;
use crate::adaptor::presenter::state_subscription::StateSubscriptionEvent;
use crate::test_support::state_subscription::WakeFlag;
use futures_util::{Stream, StreamExt};

#[tokio::test(start_paused = true)]
async fn test_古いterminal寸法_初回の復元要求だけ待機者へ通知する() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Waker};

    // Given
    let generic = Arc::new(StateSubscriptionPresenter::new());
    let presenter = Arc::new(TerminalSubscriptionPresenter::new(&generic));
    presenter
        .initialize(&crate::test_support::state_subscription::registration(
            "session", "/repo", None, 1, 2,
        ))
        .unwrap();
    generic.open("waiting".into()).unwrap();
    let mut stream = Box::pin(generic.stream("waiting".into(), (), |_, _| {}));
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Ready)
    ));
    let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
    let waker = Waker::from(flag.clone());
    assert!(stream
        .as_mut()
        .poll_next(&mut Context::from_waker(&waker))
        .is_pending());
    let old_resize = TerminalSurfaceOutputEvent::Resize {
        session_key: "session".into(),
        cols: 80,
        rows: 24,
        sequence: 1,
    };

    // When
    TerminalSurfaceStateSink::publish(
        presenter.as_ref(),
        &crate::test_support::state_subscription::registration("session", "/repo", None, 1, 2),
        old_resize.clone(),
    );
    // Then
    assert!(flag.0.swap(false, Ordering::SeqCst));
    assert!(stream
        .as_mut()
        .poll_next(&mut Context::from_waker(&waker))
        .is_pending());
    TerminalSurfaceStateSink::publish(
        presenter.as_ref(),
        &crate::test_support::state_subscription::registration("session", "/repo", None, 1, 2),
        old_resize,
    );
    assert!(!flag.0.load(Ordering::SeqCst));
    TerminalSurfaceStateSink::publish(
        presenter.as_ref(),
        &crate::test_support::state_subscription::registration("session", "/repo", None, 1, 2),
        TerminalSurfaceOutputEvent::Exit {
            state: crate::domain::terminal_surface::TerminalShellState {
                cwd: None,
                has_foreground_process: false,
            },
            session_key: "session".into(),
            runtime_generation: 1,
            exit_code: Some(0),
            sequence: 1,
        },
    );
    assert!(!flag.0.load(Ordering::SeqCst));
}

#[test]
fn test_terminal読取失敗_失敗では番号を維持し次の出力で進める() {
    // Given
    let presenter = TerminalSubscriptionPresenter::new(&StateSubscriptionPresenter::new());
    let target = SubscriptionTarget::from_parts("terminal", &["/repo"]).unwrap();
    let version = Version {
        epoch: "terminal".into(),
        sequence: 4,
    };
    presenter
        .runtime
        .update(|state| state.register_delta(&target.to_string(), version.clone(), 1024))
        .unwrap();
    // When
    presenter
        .publish_failure(
            &target,
            StateReadError::from_error(SubscriptionError::SnapshotRequired),
        )
        .unwrap();
    // Then
    assert_eq!(
        presenter
            .runtime
            .inspect(|state| state.current_version(&target.to_string())),
        Some(version)
    );
    // When
    let next = Version {
        epoch: "terminal".into(),
        sequence: 5,
    };
    let value = crate::adaptor::presenter::state_subscription_wire::payload(
        &StateValue::TerminalStartupCommand(String::new()),
    )
    .unwrap();
    presenter
        .runtime
        .update(|state| {
            state
                .publish_delta(
                    &target.to_string(),
                    next.clone(),
                    PublishedState::from(value),
                    1,
                    true,
                )
                .map(|_| true)
        })
        .unwrap();
    // Then
    assert_eq!(
        presenter
            .runtime
            .inspect(|state| state.current_version(&target.to_string())),
        Some(next)
    );
}
