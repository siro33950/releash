use super::*;

#[test]
fn test_成果提出_実行idが空なら拒否し指定されたidを返す() {
    // Given
    let mut command = SubmitOutputCommand {
        node_execution_id: String::new(),
        artifact: None,
    };
    // When / Then
    assert_eq!(
        WorkflowRuntimeCommandPreflight.validate_submit_output(&command),
        Err(WorkflowError::validation(
            "node_execution_id must not be empty"
        ))
    );
    command.node_execution_id = "node-execution-1".into();
    assert_eq!(
        WorkflowRuntimeCommandPreflight
            .validate_submit_output(&command)
            .unwrap()
            .as_str(),
        "node-execution-1"
    );
}

#[test]
fn test_承認_上限を超えるコメントを検証エラーで返す() {
    // Given
    let command = ApprovalCommand {
        execution_id: "00000000-0000-4000-8000-000000000001".into(),
        node_name: "approval".into(),
        node_execution_id: None,
        comment: Some("x".repeat(
            crate::domain::workflow::services::approval_rules::MAX_APPROVAL_COMMENT_CHARS + 1,
        )),
    };
    // When
    let error = WorkflowRuntimeCommandPreflight
        .validate_approval(&command)
        .unwrap_err();
    // Then
    assert!(matches!(error, WorkflowError::Validation(_)));
}
