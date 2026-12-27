use super::*;
use crate::domain::failure::TechnicalFailureNature as N;

#[test]
fn test_失敗分類_生成元の性質を保存し判断を含めず表示する() {
    // Given
    for kind in [
        SessionOperationFailureKind::StorageUnavailable,
        SessionOperationFailureKind::PersistFailure,
    ] {
        for nature in [N::Transient, N::TimedOut, N::Cancelled, N::Other] {
            // When
            let failure = SafeOperationFailure::new(kind, nature, "reason", "id");
            // Then
            assert_eq!(failure.nature, nature);
            assert_eq!(failure.kind, kind);
            assert_eq!(failure.label.value(), "reason");
            assert_eq!(failure.correlation_id, "id");
            assert_eq!(
                failure.to_string(),
                format!("{kind:?} (nature={nature:?}, correlation_id=id): reason")
            );
        }
    }
}

#[test]
fn test_通知文_短文は保持し上限を超えると文字の境界で省略する() {
    // Given
    let raw = "あ".repeat(100);

    // When
    let short = BoundedNoticeText::label("ok");
    let long = BoundedNoticeText::label(&raw);

    // Then
    assert_eq!(short.value(), "ok");
    assert!(long.value().len() <= NOTICE_LABEL_MAX_BYTES);
    assert_eq!(long.value(), format!("{}…", "あ".repeat(52)));
}
