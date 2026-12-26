use super::*;

#[test]
fn test_実行開始応答_実行idが欠けているか文字列でない場合は拒否する() {
    // Given
    for body in [
        serde_json::json!({}),
        serde_json::json!({"executionId": 42}),
    ] {
        // When
        let result = serde_json::from_value::<StartWorkflowResponse>(body);
        // Then
        assert!(result.is_err());
    }
}

#[test]
fn test_実行状態受信_node状態を変換できる() {
    // Given
    for (status, expected) in [
        ("running", AcceptanceNodeExecutionStatus::Running),
        (
            "waiting_approval",
            AcceptanceNodeExecutionStatus::WaitingApproval,
        ),
        ("completed", AcceptanceNodeExecutionStatus::Completed),
    ] {
        let body = serde_json::json!({
            "id": "tree", "status": "running", "nodeExecutions": [{
                "id": "node", "nodeName": "worker", "kind": "session", "attempt": 1,
                "status": status, "sessionId": "session", "submitReceived": false,
                "stopReceived": false, "canApprove": false, "canRetry": false,
                "hasArtifact": false, "artifact": null, "failure": null,
                "recoveryReason": "unavailable definition"
            }]
        });

        // When
        let response: ExecutionResponse = serde_json::from_value(body).unwrap();
        let execution = AcceptanceWorkflowExecution::from(response);

        // Then
        assert_eq!(execution.node_executions[0].status, expected);
        assert_eq!(
            execution.node_executions[0].agent_session_id.as_deref(),
            Some("session")
        );
    }
}

#[test]
fn test_workflow状態受信_三状態だけを受理する() {
    // Given / When / Then
    for (status, expected) in [
        ("running", AcceptanceWorkflowExecutionStatus::Running),
        ("completed", AcceptanceWorkflowExecutionStatus::Completed),
        ("unreadable", AcceptanceWorkflowExecutionStatus::Unreadable),
    ] {
        let response: ExecutionResponse = serde_json::from_value(serde_json::json!({
            "id": "tree", "status": status, "nodeExecutions": []
        }))
        .unwrap();
        assert_eq!(AcceptanceWorkflowExecution::from(response).status, expected);
    }
    for status in ["waiting_approval", "interrupted", "aborted"] {
        assert!(
            serde_json::from_value::<ExecutionResponse>(serde_json::json!({
                "id": "tree", "status": status, "nodeExecutions": []
            }))
            .is_err()
        );
    }
}
