mod provider_history_label_tests {
    use super::super::provider_history_label;
    use crate::domain::provider_lifecycle::ProviderKind;

    #[test]
    fn test_provider_history_label_前後空白を落としたproviderタイトルを優先する() {
        assert_eq!(
            provider_history_label(
                ProviderKind::Claude,
                "4f3a9b21-1234",
                Some("  Release review  "),
                Some("Must not be shown"),
            ),
            "Release review"
        );
    }

    #[test]
    fn test_履歴の表示名_題が空なら最初の指示を使い指示も空なら短縮識別子を使う() {
        // Given
        use ProviderKind::{Claude, Codex};
        for (provider, id, title, prompt, expected) in [
            (
                Codex,
                "abcdef123456",
                Some(" \t "),
                Some("  Fix the release workflow  "),
                "Fix the release workflow",
            ),
            (
                Codex,
                "abcdef123456",
                Some(""),
                Some("Fix the release workflow"),
                "Fix the release workflow",
            ),
            (Claude, "4f3a9b21-1234", None, Some(""), "Claude 4f3a9b21…"),
            (
                Claude,
                "4f3a9b21-1234",
                Some(" \t "),
                Some("\n \t"),
                "Claude 4f3a9b21…",
            ),
            (Codex, "abcdef123456", None, None, "Codex abcdef12…"),
        ] {
            // When / Then
            assert_eq!(
                provider_history_label(provider, id, title, prompt),
                expected
            );
        }
    }

    #[test]
    fn test_provider_history_label_長い複数行プロンプトを一行化して切り詰める() {
        let prompt = format!("  first line\n\n  second\tline {}  ", "x".repeat(100));

        let label =
            provider_history_label(ProviderKind::Claude, "4f3a9b21-1234", None, Some(&prompt));

        assert_eq!(label.chars().count(), 80);
        assert_eq!(label, format!("first line second line {}…", "x".repeat(56)));
        assert!(!label.contains('\n'));
    }
}
