pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_計測の有効化_送信設定が揃ったときだけビルドと利用者設定で決める() {
        use BuildType::{Dev, Release};
        // Given
        for (build, endpoint, key, enabled, expected) in [
            (Release, "", "key", true, false),
            (Release, "endpoint", "", true, false),
            (Dev, " ", "key", true, false),
            (Dev, "endpoint", "  ", true, false),
            (Dev, "endpoint", "key", false, true),
            (Release, "endpoint", "key", true, true),
            (Release, "endpoint", "key", false, false),
        ] {
            // When
            let active = telemetry_active(build, endpoint, key, enabled);
            // Then
            assert_eq!(active, expected, "{build:?} {endpoint:?} {enabled}");
        }
    }

    #[test]
    fn test_計測送信先_信号のパスを追加または置換する() {
        // Given
        for (input, signal, expected) in [
            (
                "https://otlp.nr-data.net:4318",
                "metrics",
                "https://otlp.nr-data.net:4318/v1/metrics",
            ),
            (
                "https://collector.example/v1/traces",
                "logs",
                "https://collector.example/v1/logs",
            ),
        ] {
            // When
            let actual = signal_endpoint(input, signal);
            // Then
            assert_eq!(actual, expected, "{input:?}");
        }
    }
}
