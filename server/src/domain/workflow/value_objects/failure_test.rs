use super::{FailureDisposition, NodeExecutionFailureKind};

#[test]
fn strings_are_stable_for_events_and_telemetry() {
    // Given / When / Then
    assert_eq!(
        NodeExecutionFailureKind::StructuredOutputMismatch.as_str(),
        "structured_output_mismatch"
    );
    assert_eq!(FailureDisposition::Retryable.as_str(), "retryable");
}
