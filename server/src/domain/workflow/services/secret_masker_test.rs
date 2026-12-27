mod secret_masker_tests {
    use super::super::*;
    fn nested_values(first: &str, key: &str, second: &str) -> WorkflowValue {
        WorkflowValue::List(vec![
            WorkflowValue::String(first.into()),
            WorkflowValue::Object([(key.into(), WorkflowValue::String(second.into()))].into()),
        ])
    }

    #[test]
    fn test_secret_masker_既知パターンと設定値をredactする() {
        // Given — 既知のパターンと設定した値
        // When
        let masked = mask_sensitive_text(
            "password=secret123 ghp_abcdefghijklmnopqrstuvwxyz1234567890 custom-token",
            &["custom-token".to_string()],
        );
        // Then
        assert_eq!(masked, "password=[REDACTED] [REDACTED] [REDACTED]");
    }

    #[test]
    fn test_secret_masker_json文字列だけを再帰的にredactする() {
        // Given
        let mut value = WorkflowValue::Object(
            [
                (
                    "nested".into(),
                    nested_values("token=abc123456", "x", "custom-secret"),
                ),
                ("number".into(), WorkflowValue::Integer(1_i64.into())),
            ]
            .into(),
        );
        // When
        mask_json_strings(&mut value, &["custom-secret".to_string()]);
        // Then
        assert_eq!(
            value,
            WorkflowValue::Object(
                [
                    (
                        "nested".into(),
                        nested_values("token=[REDACTED]", "x", "[REDACTED]")
                    ),
                    ("number".into(), WorkflowValue::Integer(1_i64.into())),
                ]
                .into()
            )
        );
    }

    #[test]
    fn test_secret_masker_contract名に依存せずartifactをredactする() {
        // Given
        let value = WorkflowValue::Object(
            [(
                "nested".into(),
                nested_values("configured-secret", "message", "token=abc123456"),
            )]
            .into(),
        );

        // When
        let masked = mask_sensitive_artifact(
            "unrelated-contract",
            value,
            &["configured-secret".to_string()],
        );
        // Then
        assert_eq!(
            masked,
            WorkflowValue::Object(
                [(
                    "nested".into(),
                    nested_values("[REDACTED]", "message", "token=[REDACTED]")
                ),]
                .into()
            )
        );
    }

    #[test]
    fn test_env_secret_values_名前と長さで抽出する() {
        // Given — 名前と長さが異なる環境変数
        // When
        let values = collect_secret_values_from_env_vars(vec![
            ("MY_TOKEN".to_string(), "SECRET_VALUE".to_string()),
            ("PATH".to_string(), "/bin:/usr/bin".to_string()),
            ("API_KEY".to_string(), "short".to_string()),
            ("short_token".to_string(), "1234567".to_string()),
            ("long_token".to_string(), "12345678".to_string()),
        ]);
        // Then
        assert_eq!(values.len(), 2);
        assert!(values.contains(&"SECRET_VALUE".to_string()));
        assert!(values.contains(&"12345678".to_string()));
    }
}
