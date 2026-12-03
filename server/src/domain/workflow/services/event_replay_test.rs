use super::*;
#[test]
fn test_置き換えられたfanoutの成果は一覧にもfanoutにも載らない() {
    // Given
    let mut node = crate::domain::workflow::services::test_helpers::completed_fanout();
    node.superseded_by = Some("next".into());
    // When
    let fields =
        derive_workflow_execution_fields("request", 1.0, ExecutionStatus::Running, &[node]);
    // Then
    assert_eq!(fields.artifacts.len(), 1);
    assert_eq!(fields.artifacts[0].node_name, "request");
    assert_eq!(fields.fanouts.len(), 1);
    assert!(fields.fanouts[0].artifact.is_none());
}
