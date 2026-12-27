use super::*;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
fn artifact(node_name: &str) -> workflow::Artifact {
    workflow::Artifact {
        node_name: node_name.to_string(),
        contract: Some("result".to_string()),
        value: crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
            serde_json::json!({"ok": true}),
        ),
        request_id: None,
        submitted_at: None,
        produced_at: 2.0,
    }
}

fn node() -> workflow::NodeExecution {
    workflow::NodeExecution {
        superseded_by: None,
        process_presence: Default::default(),
        worktree: None,
        id: test_execution_id("node-1"),
        execution_id: "execution-1".to_string(),
        node_name: "review".to_string(),
        kind: workflow::NodeKindName::Session,
        attempt: 1,
        status: workflow::NodeExecutionStatus::WaitingApproval,
        session_id: Some("session-1".to_string()),
        display_command: None,
        shell: None,
        cwd: None,
        result_summary: None,
        artifact: Some(artifact("review")),
        token_usage: Some(workflow::TokenUsage {
            input_tokens: 3,
            output_tokens: 2,
        }),

        parent: None,
        completion_signals: workflow::NodeCompletionSignalState::StopReceived,
        started_at: 1.5,
        completed_at: None,
    }
}

#[test]
fn test_実行木の転送_承認待ちの状態と成果物と分岐を公開する() {
    // Given
    let node = node();
    let execution = workflow::ExecutionTree {
        id: "execution-1".to_string(),
        workflow_name: "review".to_string(),
        status: workflow::ExecutionStatus::Running,
        current_node: Some("review".to_string()),
        worktree_path: "/repo".to_string(),
        started_at: 1.0,
        updated_at: 2.0,
        completed_at: None,
        total_token_usage: workflow::TokenUsage {
            input_tokens: 3,
            output_tokens: 2,
        },
        node_executions: vec![node.clone()],
        artifacts: vec![artifact("request")],
        fanouts: vec![workflow::Fanout {
            parent: node,
            children: Vec::new(),
            artifact: Some(artifact("review")),
        }],
        approval_target: Some(workflow::ApprovalTarget {
            node_execution_id: test_execution_id("node-1"),
            node_name: "review".to_string(),
            session_id: Some("session-1".to_string()),
        }),
    };

    // When
    let value = crate::adaptor::presenter::client::from_message(
        "releash.client.v1.WorkflowExecutionView",
        &crate::adaptor::presenter::client::WorkflowExecutionView::try_from(
            workflow_execution_to_view(execution),
        )
        .unwrap(),
    )
    .unwrap();
    // Then
    assert_eq!(value["id"], "execution-1");
    assert_eq!(value["currentNode"], "review");
    assert_eq!(value["nodeExecutions"][0]["artifact"]["nodeName"], "review");
    assert_eq!(value["fanouts"][0]["parent"]["id"], "node-1");
    assert_eq!(value["approvalTarget"]["sessionId"], "session-1");
    assert_eq!(value["nodeExecutions"][0]["submitReceived"], false);
    assert_eq!(value["nodeExecutions"][0]["stopReceived"], true);
    assert_eq!(value["nodeExecutions"][0]["waitingFor"], "submit");
    assert_eq!(value["nodeExecutions"][0]["canApprove"], true);
    assert_eq!(value["nodeExecutions"][0]["canRetry"], false);
    assert_eq!(value["nodeExecutions"][0]["hasArtifact"], true);
}

#[test]
fn test_コマンドの転送_伏せ字を保ってキャメルケースで公開する() {
    // Given
    let mut command = node();
    command.kind = workflow::NodeKindName::Command;
    command.session_id = None;
    command.display_command = Some("printf '[REDACTED]'".to_string());

    // When
    let value = crate::adaptor::presenter::client::from_message(
        "releash.client.v1.NodeExecutionView",
        &crate::adaptor::presenter::client::NodeExecutionView::try_from(
            node_execution_to_view_with_retry(command, false),
        )
        .unwrap(),
    )
    .unwrap();

    // Then
    assert_eq!(value["displayCommand"], "printf '[REDACTED]'");
    assert!(value.get("display_command").is_none());
}
