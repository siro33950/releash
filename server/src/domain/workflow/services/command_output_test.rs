use super::{truncate_output, MAX_OUTPUT_SIZE};

#[test]
fn test_出力の切り詰め_上限までは保持し超過時は文字の境界で切って印を付ける() {
    // Given
    let limit = "a".repeat(MAX_OUTPUT_SIZE);
    let multibyte = "あ".repeat(MAX_OUTPUT_SIZE / "あ".len());
    for (input, expected) in [
        ("hello".to_string(), "hello".to_string()),
        (limit.clone(), limit.clone()),
        (
            "a".repeat(MAX_OUTPUT_SIZE + 100),
            format!("{limit}... (truncated)"),
        ),
        (
            "あ".repeat(MAX_OUTPUT_SIZE),
            format!("{multibyte}... (truncated)"),
        ),
    ] {
        // When
        let output = truncate_output(input);
        // Then
        assert_eq!(output, expected);
    }
}
