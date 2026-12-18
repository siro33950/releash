use super::*;
use crate::domain::local_event::WorkflowExecutionMetadataRecord;
use crate::domain::workflow::{ExecutionStatus, TokenUsage};
use crate::domain::workspace_tree::{
    WorkspaceNodeStatus, WorkspaceNodeStatusClassification, WorkspaceTreeNode,
};

fn node() -> WorkspaceTreeNode {
    WorkspaceTreeNode {
        process_presence: Default::default(),

        worktree: None,
        id: "node".to_string(),
        parent_id: None,
        sibling_order: 0,
        kind: WorkspaceNodeKind::WorkflowSession,
        title: "Review".to_string(),
        status: WorkspaceNodeStatus::Waiting,
        status_classification: WorkspaceNodeStatusClassification::Attention,
        background_failure: false,
        activity: Some(Default::default()),
        error_reason: None,
        updated_at_bits: 1.0f64.to_bits(),
        execution_id: None,
        node_execution_id: None,
        node_name: None,
        attempt: Some(1),
        retry_predecessor_id: None,
        past_attempt_ids: Vec::new(),
        is_retry_history: false,
        completion_signals: Default::default(),
        has_artifact: false,
        session: Default::default(),
        model: None,
        provider: None,
        can_rename: false,
        can_approve: true,
        can_retry: false,
        archive_stops_process: false,
        can_archive: false,
        display_command: None,
        shell: None,
        cwd: None,
        command_result: None,
        dynamic_fanout: false,
    }
}

fn child_node(
    id: &str,
    parent_id: &str,
    execution_id: &str,
    kind: WorkspaceNodeKind,
    title: &str,
) -> WorkspaceTreeNode {
    let mut child = node();
    child.id = id.to_string();
    child.parent_id = Some(parent_id.to_string());
    child.kind = kind;
    child.activity = (kind == WorkspaceNodeKind::WorkflowSession)
        .then(crate::domain::agent_session::SessionActivity::default);
    child.title = title.to_string();
    child.status = WorkspaceNodeStatus::Running;
    child.execution_id = Some(execution_id.to_string());
    child.node_execution_id = Some(format!("{id}-execution"));
    child.node_name = Some(title.to_string());
    child.can_approve = false;
    child
}

#[test]
fn test_workflow_session_node_detail_session_surfaceを公開する() {
    // Given
    let mut workflow_session = node();
    workflow_session.session =
        crate::domain::workflow::NodeSessionUse::Current("agent-session-1".to_string());

    // When
    let detail = serde_json::to_value(node_detail(workflow_session, false)).unwrap();
    // Then
    assert_eq!(detail["content"]["sessionHandedOver"], false);
    assert_eq!(
        detail["content"]["kind"],
        serde_json::Value::String("session".to_string())
    );
    assert_eq!(
        detail["content"]["sessionId"],
        serde_json::Value::String("agent-session-1".to_string())
    );
}

#[test]
fn workflow_node_detail_exposes_backend_owned_signal_and_capabilities_without_attempt() {
    let mut workflow_session = node();
    workflow_session.node_execution_id = Some("node-execution-1".to_string());
    workflow_session.execution_id = Some("execution-1".to_string());
    workflow_session.node_name = Some("Review".to_string());
    workflow_session.session =
        crate::domain::workflow::NodeSessionUse::Current("agent-session-1".to_string());
    workflow_session.completion_signals =
        crate::domain::workflow::NodeCompletionSignalState::StopReceived;
    workflow_session.has_artifact = false;
    workflow_session.can_retry = true;
    workflow_session.can_rename = true;

    let detail = serde_json::to_value(node_detail(workflow_session, false)).unwrap();

    assert!(detail.get("attempt").is_none());
    assert_eq!(detail["submitReceived"], false);
    assert_eq!(detail["stopReceived"], true);
    assert_eq!(detail["waitingFor"], "submit");
    assert_eq!(detail["hasArtifact"], false);
    assert_eq!(detail["capabilities"]["canRetry"], true);
    assert_eq!(detail["capabilities"]["canRename"], true);
}

#[test]
fn test_workspaceノード詳細契約_状態アイコン用分類を返さない() {
    let detail = serde_json::to_value(node_detail(node(), false)).unwrap();
    assert_eq!(detail["status"], "waiting");
    assert!(detail.get("statusClassification").is_none());
}

#[test]
fn execution_summary_rejects_non_finite_timestamp() {
    let record = WorkflowExecutionMetadataRecord {
        execution_id: "execution".to_string(),
        workflow_name: "workflow".to_string(),
        status: ExecutionStatus::Running,
        worktree_path: "/repo".to_string(),
        current_node: None,
        started_at_bits: f64::NAN.to_bits(),
        updated_at_bits: 1.0f64.to_bits(),
        completed_at_bits: None,
        total_token_usage: TokenUsage::default(),
    };
    assert!(matches!(
        execution_summary(record),
        Err(WorkflowError::CorruptStoredState(_))
    ));
}

#[test]
fn test_隔離node詳細_実行中と成果物なし終端でもbranchとpathを公開する() {
    // Given
    let id = crate::domain::workflow::NodeExecutionId::new("isolated".into()).unwrap();
    let expected = crate::domain::workflow::IsolatedWorktree::for_attempt("/repo", &id, 2);
    for status in [WorkspaceNodeStatus::Running, WorkspaceNodeStatus::Completed] {
        let mut node = child_node(
            "isolated",
            "execution",
            "execution",
            WorkspaceNodeKind::WorkflowSession,
            "work",
        );
        node.status = status;
        node.worktree = Some(expected.clone());
        // When
        let detail = serde_json::to_value(node_detail(node, false)).unwrap();
        // Then
        assert_eq!(detail["worktree"]["branch"], expected.branch);
        assert_eq!(detail["worktree"]["path"], expected.path);
        assert_eq!(detail["status"], status.as_public_str());
        assert_eq!(detail["hasArtifact"], false);
        assert_eq!(detail["recoveryReason"], serde_json::Value::Null);
    }
}

#[test]
fn test_合成node詳細_sequenceとfanoutの種別を配りworkflowの節はsequenceとして配る() {
    // Given
    let cases = [
        (
            WorkspaceNodeKind::Sequence,
            WorkspaceNodeContentDto::Sequence,
        ),
        (WorkspaceNodeKind::Fanout, WorkspaceNodeContentDto::Fanout),
        (
            WorkspaceNodeKind::Workflow,
            WorkspaceNodeContentDto::Sequence,
        ),
    ];
    for (kind, expected) in cases {
        let mut composite = node();
        composite.kind = kind;
        composite.error_reason = Some("child failed".into());
        // When
        let detail = node_detail(composite, false);
        // Then
        assert_eq!(detail.content, expected);
        assert_eq!(detail.error_reason.as_deref(), Some("child failed"));
    }
}

#[test]
fn test_command詳細_実行時のshellとcwdとabort対象を配る() {
    // Given
    let mut command = node();
    command.kind = WorkspaceNodeKind::WorkflowCommand;
    command.shell = Some("/bin/sh".into());
    command.cwd = Some("/repo/feature".into());
    command.display_command = Some("printf hello".into());
    command.execution_id = Some("execution".into());
    command.command_result = Some(crate::domain::workspace_tree::WorkspaceCommandResult {
        exit_code: 2,
        duration: 1,
        stdout: "out".into(),
        stderr: "err".into(),
    });
    // When
    let mut workflow = node();
    workflow.kind = WorkspaceNodeKind::Workflow;
    workflow.archive_stops_process = true;
    let detail = node_detail_with_workflow(command, Some(&workflow));
    // Then
    assert_eq!(detail.execution_id.as_deref(), Some("execution"));
    assert!(detail.archive_stops_process);
    assert_eq!(
        detail.error_reason.as_deref(),
        Some("Command exited with code 2")
    );
    let WorkspaceNodeContentDto::Command(content) = detail.content else {
        panic!("command expected")
    };
    assert_eq!(content.shell.as_deref(), Some("/bin/sh"));
    assert_eq!(content.cwd.as_deref(), Some("/repo/feature"));
}

#[test]
fn test_node詳細_workflowの節が無くても詳細を返しabort不可とする() {
    // Given
    let mut node = node();
    node.execution_id = Some("missing-execution".into());
    // When
    let detail = node_detail_with_workflow(node, None);
    // Then
    assert_eq!(detail.id, "node");
    assert_eq!(detail.execution_id.as_deref(), Some("missing-execution"));
    assert!(!detail.archive_stops_process);
}

#[test]
fn test_node詳細_完了したworkflowの節のabort不可を配る() {
    // Given
    let mut workflow = node();
    workflow.kind = WorkspaceNodeKind::Workflow;
    workflow.status = WorkspaceNodeStatus::Completed;
    workflow.archive_stops_process = false;
    // When
    let detail = node_detail_with_workflow(node(), Some(&workflow));
    // Then
    assert_eq!(detail.id, "node");
    assert!(!detail.archive_stops_process);
}

#[test]
fn test_node詳細_node実行idと名前とmodelを配る() {
    // Given
    let mut node = node();
    node.node_execution_id = Some("visit-1".into());
    node.node_name = Some("review".into());
    node.model = Some("model".into());
    // When
    let detail = node_detail(node, false);
    // Then
    assert_eq!(detail.classification, "attention");
    assert_eq!(detail.node_execution_id.as_deref(), Some("visit-1"));
    assert_eq!(detail.node_name.as_deref(), Some("review"));
    assert_eq!(detail.model.as_deref(), Some("model"));
}

#[test]
fn test_行の詳細_引き継がれた行は成果物を残しsessionのidを返さない() {
    // Given
    let mut previous = node();
    previous.session = crate::domain::workflow::NodeSessionUse::HandedOver;
    previous.has_artifact = true;
    // When
    let detail = node_detail(previous, false);
    // Then
    assert!(detail.has_artifact);
    assert!(
        matches!(detail.content, WorkspaceNodeContentDto::Session(session) if session.session_id.is_none() && session.session_handed_over)
    );
}

#[test]
fn test_行の詳細_未接続の行は引き継ぎ済みではない() {
    // Given
    let pending = node();
    // When
    let detail = node_detail(pending, false);
    // Then
    assert!(
        matches!(detail.content, WorkspaceNodeContentDto::Session(session) if !session.session_handed_over && session.session_id.is_none())
    );
}
