use super::*;

#[test]
fn test_patch生成_改行なしと特殊なpathを保持する() {
    // Given
    let selected = Hunk {
        old_start: 1,
        old_lines: 1,
        new_start: 1,
        new_lines: 1,
        lines: vec!["-old".into(), "+new".into()],
    };
    // When
    let value = patch("file\tname", &[selected], "old", "new");
    // Then
    assert!(value.starts_with("--- \"a/file\\tname\"\n"));
    assert_eq!(value.matches("\\ No newline at end of file").count(), 2);
}
