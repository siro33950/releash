use crate::usecase_workflow_execution_progress_test_helpers::archive_fixture;
use crate::usecase_workflow_execution_progress_test_helpers::archive_fixture_with_resolver;
use crate::usecase_workflow_execution_progress_test_helpers::archive_workflow;
use crate::usecase_workflow_execution_progress_test_helpers::tree_status;
use crate::usecase_workflow_execution_progress_test_helpers::ArchiveFixture;
use releashd::test_support::integration::platform::{
    StreamVersion, TechnicalFailure, TechnicalFailureNature, WorkspaceState, WorkspaceStateError,
};
use releashd::test_support::integration::repository::WorkspaceStateRepository;
use releashd::test_support::integration::subscriptions::StateChangeSource;
use releashd::test_support::integration::workflow::ExecutionStatus;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveRepository;
use releashd::test_support::integration::workflow::ManagedWorktreeService;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workspace::{WorkspaceIdentity, WorkspaceTreeRepository};
use std::sync::Arc;

#[tokio::test]
pub async fn test_実行木のアーカイブ_実行中に二度要求しても一度だけ記録し状態を保つ() {
    // Given
    let fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    // When / Then
    for _ in 0..2 {
        fixture.runtime.archive_execution_tree(&id).await.unwrap();
    }
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|row| matches!(row.fact, NodeFact::ArchiveRequested(_)))
            .count(),
        1
    );
    assert_eq!(
        tree_status(&fixture.store, &id).await,
        ExecutionStatus::Running
    );
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_実行木変更の受理_削除との競合と排他記録の保存不能を区別する() {
    use releashd::test_support::integration::repository::FileWorktreeOperationLocks;

    use releashd::test_support::integration::platform::WorktreeOperations;
    // Given
    let mut fixture = archive_fixture();
    let directory = tempfile::tempdir().unwrap();
    fixture
        .runtime
        .test_replace_worktree_operations(Arc::new(WorktreeOperations::new(Arc::new(
            FileWorktreeOperationLocks::new(directory.path()),
        ))));
    let deletion = fixture
        .runtime
        .test_worktree_operations()
        .delete("/repo")
        .await
        .unwrap();
    // When / Then
    assert!(matches!(
        fixture.runtime.begin_worktree_mutation("/repo"),
        Err(WorkflowError::Conflict(_))
    ));
    drop(deletion);
    std::fs::remove_dir_all(directory.path().join("worktree-operations")).unwrap();
    std::fs::write(directory.path().join("worktree-operations"), "unavailable").unwrap();
    assert!(matches!(
        fixture.runtime.begin_worktree_mutation("/repo"),
        Err(WorkflowError::Technical(_))
    ));
}

#[tokio::test]
pub async fn test_実行木archive_同じworktreeのworkflowと複数sessionをすべて片付ける() {
    use releashd::test_support::integration::workflow::SessionExecutionTreeRootFacts;
    // Given
    let fixture = archive_fixture();
    let workflow = archive_workflow(&fixture).await;
    let ids = [
        "agent-session-00000000000040008000000000000111",
        "agent-session-00000000000040008000000000000112",
    ];
    for id in ids {
        let facts = SessionExecutionTreeRootFacts::new(
            id,
            releashd::test_support::integration::workflow::new_definition_id(),
            "/missing/worktree",
            "/missing/worktree",
            releashd::test_support::integration::providers::ProviderKind::Codex,
            None,
        )
        .unwrap();
        releashd::test_support::integration::workflow::append_fact_batch_for_seed(
            &fixture.store,
            &facts.into_facts(),
            1,
            id,
        )
        .unwrap();
        fixture
            .sessions
            .live_sessions
            .lock()
            .unwrap()
            .insert(id.into());
    }
    // When
    fixture
        .runtime
        .archive_worktree("/missing/worktree")
        .await
        .unwrap();
    // Then
    for id in [workflow.as_str(), ids[0], ids[1]] {
        assert_eq!(
            tree_status(&fixture.store, id).await,
            ExecutionStatus::Running
        );
    }
    assert!(fixture.sessions.live_sessions.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_実行木restore_所属worktreeが利用不可なら事実を追記しない() {
    struct UnavailableWorktree(std::sync::atomic::AtomicBool);
    #[async_trait::async_trait]
    impl ManagedWorktreeService for UnavailableWorktree {
        async fn resolve(
            &self,
            path: &str,
        ) -> Result<releashd::test_support::integration::workflow::ManagedWorktree, WorkflowError>
        {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                Err(WorkflowError::Validation("worktree unavailable".into()))
            } else {
                let path = path.to_string();
                Ok(
                    releashd::test_support::integration::workflow::ManagedWorktree::new(
                        path.clone(),
                        path,
                        releashd::test_support::integration::workflow::RepositoryTrust::Undecided,
                    ),
                )
            }
        }
        async fn has_repository_layer(
            &self,
            _: &releashd::test_support::integration::workflow::ManagedWorktree,
        ) -> Result<bool, releashd::test_support::integration::workflow::WorkflowError> {
            Ok(false)
        }
    }
    // Given
    let resolver = Arc::new(UnavailableWorktree(Default::default()));
    let fixture = archive_fixture_with_resolver(resolver.clone());
    let id = archive_workflow(&fixture).await;
    fixture.runtime.archive_execution_tree(&id).await.unwrap();
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    // When
    resolver.0.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(fixture.runtime.restore_execution_tree(&id).await.is_err());
    // Then
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap(),
        before
    );
}

#[tokio::test]
pub async fn test_終了済み実行木_archiveとrestore成功後だけ所属worktreeの購読を更新する() {
    use releashd::test_support::integration::subscriptions::StateChangeSource;
    // Given
    let mut fixture = archive_fixture();
    let id = archive_workflow(&fixture).await;
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &id)
            .await
            .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        &records[0].meta,
        &NodeFact::ExecutionCompleted,
        2000,
    )
    .await
    .unwrap();
    let publisher = releashd::test_support::integration::subscriptions::test_subscriptions();
    let mut changes = releashd::test_support::integration::subscriptions::changes(&publisher);
    fixture.runtime = fixture.runtime.with_state_publisher(publisher);
    // When / Then
    fixture.runtime.archive_execution_tree(&id).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree("/missing/worktree".into())
    );
    fixture.runtime.restore_execution_tree(&id).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree("/missing/worktree".into())
    );
    assert!(fixture
        .runtime
        .archive_execution_tree("missing")
        .await
        .is_err());
    assert!(fixture
        .runtime
        .restore_execution_tree("missing")
        .await
        .is_err());
    assert!(changes.try_recv().is_err());
}

#[tokio::test]
pub async fn test_実行木archiveとrestore_workspace識別子と異なるworktreeパスを通知する() {
    // Given
    let mut fixture = archive_fixture();
    let id = "agent-session-00000000000040008000000000000113";
    let facts = SessionExecutionTreeRootFacts::new(
        id,
        releashd::test_support::integration::workflow::new_definition_id(),
        "/workspace",
        "/missing/worktree",
        releashd::test_support::integration::providers::ProviderKind::Codex,
        None,
    )
    .unwrap();
    let meta = facts.meta.clone();
    releashd::test_support::integration::workflow::append_fact_batch_for_seed(
        &fixture.store,
        &facts.into_facts(),
        1,
        id,
    )
    .unwrap();
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        &meta,
        &NodeFact::ExecutionCompleted,
        2,
    )
    .await
    .unwrap();
    let target = fixture.repository.location(id).await.unwrap();
    assert_ne!(target.workspace_identity, target.worktree_path);
    let publisher = releashd::test_support::integration::subscriptions::test_subscriptions();
    let mut changes = releashd::test_support::integration::subscriptions::changes(&publisher);
    fixture.runtime = fixture.runtime.with_state_publisher(publisher);
    // When / Then
    fixture.runtime.archive_execution_tree(id).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree(target.worktree_path.clone())
    );
    fixture.runtime.restore_execution_tree(id).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree(target.worktree_path)
    );
    assert!(changes.try_recv().is_err());
}

#[tokio::test]
async fn test_実行木archiveとrestore_sessionタブを増減して選択を保つ() {
    use releashd::test_support::integration::platform::{
        PaneLayout, PaneTab, PaneTabKind, StreamVersion, WorkspaceState,
    };
    use releashd::test_support::integration::repository::WorkspaceStateRepository;
    use releashd::test_support::integration::workspace::{
        WorkspaceIdentity, WorkspaceTreeRepository,
    };
    // Given
    for stop_fails in [false, true] {
        let mut fixture = archive_fixture();
        let publisher = releashd::test_support::integration::subscriptions::test_subscriptions();
        let mut changes = releashd::test_support::integration::subscriptions::changes(&publisher);
        fixture.runtime = fixture.runtime.with_state_publisher(publisher);
        let execution_id = archive_workflow(&fixture).await;
        let target = fixture.repository.location(&execution_id).await.unwrap();
        let tree = fixture
            .trees
            .load_execution_tree(
                &WorkspaceIdentity::new(&target.workspace_identity),
                &execution_id,
            )
            .await
            .unwrap()
            .unwrap();
        assert!(tree
            .nodes()
            .iter()
            .any(|node| node.session.current().is_some()));
        let selected = PaneTab {
            id: "selected".into(),
            kind: PaneTabKind::Terminal,
            node_id: None,
            agent_session_id: None,
        };
        let mut state = WorkspaceState {
            panes: Some(
                PaneLayout::pane(
                    "pane".into(),
                    vec![selected.clone()],
                    Some(selected.id.clone()),
                )
                .unwrap(),
            ),
            ..WorkspaceState::default()
        };
        state.add_execution_tabs(&tree);
        fixture
            .workspace_states
            .save(
                &target.workspace_identity,
                state.clone(),
                StreamVersion::zero(),
            )
            .await
            .unwrap();
        fixture
            .sessions
            .stop_fails
            .store(stop_fails, std::sync::atomic::Ordering::SeqCst);
        // When
        let result = fixture.runtime.archive_execution_tree(&execution_id).await;
        // Then
        assert_eq!(result.is_err(), stop_fails);
        assert_eq!(
            fixture
                .repository
                .archive_snapshot_for(std::slice::from_ref(&execution_id))
                .await
                .unwrap()
                .records
                .len(),
            1
        );
        assert_eq!(
            changes.try_recv().unwrap(),
            StateChangeSource::Worktree(target.worktree_path.clone())
        );
        let (_, archived) = fixture
            .workspace_states
            .read(&target.workspace_identity)
            .await
            .unwrap();
        let mut expected = state.clone();
        expected.panes =
            Some(PaneLayout::pane("pane".into(), vec![selected], Some("selected".into())).unwrap());
        assert_eq!(archived, Some(expected));
        // When
        fixture
            .runtime
            .restore_execution_tree(&execution_id)
            .await
            .unwrap();
        // Then
        let (_, restored) = fixture
            .workspace_states
            .read(&target.workspace_identity)
            .await
            .unwrap();
        assert_eq!(restored, Some(state));
    }
}

#[tokio::test]
async fn test_実行木archive_タブ保存失敗時に技術エラーを返し所属worktreeに通知して配置を保つ() {
    // Given
    let (fixture, execution_id, with_tabs, mut changes) = prepare_archive_with_tabs(false).await;
    let target = fixture.repository.location(&execution_id).await.unwrap();
    *fixture.workspace_states.next_save_error.lock() = Some(tab_save_failure());
    // When
    let archived = fixture.runtime.archive_execution_tree(&execution_id).await;
    // Then
    assert!(matches!(archived, Err(WorkflowError::Technical(_))));
    assert!(fixture.workspace_states.next_save_error.lock().is_none());
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree(target.worktree_path.clone())
    );
    let (_, unchanged) = fixture
        .workspace_states
        .read(&target.workspace_identity)
        .await
        .unwrap();
    assert_eq!(unchanged, Some(with_tabs));
    assert!(changes.try_recv().is_err());
}

#[tokio::test]
async fn test_実行木archive_session停止とタブ保存が失敗すると停止エラーを返す() {
    // Given
    let (fixture, execution_id, _, _) = prepare_archive_with_tabs(true).await;
    *fixture.workspace_states.next_save_error.lock() = Some(tab_save_failure());
    // When
    let archived = fixture.runtime.archive_execution_tree(&execution_id).await;
    // Then
    assert!(
        matches!(archived, Err(WorkflowError::Technical(ref message)) if message.to_string() == "stop failed")
    );
    assert!(fixture.workspace_states.next_save_error.lock().is_none());
}

#[tokio::test]
async fn test_実行木restore_タブ保存失敗時に技術エラーを返し所属worktreeに通知して配置を保つ() {
    // Given
    let (fixture, execution_id, _, changes) = prepare_archive_with_tabs(false).await;
    let target = fixture.repository.location(&execution_id).await.unwrap();
    fixture
        .runtime
        .archive_execution_tree(&execution_id)
        .await
        .unwrap();
    let mut changes = changes.resubscribe();
    *fixture.workspace_states.next_save_error.lock() = Some(tab_save_failure());
    // When
    let restored = fixture.runtime.restore_execution_tree(&execution_id).await;
    // Then
    assert!(matches!(restored, Err(WorkflowError::Technical(_))));
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::Worktree(target.worktree_path)
    );
    let (_, unchanged) = fixture
        .workspace_states
        .read(&target.workspace_identity)
        .await
        .unwrap();
    assert_eq!(unchanged, Some(WorkspaceState::default()));
    assert!(changes.try_recv().is_err());
}
fn tab_save_failure() -> WorkspaceStateError {
    WorkspaceStateError::Technical(TechnicalFailure {
        nature: TechnicalFailureNature::Other,
        message: "tab save failed".into(),
    })
}

async fn prepare_archive_with_tabs(
    stop_fails: bool,
) -> (
    ArchiveFixture,
    String,
    WorkspaceState,
    tokio::sync::broadcast::Receiver<StateChangeSource>,
) {
    let mut fixture = archive_fixture();
    let execution_id = archive_workflow(&fixture).await;
    let target = fixture.repository.location(&execution_id).await.unwrap();
    let tree = fixture
        .trees
        .load_execution_tree(
            &WorkspaceIdentity::new(&target.workspace_identity),
            &execution_id,
        )
        .await
        .unwrap()
        .unwrap();
    let mut with_tabs = WorkspaceState::default();
    with_tabs.add_execution_tabs(&tree);
    assert_ne!(with_tabs, WorkspaceState::default());
    fixture
        .workspace_states
        .save(
            &target.workspace_identity,
            with_tabs.clone(),
            StreamVersion::zero(),
        )
        .await
        .unwrap();
    let publisher = releashd::test_support::integration::subscriptions::test_subscriptions();
    let changes = releashd::test_support::integration::subscriptions::changes(&publisher);
    fixture.runtime = fixture.runtime.with_state_publisher(publisher);
    fixture
        .sessions
        .stop_fails
        .store(stop_fails, std::sync::atomic::Ordering::SeqCst);
    (fixture, execution_id, with_tabs, changes)
}
