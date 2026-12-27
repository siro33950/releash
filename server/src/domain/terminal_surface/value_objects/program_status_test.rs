use super::*;

#[test]
fn test_記録名_全体と階層の長さと階層数と文字種を検査する() {
    // Given
    let limit = [
        "a".repeat(32),
        "b".repeat(32),
        "c".repeat(32),
        "d".repeat(29),
    ]
    .join("/");
    for (id, valid) in [
        (limit.as_str(), true),
        (&format!("{limit}a"), false),
        ("1/2/3/4/5/6/7/8", true),
        ("1/2/3/4/5/6/7/8/9", false),
        ("0Z_.,+=-/a", true),
        ("", false),
        ("/a", false),
        ("a/", false),
        ("a//b", false),
        ("a b", false),
        ("x:1", false),
        ("あ", false),
        (&"a".repeat(33), false),
    ] {
        // When
        let result = ProgramStatusRecordId::parse(id);
        // Then
        assert_eq!(result.is_ok(), valid, "{id}");
    }
}
