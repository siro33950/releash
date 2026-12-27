pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_シェルのパス_特殊文字があるときだけ引用し内部の引用符をエスケープする() {
        // Given
        for (path, expected) in [
            ("/usr/local/bin/node", "/usr/local/bin/node"),
            ("relative/path.txt", "relative/path.txt"),
            (
                "/Users/me/My Documents/file.txt",
                "'/Users/me/My Documents/file.txt'",
            ),
            ("/tmp/file(1).txt", "'/tmp/file(1).txt'"),
            ("/tmp/$HOME", "'/tmp/$HOME'"),
            ("/tmp/a&b", "'/tmp/a&b'"),
            ("/tmp/a*", "'/tmp/a*'"),
            ("/tmp/it's a file", "'/tmp/it'\\''s a file'"),
            ("a\nb", "'a\nb'"),
            ("a\rb", "'a\rb'"),
            ("reboot\n#x", "'reboot\n#x'"),
        ] {
            // When
            let quoted = quote_path_for_shell(path);

            // Then
            assert_eq!(quoted, expected, "{path:?}");
        }
    }

    #[test]
    fn joins_quoted_paths_with_spaces() {
        assert_eq!(
            join_quoted_paths(&[
                "/tmp/a.txt".to_string(),
                "/tmp/my file.txt".to_string(),
                "/tmp/b.txt".to_string()
            ]),
            "/tmp/a.txt '/tmp/my file.txt' /tmp/b.txt"
        );
        assert_eq!(join_quoted_paths(&[]), "");
    }
}
