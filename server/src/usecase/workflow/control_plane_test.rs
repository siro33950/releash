use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::{
    definition_fixture, definition_id_source, execution_from_definition, id_source,
};
use crate::usecase::workflow::test_helpers::startup::{progress, FailedStartup};

#[test]
fn test_自動承認_承認待ちになった実行だけを対象にする() {
    // Given
    let mut main = definition_fixture::codex_session("main");
    main.completion = crate::domain::workflow::NodeCompletion::require_approval();
    let mut tree = execution_from_definition(definition_fixture::workflow("wf", vec![main]));
    tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
        .unwrap();
    let node = tree.node_executions()[0].id.clone();
    assert!(auto_approval_request(&tree).is_none());
    // When
    tree.mark_node_waiting_approval(&node, 2.0);
    // Then
    assert_eq!(
        auto_approval_request(&tree),
        Some(ApprovalCommand {
            execution_id: tree.id.clone(),
            node_name: "main".into(),
            node_execution_id: Some(node),
            comment: None,
        })
    );
}

#[tokio::test]
async fn test_自動承認_設定が無効なら承認待ちの木を読み込まない() {
    // Given
    let reads = Arc::new(FailedStartup::default());
    let control = WorkflowControlPlaneUsecase::new(
        crate::test_support::retry::test_retrying(),
        progress(reads.clone()),
        crate::test_support::terminal_config(""),
    );
    // When
    control
        .auto_approve_if_needed(Some(ApprovalCommand {
            execution_id: "00000000-0000-4000-8000-000000000001".into(),
            node_name: "approval".into(),
            node_execution_id: None,
            comment: None,
        }))
        .await
        .unwrap();
    // Then
    assert_eq!(reads.0.load(std::sync::atomic::Ordering::SeqCst), 0);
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
    let error = crate::usecase::workflow::command::WorkflowRuntimeCommandPreflight
        .validate_approval(&command)
        .unwrap_err();
    // Then
    assert!(matches!(error, WorkflowError::Validation(_)));
}
