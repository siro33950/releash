pub(crate) mod tests {
    use std::collections::BTreeMap;

    use opentelemetry::Value;

    use super::super::*;

    #[test]
    fn test_計測属性_本番と開発の区別と公開項目を保つ() {
        // Given
        for (build, expected) in [
            (config::BuildType::Release, "release"),
            (config::BuildType::Dev, "dev"),
        ] {
            // When
            let resource = build_resource(build);
            let attrs = resource
                .iter()
                .map(|(key, value)| (key.as_str().to_string(), value.clone()))
                .collect::<BTreeMap<_, _>>();

            // Then
            assert_eq!(
                attrs.keys().map(String::as_str).collect::<Vec<_>>(),
                [
                    "os.type",
                    "releash.build_type",
                    "service.name",
                    "service.version"
                ]
            );
            assert_eq!(
                attrs.get("releash.build_type"),
                Some(&Value::String(expected.into()))
            );
            assert_eq!(
                attrs.get("service.name"),
                Some(&Value::String("releash".into()))
            );
        }
    }
}

mod telemetry_tests {
    use super::super::*;
    use opentelemetry_sdk::error::{OTelSdkError, OTelSdkResult};
    use opentelemetry_sdk::metrics::{
        data::ResourceMetrics, reader::MetricReader, InstrumentKind, Pipeline, Temporality,
    };
    use std::sync::Weak;
    use std::time::Duration;

    #[derive(Debug)]
    struct TimedOutReader;

    impl MetricReader for TimedOutReader {
        fn register_pipeline(&self, _pipeline: Weak<Pipeline>) {}
        fn collect(&self, _metrics: &mut ResourceMetrics) -> OTelSdkResult {
            Ok(())
        }
        fn force_flush(&self) -> OTelSdkResult {
            unreachable!("shutdown does not force flush")
        }
        fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
            Err(OTelSdkError::Timeout(timeout))
        }
        fn temporality(&self, _kind: InstrumentKind) -> Temporality {
            Temporality::Cumulative
        }
    }

    #[test]
    fn test_telemetry終了_meterのタイムアウトをログに残してloggerを停止する() {
        // Given
        crate::test_support::install_capturing_logger();
        let logger_provider = SdkLoggerProvider::builder().build();
        let telemetry = TelemetryGuard {
            tracer_provider: SdkTracerProvider::builder().build(),
            meter_provider: SdkMeterProvider::builder()
                .with_reader(TimedOutReader)
                .build(),
            logger_provider: logger_provider.clone(),
        };

        // When
        drop(telemetry);

        // Then
        assert!(crate::test_support::captured_error_messages()
            .iter()
            .any(
                |message| message.starts_with("OTLP meter provider shutdown failed:")
                    && message.contains("Timeout(5s)")
            ));
        assert!(matches!(
            logger_provider.shutdown(),
            Err(OTelSdkError::AlreadyShutdown)
        ));
    }

    #[test]
    fn test_telemetry終了_各providerの失敗をログに残して最後まで続行する() {
        // Given
        crate::test_support::install_capturing_logger();
        let telemetry = TelemetryGuard {
            tracer_provider: SdkTracerProvider::builder().build(),
            meter_provider: SdkMeterProvider::builder().build(),
            logger_provider: SdkLoggerProvider::builder().build(),
        };
        telemetry.tracer_provider.shutdown().unwrap();
        telemetry.meter_provider.shutdown().unwrap();
        telemetry.logger_provider.shutdown().unwrap();

        // When
        drop(telemetry);

        // Then
        let messages = crate::test_support::captured_error_messages();
        for provider in ["tracer", "meter", "logger"] {
            assert!(messages.contains(&format!(
                "OTLP {provider} provider shutdown failed: Shutdown already invoked"
            )));
        }
    }
}
