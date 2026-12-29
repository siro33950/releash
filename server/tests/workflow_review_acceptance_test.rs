#![cfg(debug_assertions)]

use releashd::test_support::workflow_review_acceptance::{
    AcceptanceIngressResult, AcceptanceProvider, NodeExecutionStatus, WorkflowReviewAcceptanceHost,
};

#[tokio::test]
async fn test_sequence配下のレビュー_cwdと開始終了通知を解決し全提出後のstopで裁定を開始する() {
    for isolated_parent in [false, true] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let host = WorkflowReviewAcceptanceHost::new(directory.path());
        let workspace = "/repo-worktrees/development";
        let nodes = r#"
  main: {sequence: {children: [{impl: {next: exit}}]}}
  impl: {sequence: {children: [{implement: {next: inner_check}}, {inner_check: {inputs: {tasks: implement.tasks}, next: exit}}]}}
  implement:
    session: {provider: codex, prompts: {user: [facets/instructions/policy-confirmation.md]}}
    artifact: result
  inner_check: {input: [tasks], sequence: {children: [{inner_review: {inputs: {tasks: tasks}, next: inner_adjudicate}}, {inner_adjudicate: {next: exit}}]}}
  inner_review:
    input: [tasks]
    fanout:
      children:
        - reviewer_claude: {each: tasks, inputs: {task: item}}
        - reviewer_codex: {each: tasks, inputs: {task: item}}
  reviewer_claude:
    input: [task]
    session: {provider: claude, prompts: {user: [facets/instructions/policy-confirmation.md]}}
    artifact: result
  reviewer_codex:
    input: [task]
    session: {provider: codex, prompts: {user: [facets/instructions/policy-confirmation.md]}}
    artifact: result
  inner_adjudicate:
    session: {provider: codex, prompts: {user: [facets/instructions/policy-confirmation.md]}}
    artifact: result
schemas:
  task: string
  result: {type: object, properties: {passed: {type: boolean}, tasks: {type: array, items: task}}, required: [passed]}
"#;
        let nodes = if isolated_parent {
            nodes.replace("impl: {sequence:", "impl: {isolated: true, sequence:")
        } else {
            nodes.to_string()
        };
        let tree = host.start(&nodes, workspace).await;
        let nodes = host.nodes(&tree).await;
        let scope = nodes.iter().find(|node| node.node_name == "impl").unwrap();
        let implement = nodes
            .iter()
            .find(|node| node.node_name == "implement")
            .unwrap();
        host.submit(
            implement.id.as_str(),
            serde_json::json!({"passed": false,"tasks":["a","b","c"]}),
        )
        .await;
        host.stop_implementation(&tree, implement).await;
        let reviewers: Vec<_> = host
            .nodes(&tree)
            .await
            .into_iter()
            .filter(|node| node.node_name.starts_with("reviewer_"))
            .collect();
        assert_eq!(reviewers.len(), 6);

        let mut launches = Vec::new();
        for reviewer in &reviewers {
            let session_id = host.connected_session(&tree, reviewer).await.unwrap();
            let provider = if reviewer.node_name.starts_with("reviewer_claude") {
                AcceptanceProvider::Claude
            } else {
                AcceptanceProvider::Codex
            };
            let launch = host.arm(&session_id, provider).await;
            let provider_session_id = format!("provider-{session_id}");

            // When
            assert_eq!(
                host.session_started(&launch, &provider_session_id).await,
                AcceptanceIngressResult::Applied
            );

            // Then
            let (worktree_path, associated_provider_session) =
                host.session_context(&session_id).await;
            assert_eq!(
                associated_provider_session.as_deref(),
                Some(provider_session_id.as_str())
            );
            assert_eq!(worktree_path, host.launched_cwd(reviewer.id.as_str()));
            assert_eq!(
                worktree_path,
                scope
                    .inheritance
                    .own_worktree()
                    .map_or(workspace, |worktree| worktree.path.as_str())
            );
            host.submit(reviewer.id.as_str(), serde_json::json!({"passed": true}))
                .await;
            launches.push((launch, provider_session_id));
        }

        for (reviewer, (launch, provider_session_id)) in reviewers.iter().zip(launches) {
            // Given
            let before = host.nodes(&tree).await;
            assert!(!before
                .iter()
                .any(|node| node.node_name == "inner_adjudicate"));
            assert_eq!(
                before
                    .iter()
                    .find(|node| node.id == reviewer.id)
                    .unwrap()
                    .status,
                NodeExecutionStatus::Running
            );

            // When
            assert_eq!(
                host.stop_observed(&launch, &provider_session_id).await,
                AcceptanceIngressResult::Applied
            );

            // Then
            let (provider_sessions, stops) = host.session_facts(&tree, reviewer.id.as_str()).await;
            assert!(provider_sessions.contains(&provider_session_id));
            assert_eq!(stops, 1);
            assert_eq!(
                host.nodes(&tree)
                    .await
                    .iter()
                    .find(|node| node.id == reviewer.id)
                    .unwrap()
                    .status,
                NodeExecutionStatus::Completed
            );
        }

        let adjudicate = host
            .nodes(&tree)
            .await
            .into_iter()
            .find(|node| node.node_name == "inner_adjudicate")
            .unwrap();
        assert_eq!(adjudicate.status, NodeExecutionStatus::Running);
        assert!(host.connected_session(&tree, &adjudicate).await.is_some());
        assert!(host.is_activated(adjudicate.id.as_str()));
    }
}
