use self::tests::{execution, node, EXECUTION_ID};
use crate::domain::workflow::NodeDefinitionId;

fn test_definition_id() -> NodeDefinitionId {
    NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap()
}
use super::*;
use crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecutionStatus;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use crate::domain::workflow::{NodeCompletionSignalState, NodeKindName, WorkflowDefinitionContent};
use crate::domain::workspace_tree::{WorkspaceNodeStatus, WorkspaceNodeStatusClassification};

#[test]
fn test_未紐づけsession_プロセス不在判定でも青になる() {
    use crate::domain::workflow::NodeProcessPresence;
    // Given
    let mut runtime = node("leaf", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
    runtime.kind = NodeKindName::Session;
    runtime.display_command = None;
    // When
    let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
        process_presences: &[(
            test_execution_id("leaf"),
            NodeProcessPresence::ConfirmedAbsent,
        )]
        .into_iter()
        .collect(),
        execution_id: EXECUTION_ID,
        workflow_name: "workflow",
        workspace_identity: "/repo",
        workflow_definition: None,
        node_executions: &[runtime],
        delegate_waiting_node_ids: &Default::default(),
        execution_active: true,
        started_at: 1.0,
        updated_at: 2.0,
        execution: &execution(),
        session_activities: &Default::default(),
        session_display_names: &Default::default(),
        runtime_failure_reasons: &Default::default(),
    })
    .unwrap();
    let session = nodes
        .iter()
        .find(|node| node.node_execution_id.as_deref() == Some("leaf"))
        .unwrap();
    // Then
    assert_eq!(session.session_id, None);
    assert_eq!(
        session.process_presence,
        NodeProcessPresence::ConfirmedAbsent
    );
    assert_eq!(
        session.status_classification,
        WorkspaceNodeStatusClassification::Active
    );
}

#[test]
fn test_完了済みworkflow_session_プロセス消失後も緑になる() {
    use crate::domain::workflow::NodeProcessPresence as P;
    // Given
    let mut runtime = node(
        "workflow-session",
        EXECUTION_ID,
        RuntimeNodeExecutionStatus::Completed,
    );
    runtime.kind = NodeKindName::Session;
    runtime.session_id = Some("session".into());
    runtime.display_command = None;
    let activities = [(
        test_execution_id("workflow-session"),
        crate::domain::workflow::AgentSessionActivity::Working,
    )]
    .into_iter()
    .collect();
    for (presence, expected) in [
        (P::Live, WorkspaceNodeStatusClassification::Active),
        (P::ConfirmedAbsent, WorkspaceNodeStatusClassification::Idle),
    ] {
        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &[(test_execution_id("workflow-session"), presence)]
                .into_iter()
                .collect(),
            execution_id: EXECUTION_ID,
            workflow_name: "session",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: std::slice::from_ref(&runtime),
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 2.0,
            execution: &execution(),
            session_activities: &activities,
            session_display_names: &Default::default(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let session = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("workflow-session"))
            .unwrap();
        // Then
        assert!(!session.is_standalone_session_root());
        assert_eq!(session.status, WorkspaceNodeStatus::Completed);
        assert_eq!(
            session.activity,
            Some(crate::domain::workflow::AgentSessionActivity::Working)
        );
        assert_eq!(session.status_classification, expected, "{presence:?}");
    }
}

#[test]
fn test_delegate親_子のactivityを集約する() {
    // Given
    let mut parent = node("parent", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
    parent.kind = NodeKindName::Session;
    parent.session_id = Some("parent-session".into());
    parent.display_command = None;
    parent.completion_signals = NodeCompletionSignalState::Ready;
    let mut child = node("child", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
    child.kind = NodeKindName::Session;
    child.session_id = Some("child-session".into());
    child.display_command = None;
    child.parent = Some(crate::domain::workflow::ExecutionParentRef::delegate_child(
        test_execution_id("parent"),
    ));
    let nodes = [parent, child];
    for (activity, expected) in [
        (
            crate::domain::workflow::AgentSessionActivity::Working,
            WorkspaceNodeStatusClassification::Active,
        ),
        (
            crate::domain::workflow::AgentSessionActivity::AwaitingAnswer,
            WorkspaceNodeStatusClassification::Attention,
        ),
    ] {
        // When
        let session_activities = [(test_execution_id("child"), activity)]
            .into_iter()
            .collect();
        let projected = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &Default::default(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &nodes,
            delegate_waiting_node_ids: &[test_execution_id("parent")].into_iter().collect(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 2.0,
            execution: &execution(),
            session_activities: &session_activities,
            session_display_names: &Default::default(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let parent = projected
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("parent"))
            .unwrap();
        // Then
        assert_eq!(parent.status_classification, expected);
    }
}
pub(crate) mod tests {
    use super::super::*;
    use super::{test_definition_id, test_execution_id};
    use crate::domain::local_event::WorkflowExecutionMetadataRecord;
    use crate::domain::workflow::entities::workflow_execution::{
        RuntimeNodeExecution, RuntimeNodeExecutionStatus,
    };
    use crate::domain::workflow::WorkflowValue;
    use crate::domain::workflow::{
        ExecutionStatus, NodeCompletionSignalState, NodeDefinition, NodeKindName, TokenUsage,
        WorkflowDefinitionContent,
    };
    use crate::domain::workspace_tree::{
        WorkspaceCommandResult, WorkspaceNodeStatus, WorkspaceNodeStatusClassification,
        WorkspaceTreeNode,
    };

    pub(super) const EXECUTION_ID: &str = "00000000-0000-4000-8000-000000000901";
    const OTHER_EXECUTION_ID: &str = "00000000-0000-4000-8000-000000000902";

    pub(super) fn node(
        id: &str,
        execution_id: &str,
        status: RuntimeNodeExecutionStatus,
    ) -> RuntimeNodeExecution {
        RuntimeNodeExecution {
            superseded_by: None,
            worktree: None,
            id: test_execution_id(id),
            definition_id: test_definition_id(),
            execution_id: execution_id.to_string(),
            node_name: "test".to_string(),
            kind: NodeKindName::Command,
            attempt: 1,
            status,
            session_id: None,
            display_command: Some("cargo test".to_string()),
            shell: None,
            cwd: None,
            artifact: None,
            result_summary: None,
            token_usage: None,

            parent: None,
            completion_signals: NodeCompletionSignalState::Pending,
            started_at: 2.0,
            completed_at: None,
        }
    }

    pub(super) fn execution() -> WorkflowExecutionMetadataRecord {
        WorkflowExecutionMetadataRecord {
            execution_id: EXECUTION_ID.to_string(),
            workflow_name: "workflow".to_string(),
            status: ExecutionStatus::Running,
            worktree_path: "/repo".to_string(),
            current_node: Some("test".to_string()),
            started_at_bits: 1.0f64.to_bits(),
            updated_at_bits: 10.0f64.to_bits(),
            completed_at_bits: None,
            total_token_usage: TokenUsage::default(),
        }
    }

    fn project_artifact_node(runtime: RuntimeNodeExecution) -> WorkspaceTreeNode {
        let node_execution_id = runtime.id.clone();
        runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &[runtime],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution(),
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap()
        .into_iter()
        .find(|node| node.node_execution_id.as_deref() == Some(node_execution_id.as_str()))
        .unwrap()
    }

    #[test]
    fn test_隔離worktree投影_実行中と成果物なし終端でもbranchとpathを保持する() {
        // Given
        let expected = crate::domain::workflow::IsolatedWorktree::for_attempt(
            "/repo",
            &test_execution_id("isolated"),
            2,
        );
        for status in [
            RuntimeNodeExecutionStatus::Running,
            RuntimeNodeExecutionStatus::Completed,
        ] {
            let mut runtime = node("isolated", EXECUTION_ID, status);
            runtime.worktree = Some(expected.clone());
            // When
            let projected = project_artifact_node(runtime);
            // Then
            assert_eq!(projected.worktree.as_ref(), Some(&expected));
            assert!(!projected.has_artifact);
            assert_eq!(
                projected.status,
                match status {
                    RuntimeNodeExecutionStatus::Running => WorkspaceNodeStatus::Running,
                    RuntimeNodeExecutionStatus::Completed => WorkspaceNodeStatus::Completed,
                    _ => unreachable!(),
                }
            );
        }
    }

    fn command_shaped_artifact() -> std::collections::BTreeMap<String, WorkflowValue> {
        [
            ("exit_code".into(), WorkflowValue::Integer((-1_i64).into())),
            ("duration".into(), WorkflowValue::Integer(123_i64.into())),
            ("stdout".into(), WorkflowValue::String("output".into())),
            ("stderr".into(), WorkflowValue::String("error".into())),
        ]
        .into()
    }

    #[test]
    fn test_成果物投影_commandの4項目を実行結果として保持し産出済みになる() {
        // Given
        let mut runtime = node(
            "command",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Completed,
        );
        runtime.artifact = Some(WorkflowValue::Object(command_shaped_artifact()));
        runtime.completed_at = Some(3.0);

        // When
        let projected = project_artifact_node(runtime);

        // Then
        assert_eq!(
            projected.command_result,
            Some(WorkspaceCommandResult {
                exit_code: -1,
                duration: 123,
                stdout: "output".to_string(),
                stderr: "error".to_string(),
            })
        );
        assert!(projected.has_artifact);
    }

    #[test]
    fn test_成果物投影_commandの各項目が欠けると実行結果なしで産出済みになる() {
        for missing_field in ["exit_code", "duration", "stdout", "stderr"] {
            // Given
            let mut artifact = command_shaped_artifact();
            artifact.remove(missing_field);
            let mut runtime = node(
                "command",
                EXECUTION_ID,
                RuntimeNodeExecutionStatus::Completed,
            );
            runtime.artifact = Some(WorkflowValue::Object(artifact));
            runtime.completed_at = Some(3.0);

            // When
            let projected = project_artifact_node(runtime);

            // Then
            assert_eq!(projected.command_result, None, "{missing_field}");
            assert!(projected.has_artifact, "{missing_field}");
        }
    }

    #[test]
    fn test_成果物投影_非commandの4項目は実行結果にならず産出済みで読み出せる() {
        for kind in [
            NodeKindName::Sequence,
            NodeKindName::Fanout,
            NodeKindName::Session,
        ] {
            // Given
            let mut runtime = node(
                "artifact-node",
                EXECUTION_ID,
                RuntimeNodeExecutionStatus::Completed,
            );
            runtime.kind = kind;
            runtime.display_command = None;
            if kind == NodeKindName::Session {
                runtime.session_id = Some("agent-session".to_string());
            }
            runtime.artifact = Some(WorkflowValue::Object(command_shaped_artifact()));
            runtime.completed_at = Some(3.0);

            // When
            let projected = project_artifact_node(runtime);

            // Then
            assert_eq!(projected.command_result, None, "{kind:?}");
            assert!(projected.has_artifact, "{kind:?}");
        }
    }

    fn capability_state(node: &WorkspaceTreeNode) -> (bool, bool, bool, bool, bool) {
        (
            node.can_approve,
            node.can_retry,
            node.can_resume_session,
            node.archive_stops_process,
            node.can_archive,
        )
    }

    #[test]
    fn runtime_snapshot_nodes_uses_bounded_defaults_and_filters_other_executions() {
        // Given
        let mut failed = node("failed", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
        failed.artifact = Some(WorkflowValue::Object(
            [("unexpected".into(), WorkflowValue::Boolean(true))].into(),
        ));
        let completed = node(
            "completed",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Completed,
        );
        let unrelated = node(
            "unrelated",
            OTHER_EXECUTION_ID,
            RuntimeNodeExecutionStatus::Running,
        );
        let definition = WorkflowDefinitionContent {
            name: "workflow".to_string(),
            entry: "test".into(),
            nodes: vec![NodeDefinition {
                name: "test".to_string(),
                ..NodeDefinition::default()
            }],
            ..WorkflowDefinitionContent::default()
        };

        let execution = execution();
        let node_executions = [failed, completed, unrelated];
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: Some(&definition.load(&mut test_definition_id).unwrap()),
            node_executions: &node_executions,
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();

        // When / Then
        assert!(nodes
            .iter()
            .all(|node| node.execution_id.as_deref() == Some(EXECUTION_ID)));
        assert!(nodes
            .iter()
            .all(|node| node.node_execution_id.as_deref() != Some("unrelated")));
        let failed = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("failed"))
            .unwrap();
        assert_eq!(failed.error_reason, None);
        assert_eq!(failed.command_result, None);
        assert_eq!(failed.updated_at_bits, 10.0f64.to_bits());
        let completed = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("completed"))
            .unwrap();
        assert_eq!(completed.updated_at_bits, 10.0f64.to_bits());
    }

    #[test]
    fn test_runtime_snapshot_projection_session表示名入力をstructure_factへ渡す() {
        use crate::domain::workflow::services::fact_replay::SessionDisplayNameInputs;

        let mut session = node(
            EXECUTION_ID,
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Running,
        );
        session.node_name = "session".to_string();
        session.kind = NodeKindName::Session;
        session.session_id = Some("agent-session".to_string());
        session.display_command = None;
        let execution = execution();
        let display_names = std::collections::HashMap::from([(
            test_execution_id(EXECUTION_ID),
            SessionDisplayNameInputs {
                manual_name: Some("Manual name".to_string()),
                provider_session_title: Some("Provider title".to_string()),
            },
        )]);

        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "session",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &[session],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &display_names,
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let session = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some(EXECUTION_ID))
            .unwrap();

        assert_eq!(session.title, "Manual name");
        assert!(session.can_rename);
    }

    #[test]
    fn runtime_snapshot_projects_completion_wait_and_retry_from_the_current_attempt() {
        let mut waiting = node(
            "waiting-submit",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Running,
        );
        waiting.kind = NodeKindName::Session;
        waiting.session_id = Some("agent-session".to_string());
        waiting.display_command = None;
        waiting.completion_signals = NodeCompletionSignalState::SubmitReceived;
        waiting.artifact = Some(WorkflowValue::Object(
            [("result".into(), WorkflowValue::String("ready".into()))].into(),
        ));
        let definition = WorkflowDefinitionContent {
            name: "workflow".to_string(),
            entry: "test".into(),
            nodes: vec![NodeDefinition {
                name: "test".to_string(),
                ..NodeDefinition::default()
            }],
            ..WorkflowDefinitionContent::default()
        };
        let execution = execution();

        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: Some(&definition.load(&mut test_definition_id).unwrap()),
            node_executions: &[waiting.clone()],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();

        let waiting_node = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("waiting-submit"))
            .unwrap();
        assert_eq!(
            waiting_node.completion_signals,
            NodeCompletionSignalState::SubmitReceived
        );
        assert!(waiting_node.has_artifact);
        assert!(!waiting_node.can_retry);
        assert!(!waiting_node.can_resume_session);

        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "session",
            workspace_identity: "/repo",
            workflow_definition: Some(&definition.load(&mut test_definition_id).unwrap()),
            node_executions: &[waiting.clone()],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: false,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        assert!(!nodes[0].can_retry);
    }

    #[test]
    fn explicit_retry_links_group_only_the_retry_chain_in_execution_order() {
        // Given
        let mut first = node("first", EXECUTION_ID, RuntimeNodeExecutionStatus::Completed);
        first.attempt = 1;
        first.completed_at = Some(3.0);
        let mut second = node(
            "second",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Completed,
        );
        second.attempt = 2;
        second.started_at = 4.0;
        second.completed_at = Some(5.0);
        let mut latest = node("latest", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
        latest.attempt = 3;
        latest.started_at = 6.0;
        let mut loop_visit = node(
            "same-name-loop-visit",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Completed,
        );
        loop_visit.attempt = 4;
        loop_visit.started_at = 7.0;
        loop_visit.completed_at = Some(8.0);
        first.superseded_by = Some(second.id.clone());
        second.superseded_by = Some(latest.id.clone());
        let execution = execution();

        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &[first, second, latest, loop_visit],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let by_execution_id = nodes
            .iter()
            .filter_map(|node| node.node_execution_id.as_deref().map(|id| (id, node)))
            .collect::<std::collections::HashMap<_, _>>();
        let first = by_execution_id["first"];
        let second = by_execution_id["second"];
        let latest = by_execution_id["latest"];
        let loop_visit = by_execution_id["same-name-loop-visit"];

        // When / Then
        assert!(first.is_retry_history);
        assert!(second.is_retry_history);
        assert!(!latest.is_retry_history);
        assert!(!loop_visit.is_retry_history);
        assert_eq!(
            latest.past_attempt_ids,
            vec![first.id.clone(), second.id.clone()]
        );
        assert!(first.past_attempt_ids.is_empty());
        assert!(second.past_attempt_ids.is_empty());
        assert!(loop_visit.past_attempt_ids.is_empty());
    }

    #[test]
    fn started_nodes_keep_every_execution_status() {
        // Given
        let cases = [
            (
                "running",
                RuntimeNodeExecutionStatus::Running,
                WorkspaceNodeStatus::Running,
            ),
            (
                "waiting",
                RuntimeNodeExecutionStatus::WaitingApproval,
                WorkspaceNodeStatus::Waiting,
            ),
            (
                "completed",
                RuntimeNodeExecutionStatus::Completed,
                WorkspaceNodeStatus::Completed,
            ),
        ];
        let runtime_nodes = cases
            .iter()
            .map(|(id, status, _)| node(id, EXECUTION_ID, *status))
            .collect::<Vec<_>>();
        let execution = execution();
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &runtime_nodes,
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &std::collections::HashMap::new(),
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();

        for (id, _, expected) in cases {
            // When / Then
            assert_eq!(
                nodes
                    .iter()
                    .find(|node| node.node_execution_id.as_deref() == Some(id))
                    .unwrap()
                    .status,
                expected
            );
        }
    }

    #[test]
    fn test_archiveの停止確認は全nodeが不在なら不要() {
        // Given
        let execution = execution();
        let runtime_nodes = [
            node("one", EXECUTION_ID, RuntimeNodeExecutionStatus::Running),
            node("two", EXECUTION_ID, RuntimeNodeExecutionStatus::Running),
        ];
        let presences = runtime_nodes
            .iter()
            .map(|n| {
                (
                    n.id.clone(),
                    crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent,
                )
            })
            .collect();
        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &presences,
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &runtime_nodes,
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &Default::default(),
            session_display_names: &Default::default(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        // Then
        assert!(
            !nodes
                .iter()
                .find(|n| n.node_execution_id.is_none())
                .unwrap()
                .archive_stops_process
        );
    }

    #[test]
    fn test_runtime_snapshot分類_sessionはstop_receivedなら黄でcapabilityを維持する() {
        // Given
        let mut sequence = node(
            "sequence",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Completed,
        );
        sequence.node_name = "sequence".to_string();
        sequence.kind = NodeKindName::Sequence;
        sequence.display_command = None;
        sequence.completed_at = Some(4.0);
        let mut stopped_child = node(
            "stopped-child",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::Running,
        );
        stopped_child.node_name = "stopped-child".to_string();
        stopped_child.kind = NodeKindName::Session;
        stopped_child.session_id = Some("agent-session".to_string());
        stopped_child.display_command = None;
        stopped_child.parent = Some(crate::domain::workflow::ExecutionParentRef::sequence_child(
            test_execution_id("sequence"),
        ));
        stopped_child.completion_signals = NodeCompletionSignalState::StopReceived;
        let execution = execution();
        let runtime_nodes = [sequence, stopped_child];
        let session_activities = std::collections::HashMap::from([(
            test_execution_id("stopped-child"),
            crate::domain::workflow::AgentSessionActivity::AwaitingInstruction,
        )]);

        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &runtime_nodes,
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &session_activities,
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let by_execution_id = nodes
            .iter()
            .filter_map(|node| node.node_execution_id.as_deref().map(|id| (id, node)))
            .collect::<std::collections::HashMap<_, _>>();
        let workflow = nodes
            .iter()
            .find(|node| node.node_execution_id.is_none())
            .unwrap();

        // Then
        assert_eq!(
            by_execution_id["stopped-child"].status_classification,
            WorkspaceNodeStatusClassification::Attention
        );
        assert_eq!(
            by_execution_id["sequence"].status_classification,
            WorkspaceNodeStatusClassification::Attention
        );
        assert_eq!(
            capability_state(by_execution_id["stopped-child"]),
            (false, false, false, false, false)
        );
        assert_eq!(
            capability_state(workflow),
            (false, false, false, true, true)
        );
    }

    #[test]
    fn test_runtime_snapshot分類_session承認待ちはworkingでも黄になる() {
        // Given
        let mut waiting = node(
            "waiting-session",
            EXECUTION_ID,
            RuntimeNodeExecutionStatus::WaitingApproval,
        );
        waiting.kind = NodeKindName::Session;
        waiting.session_id = Some("agent-session".to_string());
        waiting.display_command = None;
        let execution = execution();
        let session_activities = std::collections::HashMap::from([(
            test_execution_id("waiting-session"),
            crate::domain::workflow::AgentSessionActivity::Working,
        )]);

        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &std::collections::HashMap::new(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &[waiting],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 10.0,
            execution: &execution,
            session_activities: &session_activities,
            session_display_names: &std::collections::HashMap::new(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        let waiting = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("waiting-session"))
            .unwrap();

        // Then
        assert_eq!(
            waiting.status_classification,
            WorkspaceNodeStatusClassification::Attention
        );
        assert!(waiting.can_approve);
        assert_eq!(
            waiting.activity,
            Some(crate::domain::workflow::AgentSessionActivity::Working)
        );
    }

    #[test]
    fn test_runtime_snapshot操作可否_session活動状態が変わっても不変になる() {
        // Given: Stop 受領済みの実行中 Session と承認待ち Session
        let cases = [
            (
                "stopped-session",
                RuntimeNodeExecutionStatus::Running,
                NodeCompletionSignalState::StopReceived,
            ),
            (
                "waiting-session",
                RuntimeNodeExecutionStatus::WaitingApproval,
                NodeCompletionSignalState::Pending,
            ),
        ];

        for (node_execution_id, status, completion_signals) in cases {
            let mut session = node(node_execution_id, EXECUTION_ID, status);
            session.kind = NodeKindName::Session;
            session.session_id = Some("agent-session".to_string());
            session.display_command = None;
            session.completion_signals = completion_signals;
            let runtime_nodes = [session];

            let execution = execution();

            // When: Node 状態を固定して3つの活動状態を投影する
            let snapshots = [
                crate::domain::workflow::AgentSessionActivity::Working,
                crate::domain::workflow::AgentSessionActivity::AwaitingAnswer,
                crate::domain::workflow::AgentSessionActivity::AwaitingInstruction,
            ]
            .map(|activity| {
                let session_activities = std::collections::HashMap::from([(
                    test_execution_id(node_execution_id),
                    activity,
                )]);
                runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
                    process_presences: &std::collections::HashMap::new(),
                    execution_id: EXECUTION_ID,
                    workflow_name: "workflow",
                    workspace_identity: "/repo",
                    workflow_definition: None,
                    node_executions: &runtime_nodes,
                    delegate_waiting_node_ids: &Default::default(),
                    execution_active: true,
                    started_at: 1.0,
                    updated_at: 10.0,
                    execution: &execution,
                    session_activities: &session_activities,
                    session_display_names: &std::collections::HashMap::new(),
                    runtime_failure_reasons: &Default::default(),
                })
                .unwrap()
            });

            let baseline_leaf = snapshots[0]
                .iter()
                .find(|node| node.node_execution_id.as_deref() == Some(node_execution_id))
                .unwrap();
            let baseline_root = snapshots[0]
                .iter()
                .find(|node| node.node_execution_id.is_none())
                .unwrap();

            // Then: leaf と workflow root の操作可否・resume 不能理由は一致する
            for snapshot in &snapshots[1..] {
                let leaf = snapshot
                    .iter()
                    .find(|node| node.node_execution_id.as_deref() == Some(node_execution_id))
                    .unwrap();
                let root = snapshot
                    .iter()
                    .find(|node| node.node_execution_id.is_none())
                    .unwrap();
                assert_eq!(capability_state(leaf), capability_state(baseline_leaf));
                assert_eq!(capability_state(root), capability_state(baseline_root));
            }
        }
    }

    #[test]
    fn test_session再開可否_終わった実行木の終わったnodeでもプロセスが居なければ再開できる() {
        use crate::domain::workflow::NodeProcessPresence as P;
        for status in [RuntimeNodeExecutionStatus::Completed] {
            // Given
            let mut runtime = node("leaf", EXECUTION_ID, status);
            runtime.kind = NodeKindName::Session;
            runtime.display_command = None;
            runtime.session_id = Some("session".into());
            runtime.completed_at = Some(2.0);
            // When
            let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
                process_presences: &[(test_execution_id("leaf"), P::ConfirmedAbsent)]
                    .into_iter()
                    .collect(),
                execution_id: EXECUTION_ID,
                workflow_name: "workflow",
                workspace_identity: "/repo",
                workflow_definition: None,
                node_executions: &[runtime],
                delegate_waiting_node_ids: &Default::default(),
                execution_active: false,
                started_at: 1.0,
                updated_at: 2.0,
                execution: &execution(),
                session_activities: &Default::default(),
                session_display_names: &Default::default(),
                runtime_failure_reasons: &Default::default(),
            })
            .unwrap();
            // Then
            let leaf = nodes
                .iter()
                .find(|node| node.node_execution_id.as_deref() == Some("leaf"))
                .unwrap();
            assert!(leaf.can_resume_session, "{status:?}");
            assert!(!leaf.can_retry, "{status:?}");
        }
    }

    #[test]
    fn process_presence_controls_leaf_actions_and_attention_without_changing_node_status() {
        use crate::domain::workflow::NodeProcessPresence as P;
        for kind in [NodeKindName::Session, NodeKindName::Command] {
            for presence in [P::Live, P::ConfirmedAbsent, P::Unknown] {
                for signals in [
                    NodeCompletionSignalState::Pending,
                    NodeCompletionSignalState::SubmitReceived,
                    NodeCompletionSignalState::StopReceived,
                ] {
                    let mut runtime =
                        node("leaf", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
                    runtime.kind = kind;
                    runtime.display_command =
                        (kind == NodeKindName::Command).then(|| "true".into());
                    runtime.session_id = (kind == NodeKindName::Session).then(|| "session".into());
                    runtime.completion_signals = signals;
                    let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
                        process_presences: &[(test_execution_id("leaf"), presence)]
                            .into_iter()
                            .collect(),
                        execution_id: EXECUTION_ID,
                        workflow_name: "workflow",
                        workspace_identity: "/repo",
                        workflow_definition: None,
                        node_executions: &[runtime],
                        delegate_waiting_node_ids: &Default::default(),
                        execution_active: true,
                        started_at: 1.0,
                        updated_at: 2.0,
                        execution: &execution(),
                        session_activities: &Default::default(),
                        session_display_names: &Default::default(),
                        runtime_failure_reasons: &Default::default(),
                    })
                    .unwrap();
                    let leaf = nodes
                        .iter()
                        .find(|node| node.node_execution_id.as_deref() == Some("leaf"))
                        .unwrap();
                    assert_eq!(leaf.status, WorkspaceNodeStatus::Running);
                    assert_eq!(leaf.process_presence, presence);
                    assert_eq!(
                        leaf.can_retry,
                        kind == NodeKindName::Command && presence == P::ConfirmedAbsent
                    );
                    assert_eq!(
                        leaf.can_resume_session,
                        kind == NodeKindName::Session && presence == P::ConfirmedAbsent
                    );
                    if presence == P::ConfirmedAbsent {
                        assert_eq!(
                            leaf.status_classification,
                            WorkspaceNodeStatusClassification::Attention
                        );
                    }
                }
            }
        }
    }
}

fn session_kind(model: Option<&str>) -> crate::domain::workflow::NodeKind {
    crate::domain::workflow::NodeKind::Session(crate::domain::workflow::SessionSpec {
        provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
        model: model.map(str::to_owned),
        ..Default::default()
    })
}

fn single_node_workflow(kind: crate::domain::workflow::NodeKind) -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "test".into(),
        description: "test".into(),
        nodes: vec![crate::domain::workflow::NodeDefinition {
            name: "main".into(),
            kind,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn test_sessionノード_providerとmodelを定義から配る() {
    // Given
    let definition = single_node_workflow(session_kind(Some("test-model")));
    let mut runtime = node("session", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
    runtime.kind = NodeKindName::Session;
    runtime.display_command = None;
    // When
    let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
        process_presences: &Default::default(),
        execution_id: EXECUTION_ID,
        workflow_name: "test",
        workspace_identity: "/repo",
        workflow_definition: Some(&definition.load(&mut test_definition_id).unwrap()),
        node_executions: &[runtime],
        delegate_waiting_node_ids: &Default::default(),
        execution_active: true,
        started_at: 1.0,
        updated_at: 2.0,
        execution: &execution(),
        session_activities: &Default::default(),
        session_display_names: &Default::default(),
        runtime_failure_reasons: &Default::default(),
    })
    .unwrap();
    // Then
    let session = nodes
        .iter()
        .find(|node| node.node_execution_id.as_deref() == Some("session"))
        .unwrap();
    assert_eq!(
        session.provider,
        Some(crate::domain::provider_lifecycle::ProviderKind::Codex)
    );
    assert_eq!(session.model.as_deref(), Some("test-model"));
}

#[test]
fn test_model配信_指定のないsessionとcommandは空欄になる() {
    // Given
    for node_kind in [
        session_kind(None),
        crate::domain::workflow::NodeKind::Command(crate::domain::workflow::CommandSpec {
            command: "true".into(),
            env: Default::default(),
        }),
    ] {
        let kind = node_kind.name();
        let definition = single_node_workflow(node_kind);
        let mut runtime = node("current", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
        runtime.kind = kind;
        if kind == NodeKindName::Session {
            runtime.display_command = None;
        }
        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &Default::default(),
            execution_id: EXECUTION_ID,
            workflow_name: "test",
            workspace_identity: "/repo",
            workflow_definition: Some(&definition.load(&mut test_definition_id).unwrap()),
            node_executions: &[runtime],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 2.0,
            execution: &execution(),
            session_activities: &Default::default(),
            session_display_names: &Default::default(),
            runtime_failure_reasons: &Default::default(),
        })
        .unwrap();
        // Then
        assert!(nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("current"))
            .unwrap()
            .model
            .is_none());
    }
}

#[test]
fn test_session起動失敗理由_session未紐づけなら行に載り紐づけ済みなら載らない() {
    for (session_id, expected) in [(None, Some("activation failed")), (Some("session-1"), None)] {
        // Given
        let mut runtime = node("session", EXECUTION_ID, RuntimeNodeExecutionStatus::Running);
        runtime.kind = NodeKindName::Session;
        runtime.display_command = None;
        runtime.session_id = session_id.map(str::to_string);
        // When
        let nodes = runtime_snapshot_nodes(RuntimeSnapshotNodeProjection {
            process_presences: &Default::default(),
            execution_id: EXECUTION_ID,
            workflow_name: "workflow",
            workspace_identity: "/repo",
            workflow_definition: None,
            node_executions: &[runtime],
            delegate_waiting_node_ids: &Default::default(),
            execution_active: true,
            started_at: 1.0,
            updated_at: 2.0,
            execution: &execution(),
            session_activities: &Default::default(),
            session_display_names: &Default::default(),
            runtime_failure_reasons: &[(test_execution_id("session"), "activation failed".into())]
                .into_iter()
                .collect(),
        })
        .unwrap();
        // Then
        let session = nodes
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some("session"))
            .unwrap();
        assert_eq!(session.failure_reason().as_deref(), expected);
    }
}
