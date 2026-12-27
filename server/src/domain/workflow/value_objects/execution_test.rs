pub(crate) mod tests {
    use super::super::*;
    use crate::domain::workflow::services::test_helpers::execution_id;

    #[test]
    fn test_workflow状態_実行中と完了と読み込めない状態の語彙と操作可否を保つ() {
        // Given / When / Then
        for (status, name, active, finished) in [
            (ExecutionStatus::Running, "running", true, false),
            (ExecutionStatus::Completed, "completed", false, true),
            (ExecutionStatus::Unreadable, "unreadable", false, false),
        ] {
            assert_eq!(status.as_str(), name);
            assert_eq!(status.is_active(), active);
            assert_eq!(status.is_finished(), finished);
        }
    }

    #[test]
    fn retryable_node_ids_only_include_the_latest_current_attempt() {
        // Given
        let node = |id: &str, node_name: &str, attempt: u32| NodeExecution {
            superseded_by: (id == "review-1").then(|| execution_id("review-2")),
            worktree: None,
            id: execution_id(id),
            execution_id: "execution-1".to_string(),
            node_name: node_name.to_string(),
            kind: crate::domain::workflow::NodeKindName::Command,
            attempt,
            status: if id == "review-1" {
                crate::domain::workflow::NodeExecutionStatus::Completed
            } else {
                crate::domain::workflow::NodeExecutionStatus::Running
            },
            session_id: None,
            display_command: None,
            shell: None,
            cwd: None,
            result_summary: None,
            artifact: None,
            token_usage: None,
            process_presence: crate::domain::workflow::NodeProcessPresence::ConfirmedAbsent,
            parent: None,
            completion_signals: crate::domain::workflow::NodeCompletionSignalState::Pending,
            started_at: 1.0,
            completed_at: None,
        };
        let execution = ExecutionTree {
            id: "execution-1".to_string(),
            workflow_name: "review".to_string(),
            status: ExecutionStatus::Running,
            current_node: Some("review".to_string()),
            worktree_path: "/repo".to_string(),
            started_at: 1.0,
            updated_at: 2.0,
            completed_at: None,
            total_token_usage: TokenUsage::default(),
            node_executions: vec![
                node("review-1", "review", 1),
                node("review-2", "review", 2),
                node("other-1", "other", 1),
                NodeExecution {
                    kind: crate::domain::workflow::NodeKindName::Session,
                    ..node("unattached", "plan", 1)
                },
                NodeExecution {
                    kind: crate::domain::workflow::NodeKindName::Session,
                    session_id: Some("agent".into()),
                    ..node("attached", "implement", 1)
                },
            ],
            artifacts: Vec::new(),
            fanouts: Vec::new(),
            approval_target: None,
        };

        // When / Then
        assert_eq!(
            execution.retryable_node_execution_ids(),
            std::collections::HashSet::from([
                execution_id("review-2"),
                execution_id("other-1"),
                execution_id("unattached")
            ])
        );
    }
}
