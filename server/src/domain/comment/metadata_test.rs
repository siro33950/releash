use super::{Metadata, MetadataValue::*};

#[test]
fn test_メタ情報_同じキーは最後の値を採り指定したキーだけ上書きする() {
    // Given
    let current: Metadata = [
        ("b".into(), Boolean(true)),
        ("a".into(), Integer(1)),
        ("a".into(), Integer(3)),
    ]
    .into_iter()
    .collect();
    let written: Metadata = [
        ("a".into(), Text("3".into())),
        ("c".into(), Integer(i64::MIN)),
    ]
    .into_iter()
    .collect();
    // When
    let mut applied = current.clone();
    applied.apply(&written);
    // Then
    assert_eq!(
        current.iter().collect::<Vec<_>>(),
        [("a", &Integer(3)), ("b", &Boolean(true))]
    );
    assert_eq!(
        applied.iter().collect::<Vec<_>>(),
        [
            ("a", &Text("3".into())),
            ("b", &Boolean(true)),
            ("c", &Integer(i64::MIN))
        ]
    );
    assert!(applied.satisfies(&written));
    assert!(!applied.satisfies(&current));
    assert!(!written.satisfies(&applied));
    assert!(applied.satisfies(&Metadata::default()));
}

#[test]
fn test_書き込み上限_キーと文字列の合計が上限までなら受け付け一バイト超で拒否する() {
    // Given
    let values = |suffix: &str| {
        [
            (
                "鍵".into(),
                Text(format!("{}{}", "あ".repeat(21843), suffix)),
            ),
            ("on".into(), Boolean(false)),
            ("id".into(), Integer(i64::MIN)),
        ]
        .into_iter()
        .collect::<Metadata>()
    };
    let limit = values("");
    let over = values("x");
    // When
    let accepted = limit.validate_written();
    let rejected = over.validate_written();
    // Then
    assert!(accepted.is_ok());
    assert!(matches!(rejected, Err(super::Error::InvalidInput(_))));
}
