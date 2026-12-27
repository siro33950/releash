use super::*;
use crate::domain::workspace_tree::{WorkspaceTreeNode, WorkspaceTreeRepository};
use std::sync::Arc;

#[derive(Default)]
struct Trees {
    results:
        parking_lot::Mutex<std::collections::HashMap<String, Result<WorkspaceTree, WorkflowError>>>,
}

impl Trees {
    fn set(&self, path: &str, result: Result<WorkspaceTree, WorkflowError>) {
        self.results.lock().insert(path.to_string(), result);
    }
}

#[async_trait::async_trait]
impl WorkspaceTreeRepository for Trees {
    async fn load_all_trees(
        &self,
    ) -> Result<(Vec<WorkspaceTree>, Vec<(String, WorkflowError)>), WorkflowError> {
        self.results
            .lock()
            .values()
            .cloned()
            .collect::<Result<Vec<_>, _>>()
            .map(|trees| (trees, Vec::new()))
    }

    async fn load_trees(
        &self,
        workspace_identities: &[WorkspaceIdentity],
    ) -> Vec<Result<WorkspaceTree, WorkflowError>> {
        let results = self.results.lock();
        workspace_identities
            .iter()
            .map(|identity| results[identity.as_str()].clone())
            .collect()
    }

    async fn load_execution_tree(
        &self,
        _: &WorkspaceIdentity,
        _: &str,
    ) -> Result<Option<WorkspaceTree>, WorkflowError> {
        Ok(None)
    }

    async fn load_node_by_session_id(
        &self,
        _: &WorkspaceIdentity,
        _: &str,
    ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
        Ok(None)
    }

    async fn load_node(
        &self,
        _: &WorkspaceIdentity,
        _: &str,
    ) -> Result<Option<WorkspaceTreeNode>, LocalEventQueryError> {
        Ok(None)
    }
}

#[tokio::test]
async fn test_一覧の実行木_初回失敗と再取得の失敗を区別し回復と一覧除外を反映する() {
    // Given
    let mut usecase = super::super::mod_tests::empty_usecase();
    let trees = Arc::new(Trees::default());
    usecase.workspace_nodes = trees.clone();
    // 一覧が渡す場所は走査で読めたものなので、フォルダが無くても（削除中でも）読む。
    let paths = [
        "/repo-worktrees/a".to_string(),
        "/repo-worktrees/b".to_string(),
    ];
    let (a, b) = (paths[0].as_str(), paths[1].as_str());
    trees.set(a, Ok(WorkspaceTree::empty(a)));
    trees.set(b, Err(WorkflowError::technical("store busy")));

    // When
    let first = usecase.retained_workspace_trees(&paths).await;

    // Then
    assert_eq!(first[0], Fetched::ready(WorkspaceTree::empty(a)));
    assert!(!first[1].loaded());
    assert!(first[1]
        .error
        .as_ref()
        .map(|failure| failure.message.as_str())
        .unwrap()
        .contains("store busy"));
    // When
    trees.set(a, Err(WorkflowError::technical("store busy")));
    trees.set(b, Ok(WorkspaceTree::empty(b)));
    let second = usecase.retained_workspace_trees(&paths).await;

    // Then
    assert_eq!(second[0].value, Some(WorkspaceTree::empty(a)));
    assert!(second[0]
        .error
        .as_ref()
        .map(|failure| failure.message.as_str())
        .unwrap()
        .contains("store busy"));
    assert_eq!(second[1], Fetched::ready(WorkspaceTree::empty(b)));
    // When
    usecase.retained_workspace_trees(&paths[1..]).await;
    let returned = usecase.retained_workspace_trees(&paths).await;

    // Then
    assert!(!returned[0].loaded());
    assert!(returned[0].error.is_some());
}
