use super::super::test_helpers::execution_id;
use super::*;
#[test]
fn test_置き換えられたfanoutの成果は一覧にもfanoutにも載らない() {
    // Given
    let mut node = crate::domain::workflow::services::test_helpers::completed_fanout();
    node.superseded_by = Some(execution_id("next"));
    // When
    let fields =
        derive_workflow_execution_fields("request", 1.0, ExecutionStatus::Running, &[node]);
    // Then
    assert_eq!(fields.artifacts.len(), 1);
    assert_eq!(fields.artifacts[0].node_name, "request");
    assert_eq!(fields.fanouts.len(), 1);
    assert!(fields.fanouts[0].artifact.is_none());
}

#[test]
fn test_現在のnode導出_承認待ちの親か実行中のleafを返す() {
    // Given
    let mut parent = crate::domain::workflow::services::test_helpers::completed_fanout();
    parent.node_name = "part".into();
    parent.kind = NodeKindName::Sequence;
    parent.artifact = None;
    parent.completed_at = None;
    let mut leaf = parent.clone();
    leaf.id = execution_id("child");
    leaf.parent = Some(crate::domain::workflow::ExecutionParentRef::sequence_child(
        parent.id.clone(),
    ));
    leaf.node_name = "inner-b".into();
    leaf.kind = NodeKindName::Session;
    for (parent_status, leaf_status, expected) in [
        (
            NodeExecutionStatus::WaitingApproval,
            NodeExecutionStatus::Completed,
            "part",
        ),
        (
            NodeExecutionStatus::Running,
            NodeExecutionStatus::Running,
            "inner-b",
        ),
    ] {
        parent.status = parent_status;
        leaf.status = leaf_status;
        leaf.completed_at = (leaf_status == NodeExecutionStatus::Completed).then_some(2.0);
        // When
        let fields = derive_workflow_execution_fields(
            "",
            1.0,
            ExecutionStatus::Running,
            &[parent.clone(), leaf.clone()],
        );
        // Then
        assert_eq!(fields.current_node.as_deref(), Some(expected));
    }
}
