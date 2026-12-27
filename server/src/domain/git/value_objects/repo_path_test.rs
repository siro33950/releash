mod repo_path_tests {
    use super::super::*;

    #[test]
    fn test_リポジトリパス正規化_共有名の先頭を保ち区切りと末尾を整える() {
        // Given
        for (input, expected) in [
            ("/repo/path/", "/repo/path"),
            ("C:\\Users\\test\\repo", "C:/Users/test/repo"),
            ("/repo//path///sub", "/repo/path/sub"),
            ("C:\\Users\\\\test\\repo/", "C:/Users/test/repo"),
            ("\\\\server\\share\\repo", "//server/share/repo"),
            ("\\\\server\\share\\\\repo", "//server/share/repo"),
        ] {
            // When
            let actual = normalize_repo_path(input);
            // Then
            assert_eq!(actual, expected, "{input:?}");
        }
    }

    #[test]
    fn test_リポジトリパス正規化_ルートは空文字にしない() {
        assert_eq!(normalize_repo_path("/"), "/");
        assert_eq!(normalize_repo_path("C:\\"), "C:/");
    }
}
