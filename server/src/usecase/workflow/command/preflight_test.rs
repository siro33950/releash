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
