use opentelemetry::logs::AnyValue;
use opentelemetry_sdk::logs::InMemoryLogExporter;
use opentelemetry_sdk::logs::SdkLogRecord;
use opentelemetry_sdk::logs::SdkLoggerProvider;

use releashd::test_support::integration::platform::{
    init_with_limits, ACTIVE_FILE_NAME, LOG_DIRECTORY_NAME, MAX_FILE_COUNT,
};

fn exported_body(record: &SdkLogRecord) -> Option<String> {
    record.body().map(|value| match value {
        AnyValue::String(value) => value.to_string(),
        _ => format!("{value:?}"),
    })
}

#[test]
fn test_ログ送信先_通常ログをファイルだけに送り障害報告だけをotlpへ送る() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let exporter = InMemoryLogExporter::default();
    let provider = SdkLoggerProvider::builder()
        .with_simple_exporter(exporter.clone())
        .build();
    releashd::test_support::integration::telemetry::init_crash_reporting(
        Some(provider.clone()),
        true,
        true,
    );
    init_with_limits(directory.path(), 1_024 * 1_024, MAX_FILE_COUNT).unwrap();

    // When
    log::warn!(target: "local_log_configuration_test", "local-file-only-marker");
    releashd::test_support::integration::telemetry::report_error(
        "rust",
        "local-log-configuration-test",
        "crash-otlp-only-marker",
        None,
    );
    log::logger().flush();
    provider.force_flush().unwrap();

    // Then
    let local_records = std::fs::read_to_string(
        directory
            .path()
            .join(LOG_DIRECTORY_NAME)
            .join(ACTIVE_FILE_NAME),
    )
    .unwrap()
    .lines()
    .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
    .collect::<Vec<_>>();
    assert!(local_records
        .iter()
        .any(|record| record["message"] == "local-file-only-marker"));
    assert!(!local_records
        .iter()
        .any(|record| record["message"] == "crash-otlp-only-marker"));
    let exported_bodies: Vec<String> = exporter
        .get_emitted_logs()
        .unwrap()
        .iter()
        .filter_map(|log| exported_body(&log.record))
        .collect();
    assert!(exported_bodies
        .iter()
        .any(|body| body == "crash-otlp-only-marker"));
    assert!(!exported_bodies
        .iter()
        .any(|body| body == "local-file-only-marker"));
}
