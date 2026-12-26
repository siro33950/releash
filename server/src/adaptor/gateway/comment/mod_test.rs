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
