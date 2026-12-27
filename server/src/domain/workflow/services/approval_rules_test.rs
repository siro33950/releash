pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_任意のコメント_空を受け入れ上限超過を拒否する() {
        // Given
        let limit = "あ".repeat(MAX_APPROVAL_COMMENT_CHARS);
        for value in [None, Some(""), Some(limit.as_str())] {
            // When / Then
            assert_eq!(
                validate_optional_comment_text(value, "Approve comment"),
                Ok(())
            );
        }
        let over = "a".repeat(MAX_APPROVAL_COMMENT_CHARS + 1);
        assert_eq!(
            validate_optional_comment_text(Some(&over), "Approve comment"),
            Err(ApprovalInputError::TooLong {
                label: "Approve comment",
                limit: MAX_APPROVAL_COMMENT_CHARS,
            })
        );
    }
}
