use super::*;

#[test]
fn test_メタ情報入力_オブジェクト以外と不正な値を含む書き込みを拒否する() {
    // Given
    for raw in [
        "",
        "null",
        "[]",
        "3",
        "{",
        "{}{}",
        r#"{"x":-0.0}"#,
        r#"{"x":-0e0}"#,
        r#"{"a":1,"b":{}}"#,
        r#"{"a":1,"b":[]}"#,
        r#"{"a":1,"b":null}"#,
        r#"{"a":1,"b":3.0}"#,
        r#"{"a":1,"b":9223372036854775808}"#,
        r#"{"a":1,"b":-9223372036854775809}"#,
        r#"{"a":null,"a":1}"#,
    ] {
        // When
        let result = parse_metadata(Some(raw));
        // Then
        assert!(result.is_err(), "{raw}");
    }
}

#[test]
fn test_メタ情報入力_負のゼロは整数のゼロとして読み省略時は空になる() {
    // Given
    let raw = r#"{"rank":-0}"#;
    // When
    let parsed = parse_metadata(Some(raw)).unwrap();
    let omitted = parse_metadata(None).unwrap();
    // Then
    assert_eq!(
        parsed.iter().collect::<Vec<_>>(),
        [("rank", &crate::domain::comment::MetadataValue::Integer(0))]
    );
    assert_eq!(omitted, Default::default());
}
