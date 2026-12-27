use super::*;
use crate::domain::comment::{Metadata, MetadataValue::*};

#[test]
fn test_追記の保存_型を保って復元し旧記録では空にする() {
    // Given
    let metadata: Metadata = [
        ("a".into(), Text("3".into())),
        ("b".into(), Boolean(false)),
        ("c".into(), Integer(i64::MIN)),
    ]
    .into_iter()
    .collect();
    let event = ReviewEvent::CommentAppended {
        event_id: "e".into(),
        thread_id: "t".into(),
        comment_id: "c".into(),
        actor: ReviewActor::human(),
        content: "reply".into(),
        metadata: metadata.clone(),
        at: 1.0,
    };
    // When
    let mut json = serde_json::to_value(StoredReviewEvent::from(&event)).unwrap();
    let restore = |value| {
        let stored: StoredReviewEvent = serde_json::from_value(value).unwrap();
        let ReviewEvent::CommentAppended { metadata, .. } = ReviewEvent::from(stored) else {
            panic!("expected append")
        };
        metadata
    };
    let current = restore(json.clone());
    json.as_object_mut().unwrap().remove("metadata");
    let legacy = restore(json);
    // Then
    assert_eq!(current, metadata);
    assert_eq!(legacy, Metadata::default());
}

#[test]
fn test_スレッド作成の保存_投稿者が人ならセッションはnullでエージェントなら識別子を保持する() {
    for (actor, expected) in [
        (ReviewActor::human(), serde_json::Value::Null),
        (
            ReviewActor::provider_agent("codex".into(), Some("secret-session".into())),
            serde_json::json!("secret-session"),
        ),
    ] {
        // Given
        let event = ReviewEvent::ThreadCreated {
            event_id: "event".into(),
            thread_id: "thread".into(),
            comment_id: "comment".into(),
            actor,
            target: ReviewTarget {
                file_path: None,
                line_number: None,
                end_line: None,
                side: None,
                end_side: None,
            },
            content: "Claim".into(),
            metadata: Default::default(),
            at: 1.0,
        };
        // When
        let stored = serde_json::to_value(StoredReviewEvent::from(&event)).unwrap();
        // Then
        assert_eq!(stored["actor"].get("sessionId"), Some(&expected));
    }
}
