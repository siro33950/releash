use super::*;
use std::time::Duration;

fn delayed_tab(
    session: wire::SessionTabSession,
    delay: tokio::time::Sleep,
) -> SessionTabSubscription {
    let events = futures_util::stream::once(async move {
        delay.await;
        let tab = wire::SessionTabSnapshot {
            session: Some(session),
            node: None,
        };
        let payload = wire::StatePayload {
            value: Some(wire::state_payload::Value::SessionTab(tab)),
        };
        crate::adaptor::presenter::connect_wire::to_rpc(&wire::OpenStateStreamResponse {
            subscription_id: "agent".into(),
            event: Some(wire::open_state_stream_response::Event::Snapshot(payload)),
        })
    })
    .chain(futures_util::stream::pending());
    SessionTabSubscription(Box::pin(events))
}

#[tokio::test(start_paused = true)]
async fn test_会話の起動待ち_途中で待機中の配信が届いても開始から十秒で打ち切る() {
    // Given
    let mut tab = delayed_tab(
        wire::SessionTabSession {
            item: Some(wire::AgentSessionItemDto {
                availability: Some(wire::AgentSessionAvailability::Paused as i32),
                ..Default::default()
            }),
            access: Some(wire::session_tab_session::Access::Pending(
                Default::default(),
            )),
        },
        tokio::time::sleep(Duration::from_secs(6)),
    );
    let start = tokio::time::Instant::now();
    // When
    let result = tab.wait_ready().await;
    // Then
    assert_eq!(
        result.unwrap_err(),
        "session readiness timed out: last access Pending"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn test_会話の削除待ち_途中で配信が届いても開始から十秒で打ち切る() {
    // Given
    let mut tab = delayed_tab(open_session(), tokio::time::sleep(Duration::from_secs(6)));
    let start = tokio::time::Instant::now();
    // When
    let result = tab.wait_removed().await;
    // Then
    assert_eq!(
        result.unwrap_err(),
        "timed out waiting for AgentSession removal: last state present"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(10));
}

fn bookmark_then_change(session: Option<wire::SessionTabSession>) -> SessionTabSubscription {
    use wire::open_state_stream_response::Event;
    let tab = wire::SessionTabSnapshot {
        session,
        node: None,
    };
    let payload = wire::StatePayload {
        value: Some(wire::state_payload::Value::SessionTab(tab)),
    };
    let events = [
        Event::Bookmark(wire::Unit {}),
        Event::Change(wire::StateChange {
            payload: Some(payload),
        }),
    ];
    SessionTabSubscription(Box::pin(futures_util::stream::iter(
        events.into_iter().map(|event| {
            crate::adaptor::presenter::connect_wire::to_rpc(&wire::OpenStateStreamResponse {
                subscription_id: "agent".into(),
                event: Some(event),
            })
        }),
    )))
}

fn open_session() -> wire::SessionTabSession {
    wire::SessionTabSession {
        item: Some(wire::AgentSessionItemDto {
            availability: Some(wire::AgentSessionAvailability::Open as i32),
            ..Default::default()
        }),
        access: Some(wire::session_tab_session::Access::Ready(Default::default())),
    }
}

#[tokio::test]
async fn test_会話タブの購読_ブックマークを読み飛ばし次の変更を返す() {
    // Given
    let archived = wire::SessionTabSession {
        item: Some(wire::AgentSessionItemDto {
            availability: Some(wire::AgentSessionAvailability::Archived as i32),
            ..Default::default()
        }),
        access: Some(wire::session_tab_session::Access::Archived(
            Default::default(),
        )),
    };
    let mut tab = bookmark_then_change(Some(archived.clone()));
    // When
    let result = tab.next().await;
    // Then
    assert_eq!(result, Ok(archived));
}

#[tokio::test]
async fn test_会話タブの購読_会話が削除されたら以前の状態を返さない() {
    // Given
    let mut tab = bookmark_then_change(None);
    // When
    let result = tab.next().await;
    // Then
    assert_eq!(result.unwrap_err(), "missing session");
}

#[tokio::test(start_paused = true)]
async fn test_購読の期限切れ_最後に届いたブックマークと待っていた対象を報告する() {
    // Given
    let events = || {
        let bookmark =
            crate::adaptor::presenter::connect_wire::to_rpc(&wire::OpenStateStreamResponse {
                subscription_id: "test".into(),
                event: Some(wire::open_state_stream_response::Event::Bookmark(
                    wire::Unit {},
                )),
            });
        futures_util::stream::iter([bookmark]).chain(futures_util::stream::pending())
    };
    let mut tab = SessionTabSubscription(Box::pin(events()));
    let mut pane = WorkspacePaneSubscription(Box::pin(events()));
    // When
    let session = tab.next().await;
    let failure = tokio::spawn(async move { pane.change().await })
        .await
        .unwrap_err();
    // Then
    assert_eq!(
        session.unwrap_err(),
        "waiting for session tab, last state: bookmark"
    );
    let panic = failure.into_panic();
    assert_eq!(
        panic.downcast_ref::<String>().unwrap(),
        "waiting for workspace pane (initial: false), last state: bookmark"
    );
}
