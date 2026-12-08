use super::*;

#[test]
fn command_env_includes_worktree_path() {
    use crate::domain::workflow::{CommandLaunch, ExecutionTreeId, NodeExecutionId};
    let input = CommandLaunch {
        execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
        worktree_path: "/repo/worktree".into(),
        command: "true".into(),
        definition_env: vec![
            ("DOC".into(), "document".into()),
            (
                "RELEASH_WORKTREE_PATH".into(),
                "/definition/attempted-override".into(),
            ),
        ],
        session_id: None,
    };
    let env = command_env(&input);

    assert!(env.contains(&("DOC".to_string(), "document".to_string())));
    assert!(env.contains(&(
        "RELEASH_WORKTREE_PATH".to_string(),
        "/repo/worktree".to_string()
    )));
    assert_eq!(
        env.iter()
            .rev()
            .find(|(name, _)| name == "RELEASH_WORKTREE_PATH")
            .map(|(_, value)| value.as_str()),
        Some("/repo/worktree")
    );
}

mod restored_memory_cases {
    use super::super::*;
    use crate::adaptor::gateway::workflow::test_helpers::*;
    use std::sync::Arc;

    #[tokio::test]
    pub async fn test_committed_runtime_effects_停止失敗後も残りのagent_sessionを停止する() {
        let stop_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sessions: Arc<dyn WorkflowAgentSessionPort> =
            Arc::new(RecordingWorkflowAgentSessions {
                stop_calls: stop_calls.clone(),
                prepare_calls: Arc::new(std::sync::Mutex::new(Vec::new())),
                provider_running_checks: Arc::new(std::sync::Mutex::new(Vec::new())),
                recovery_fails: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                failing_agent_session_id: "agent-session-1".to_string(),
            });

        WorkflowRuntimeHost::run_committed_runtime_effects(
            sessions,
            vec![
                WorkflowRuntimeEffect::BroadcastState,
                WorkflowRuntimeEffect::StopWorkflowAgentSession {
                    node_execution_id: "node-1".to_string(),
                    agent_session_id: "agent-session-1".to_string(),
                },
                WorkflowRuntimeEffect::StopWorkflowAgentSession {
                    node_execution_id: "node-2".to_string(),
                    agent_session_id: "agent-session-2".to_string(),
                },
            ],
        )
        .await;

        assert_eq!(
            stop_calls.lock().unwrap().as_slice(),
            &[
                ("node-1".to_string(), "agent-session-1".to_string()),
                ("node-2".to_string(), "agent-session-2".to_string()),
            ]
        );
    }
}
