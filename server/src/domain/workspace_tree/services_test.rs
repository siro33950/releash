pub(crate) mod tests {
    use super::super::*;
    use crate::domain::workflow::NodeCompletionSignalState;
    use crate::domain::workspace_tree::{WorkspaceNodeStatus, WorkspaceNodeStatusClassification};

    fn node(
        id: &str,
        parent_id: Option<&str>,
        sibling_order: u64,
        kind: WorkspaceNodeKind,
        execution_id: Option<&str>,
    ) -> WorkspaceTreeNode {
        WorkspaceTreeNode {
            process_presence: Default::default(),

            worktree: None,
            id: id.to_string(),
            parent_id: parent_id.map(str::to_string),
            sibling_order,
            kind,
            title: id.to_string(),
            status: WorkspaceNodeStatus::Running,
            status_classification: WorkspaceNodeStatusClassification::Active,
            background_failure: false,
            activity: (kind == WorkspaceNodeKind::WorkflowSession)
                .then(crate::domain::agent_session::SessionActivity::default),
            error_reason: None,
            updated_at_bits: 0.0_f64.to_bits(),
            execution_id: execution_id.map(str::to_string),
            node_execution_id: None,
            node_name: None,
            attempt: None,
            retry_predecessor_id: None,
            past_attempt_ids: Vec::new(),
            is_retry_history: false,
            completion_signals: NodeCompletionSignalState::Pending,
            has_artifact: false,
            session: Default::default(),
            model: None,
            provider: None,
            can_rename: false,
            can_approve: false,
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

    #[test]
    fn test_アーカイブ_対象のワークフローの枝だけを隠す() {
        // Given
        use crate::domain::workspace_tree::{WorkspaceStructureFact, WorkspaceTreeProjector};
        let execution_id = "00000000-0000-4000-8000-000000000001";
        let mut tree = WorkspaceTree::empty("/repo");
        tree = WorkspaceTreeProjector::project(
            tree,
            [WorkspaceStructureFact::WorkflowStarted {
                execution_id: execution_id.to_string(),
                workflow_name: "review".to_string(),
                worktree_path: "/repo".to_string(),

                timestamp: 1.0,
            }],
        )
        .unwrap();
        // When
        let hidden = WorkspaceTreeVisibilityPolicy::hidden_branch_ids(&tree, [execution_id]);
        // Then
        assert_eq!(hidden, HashSet::from([execution_id.to_string()]));
        assert_eq!(tree.nodes().len(), 1);
        assert!(WorkspaceTreeVisibilityPolicy::hidden_branch_ids(&tree, ["other"]).is_empty());
    }

    #[test]
    fn test_公開ルート_実行ごとに最初の表示対象の直下の子を使う() {
        // Given
        let mut retry = node(
            "retry-history",
            Some("owner-a"),
            0,
            WorkspaceNodeKind::WorkflowSession,
            Some("execution-a"),
        );
        retry.is_retry_history = true;
        let nodes = vec![
            node(
                "owner-a",
                None,
                0,
                WorkspaceNodeKind::Workflow,
                Some("execution-a"),
            ),
            retry,
            node(
                "third",
                Some("owner-a"),
                1,
                WorkspaceNodeKind::WorkflowCommand,
                Some("execution-a"),
            ),
            node(
                "grandchild",
                Some("first"),
                0,
                WorkspaceNodeKind::WorkflowCommand,
                Some("execution-a"),
            ),
            node(
                "second",
                Some("owner-a"),
                2,
                WorkspaceNodeKind::WorkflowCommand,
                Some("execution-a"),
            ),
            node(
                "first",
                Some("owner-a"),
                1,
                WorkspaceNodeKind::Sequence,
                Some("execution-a"),
            ),
            node(
                "owner-b",
                None,
                1,
                WorkspaceNodeKind::Workflow,
                Some("execution-b"),
            ),
            node(
                "session-root",
                Some("owner-b"),
                0,
                WorkspaceNodeKind::WorkflowSession,
                Some("execution-b"),
            ),
        ];

        // When
        let roots = WorkspacePublicRoot::all(&nodes);

        // Then
        assert_eq!(roots.len(), 2);
        for (execution, owner, child) in [
            ("execution-a", "owner-a", "first"),
            ("execution-b", "owner-b", "session-root"),
        ] {
            let root = roots
                .iter()
                .find(|root| root.public_id() == execution)
                .unwrap();
            assert_eq!(root.owner().id, owner);
            assert_eq!(root.node().id, child);
        }
    }

    #[test]
    fn public_root_lookups_share_the_same_resolved_relationship() {
        let nodes = vec![
            node(
                "owner",
                None,
                0,
                WorkspaceNodeKind::Workflow,
                Some("execution"),
            ),
            node(
                "root",
                Some("owner"),
                0,
                WorkspaceNodeKind::Fanout,
                Some("execution"),
            ),
            node(
                "child",
                Some("owner"),
                1,
                WorkspaceNodeKind::WorkflowCommand,
                Some("execution"),
            ),
        ];

        let by_execution = WorkspacePublicRoot::for_execution(&nodes, "execution").unwrap();
        let by_node = WorkspacePublicRoot::for_node(&nodes, "root").unwrap();

        assert_eq!(by_execution, by_node);
        assert!(WorkspacePublicRoot::for_node(&nodes, "child").is_none());
    }

    #[test]
    fn test_public_root表示名_public_root_nodeではなくownerのtitleを返す() {
        // Given
        let mut owner = node(
            "owner",
            None,
            0,
            WorkspaceNodeKind::Workflow,
            Some("execution"),
        );
        owner.title = "01_author-spec".to_string();
        let mut public_root = node(
            "root",
            Some("owner"),
            0,
            WorkspaceNodeKind::Sequence,
            Some("execution"),
        );
        public_root.title = "main".to_string();
        let nodes = vec![owner, public_root];

        // When
        let public_root = WorkspacePublicRoot::for_execution(&nodes, "execution").unwrap();

        // Then
        assert_eq!(public_root.public_title(), "01_author-spec");
    }

    #[test]
    fn test_public_root表示名_単独session実行木はnode自身のtitleを返す() {
        let mut owner = node(
            "execution",
            None,
            0,
            WorkspaceNodeKind::Workflow,
            Some("execution"),
        );
        owner.title = "session".to_string();
        let mut session = node(
            "root",
            Some("execution"),
            0,
            WorkspaceNodeKind::WorkflowSession,
            Some("execution"),
        );
        session.node_execution_id = Some("execution".to_string());
        session.node_name = Some("session".to_string());
        session.attempt = Some(1);
        session.title = "Provider title".to_string();
        let nodes = vec![owner, session];

        let public_root = WorkspacePublicRoot::for_execution(&nodes, "execution").unwrap();

        assert_eq!(public_root.public_title(), "Provider title");
    }
    #[test]
    fn test_node解決_実行idは公開rootの別名で通常idは対象nodeを返す() {
        // Given
        let nodes = vec![
            node(
                "execution",
                None,
                0,
                WorkspaceNodeKind::Workflow,
                Some("execution"),
            ),
            node(
                "root",
                Some("execution"),
                0,
                WorkspaceNodeKind::Sequence,
                Some("execution"),
            ),
            node(
                "child",
                Some("root"),
                0,
                WorkspaceNodeKind::WorkflowCommand,
                Some("execution"),
            ),
        ];

        // When
        let alias = WorkspacePublicRoot::resolve_node(&nodes, "execution").unwrap();
        let child = WorkspacePublicRoot::resolve_node(&nodes, "child").unwrap();

        // Then
        let mut expected = nodes[1].clone();
        expected.id = "execution".to_string();
        assert_eq!(alias, expected);
        assert_eq!(child, nodes[2]);
        assert_eq!(
            WorkspacePublicRoot::resolve_node(&nodes, "root"),
            Some(nodes[1].clone())
        );
        assert!(WorkspacePublicRoot::resolve_node(&nodes, "missing").is_none());
        assert_eq!(nodes[1].id, "root");
    }
}
