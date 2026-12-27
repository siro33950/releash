use super::super::test_helpers::{state_with_panes, Store};
use super::super::test_support::MemoryWorkspaceStateRepository;
use super::*;
use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
use crate::domain::workspace_state::value_objects::pane_layout::{
    PaneLayout, PaneTab, PaneTabKind,
};
use crate::domain::workspace_tree::{WorkspaceTree, WorkspaceTreeNode};
use parking_lot::Mutex;

#[test]
fn test_タブ保存エラー_workflowの分類と技術的失敗を保持する() {
    // Given / When / Then
    assert_eq!(
        conflict_progress(&WorkspaceStateError::VersionConflict),
        Some(AttemptProgress::Reload)
    );
    assert_eq!(conflict_progress(&WorkspaceStateError::InvalidLayout), None);
    assert!(matches!(
        workflow_error(WorkspaceStateError::VersionConflict),
        WorkflowError::Conflict(_)
    ));
    assert!(matches!(
        workflow_error(WorkspaceStateError::InvalidLayout),
        WorkflowError::CorruptStoredState(_)
    ));
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let failure = TechnicalFailure {
            nature,
            message: "save failure".into(),
        };
        assert_eq!(
            conflict_progress(&WorkspaceStateError::Technical(failure.clone())),
            None
        );
        assert_eq!(
            workflow_error(WorkspaceStateError::Technical(failure.clone())),
            WorkflowError::Technical(failure.into())
        );
    }
}

struct Trees {
    tree: Option<WorkspaceTree>,
    calls: parking_lot::Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl WorkspaceTreeRepository for Trees {
    async fn load_all_trees(
        &self,
    ) -> Result<(Vec<WorkspaceTree>, Vec<(String, WorkflowError)>), WorkflowError> {
        Ok((self.tree.clone().into_iter().collect(), Vec::new()))
    }

    async fn load_execution_tree(
        &self,
        workspace: &WorkspaceIdentity,
        execution: &str,
    ) -> Result<Option<WorkspaceTree>, WorkflowError> {
        self.calls
            .lock()
            .push((workspace.as_str().into(), execution.into()));
        Ok(self.tree.clone())
    }

    async fn load_trees(
        &self,
        _: &[WorkspaceIdentity],
    ) -> Vec<Result<WorkspaceTree, WorkflowError>> {
        panic!("unexpected workspace read")
    }

    async fn load_node_by_session_id(
        &self,
        _: &WorkspaceIdentity,
        _: &str,
    ) -> Result<Option<WorkspaceTreeNode>, crate::domain::local_event::LocalEventQueryError> {
        panic!("unexpected session read")
    }

    async fn load_node(
        &self,
        _: &WorkspaceIdentity,
        _: &str,
    ) -> Result<Option<WorkspaceTreeNode>, crate::domain::local_event::LocalEventQueryError> {
        panic!("unexpected node read")
    }
}

fn tab(id: &str, session: Option<&str>) -> PaneTab {
    PaneTab {
        id: id.into(),
        kind: PaneTabKind::Session,
        node_id: None,
        agent_session_id: session.map(Into::into),
    }
}

fn execution_tree() -> WorkspaceTree {
    use crate::domain::agent_session::AgentSessionActivity;
    use crate::domain::workflow::{NodeCompletionSignalState, NodeProcessPresence};
    use crate::domain::workspace_tree::{
        WorkspaceNodeKind, WorkspaceNodeStatus, WorkspaceNodeStatusClassification, WorkspaceTree,
        WorkspaceTreeNode,
    };
    let root = WorkspaceTreeNode {
        worktree: None,
        id: "execution".into(),
        parent_id: None,
        sibling_order: 0,
        kind: WorkspaceNodeKind::Workflow,
        title: "workflow".into(),
        status: WorkspaceNodeStatus::Running,
        process_presence: NodeProcessPresence::Unknown,
        status_classification: WorkspaceNodeStatusClassification::Idle,
        background_failure: false,
        activity: None,
        error_reason: None,
        updated_at_bits: 1.0_f64.to_bits(),
        execution_id: Some("execution".into()),
        node_execution_id: None,
        node_name: None,
        attempt: None,
        retry_predecessor_id: None,
        past_attempt_ids: vec![],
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
    };
    let mut nodes = vec![root.clone()];
    for (index, session) in [Some("one"), None, Some("two")].into_iter().enumerate() {
        let id = format!("node-{index}");
        nodes.push(WorkspaceTreeNode {
            id: id.clone(),
            parent_id: Some(root.id.clone()),
            sibling_order: index as u64,
            kind: WorkspaceNodeKind::WorkflowSession,
            node_execution_id: Some(id.clone()),
            title: id.clone(),
            node_name: Some(id),
            attempt: Some(1),
            session: session
                .map(|id| crate::domain::workflow::NodeSessionUse::Current(id.into()))
                .unwrap_or_default(),
            activity: Some(
                session
                    .map(|_| {
                        crate::domain::agent_session::SessionActivity::default()
                            .observed(AgentSessionActivity::Working)
                    })
                    .unwrap_or_default(),
            ),
            ..root.clone()
        });
    }
    WorkspaceTree::restore("workspace", nodes).unwrap()
}

#[tokio::test]
async fn test_実行木のarchiveとrestore_対象sessionの配置を保存して通知し選択を保つ() {
    // Given
    let repository = Arc::new(MemoryWorkspaceStateRepository::default());
    let trees = Arc::new(Trees {
        tree: Some(execution_tree()),
        calls: Default::default(),
    });
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(repository.clone(), trees.clone(), publisher);
    let mut state = WorkspaceState::default();
    let unrelated = tab("selected", Some("other"));
    let initial = PaneLayout::pane(
        "pane".into(),
        vec![
            unrelated.clone(),
            tab("one-tab", Some("one")),
            tab("two-tab", Some("two")),
        ],
        Some("selected".into()),
    )
    .unwrap();
    state.panes = Some(initial);
    repository
        .save(
            "workspace",
            state.clone(),
            crate::domain::local_event::StreamVersion::zero(),
        )
        .await
        .unwrap();
    // When
    usecase
        .archive_execution("workspace", "execution")
        .await
        .unwrap();
    // Then
    let (_, archived) = repository.read("workspace").await.unwrap();
    state.panes = Some(
        PaneLayout::pane(
            "pane".into(),
            vec![unrelated.clone()],
            Some("selected".into()),
        )
        .unwrap(),
    );
    assert_eq!(archived, Some(state.clone()));
    let expected = StateChangeSource::WorkspaceState("workspace".into());
    assert_eq!(changes.try_recv().unwrap(), expected);
    // When
    usecase
        .restore_execution("workspace", "execution")
        .await
        .unwrap();
    // Then
    let (_, restored) = repository.read("workspace").await.unwrap();
    state.panes = Some(
        PaneLayout::pane(
            "pane".into(),
            vec![
                unrelated,
                tab("session-one", Some("one")),
                tab("session-two", Some("two")),
            ],
            Some("selected".into()),
        )
        .unwrap(),
    );
    assert_eq!(restored, Some(state.clone()));
    assert_eq!(changes.try_recv().unwrap(), expected);
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    // When
    usecase
        .restore_execution("workspace", "execution")
        .await
        .unwrap();
    // Then
    let (version, unchanged) = repository.read("workspace").await.unwrap();
    assert_eq!(version.value(), 3);
    assert_eq!(unchanged, Some(state));
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert_eq!(
        *trees.calls.lock(),
        vec![("workspace".into(), "execution".into()); 3]
    );
}

#[tokio::test]
async fn test_実行木のタブ更新_木が見つからなければ保存も通知もしない() {
    // Given
    let repository = Arc::new(MemoryWorkspaceStateRepository::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        repository.clone(),
        Arc::new(Trees {
            tree: None,
            calls: Default::default(),
        }),
        publisher,
    );
    // When / Then
    assert_eq!(
        usecase.archive_execution("workspace", "missing").await,
        Err(WorkflowError::NotFound("missing".into()))
    );
    assert_eq!(
        usecase.restore_execution("workspace", "missing").await,
        Err(WorkflowError::NotFound("missing".into()))
    );
    assert_eq!(repository.read("workspace").await.unwrap().1, None);
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test]
async fn test_session追従_事実の順に更新して保存通知し空の事実と保存失敗では通知しない() {
    use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;
    // Given
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("workspace"),
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        Default::default(),
        AgentSessionTreeLocation::session_tree_root("session").unwrap(),
    )
    .unwrap();
    let repository = Arc::new(MemoryWorkspaceStateRepository::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        repository.clone(),
        Arc::new(Trees {
            tree: None,
            calls: Default::default(),
        }),
        publisher,
    );
    let exited = AgentSessionLifecycleEvent::ProcessExited {
        last_exit_abnormal: false,
    };
    // When
    usecase
        .follow_session(
            &session,
            &[exited.clone(), AgentSessionLifecycleEvent::Resumed],
        )
        .await
        .unwrap();
    // Then
    let (version, saved) = repository.read("workspace").await.unwrap();
    let mut expected = WorkspaceState::default();
    expected.add_session_tab("session", "session", None, &[]);
    assert_eq!(saved, Some(expected.clone()));
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::WorkspaceState("workspace".into())
    );
    // When
    usecase.follow_session(&session, &[]).await.unwrap();
    // Then
    assert_eq!(
        repository.read("workspace").await.unwrap(),
        (version, Some(expected.clone()))
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    *repository.next_save_error.lock() = Some(WorkspaceStateError::InvalidLayout);
    // When / Then
    assert_eq!(
        usecase.follow_session(&session, &[exited.clone()]).await,
        Err(WorkspaceStateError::InvalidLayout)
    );
    assert_eq!(
        repository.read("workspace").await.unwrap(),
        (version, Some(expected))
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    // When
    usecase
        .follow_session(&session, &[AgentSessionLifecycleEvent::Resumed, exited])
        .await
        .unwrap();
    // Then
    assert_eq!(
        repository.read("workspace").await.unwrap().1,
        Some(WorkspaceState::default())
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::WorkspaceState("workspace".into())
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test]
async fn test_session追従_対象外の事実だけなら配置を読まず対象が混ざれば保存通知する() {
    use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;
    use std::sync::atomic::Ordering;
    // Given
    let mut session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("workspace"),
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        Default::default(),
        AgentSessionTreeLocation::session_tree_root("session").unwrap(),
    )
    .unwrap();
    let mut events = session.take_uncommitted_events();
    events.push(AgentSessionLifecycleEvent::ProviderSessionAssociated {
        provider_session_id: "provider".into(),
        transcript_ref: None,
    });
    let repository = Arc::new(MemoryWorkspaceStateRepository::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        repository.clone(),
        Arc::new(Trees {
            tree: None,
            calls: Default::default(),
        }),
        publisher,
    );
    // When
    usecase.follow_session(&session, &[]).await.unwrap();
    usecase.follow_session(&session, &events).await.unwrap();
    // Then
    assert_eq!(repository.read_calls.load(Ordering::SeqCst), 0);
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert_eq!(repository.read("workspace").await.unwrap().1, None);
    // When
    events.insert(1, AgentSessionLifecycleEvent::Resumed);
    usecase.follow_session(&session, &events).await.unwrap();
    // Then
    let (version, saved) = repository.read("workspace").await.unwrap();
    assert_eq!(version.value(), 1);
    let mut expected = WorkspaceState::default();
    expected.add_session_tab("session", "session", None, &[]);
    assert_eq!(saved, Some(expected));
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::WorkspaceState("workspace".into())
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test]
async fn test_sessionタブ追加_指定paneへ保存し対象workspaceの購読へ通知する() {
    use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;
    use crate::domain::workspace_state::value_objects::pane_layout::{PaneLayoutView, SplitAxis};
    // Given
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("workspace"),
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        Default::default(),
        AgentSessionTreeLocation::session_tree_root("session").unwrap(),
    )
    .unwrap();
    let repository = Arc::new(MemoryWorkspaceStateRepository::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        repository.clone(),
        Arc::new(Trees {
            tree: None,
            calls: Default::default(),
        }),
        publisher,
    );
    let first = PaneLayout::pane("first".into(), vec![], None).unwrap();
    repository
        .save(
            "workspace",
            WorkspaceState {
                panes: Some(
                    PaneLayout::split(
                        "split".into(),
                        SplitAxis::Horizontal,
                        0.5,
                        first.clone(),
                        PaneLayout::pane("second".into(), vec![], None).unwrap(),
                    )
                    .unwrap(),
                ),
                ..WorkspaceState::default()
            },
            crate::domain::local_event::StreamVersion::zero(),
        )
        .await
        .unwrap();
    // When
    usecase
        .add_session(&session, Some("second"), &[])
        .await
        .unwrap();
    // Then
    let (version, saved) = repository.read("workspace").await.unwrap();
    let saved = saved.unwrap();
    let PaneLayoutView::Split {
        first: actual,
        second,
        ..
    } = saved.panes.as_ref().unwrap().view()
    else {
        panic!("split")
    };
    assert_eq!(actual, &first);
    let PaneLayoutView::Pane { tabs, .. } = second.view() else {
        panic!("pane")
    };
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].kind, PaneTabKind::Session);
    assert_eq!(tabs[0].agent_session_id.as_deref(), Some("session"));
    assert_eq!(
        changes.try_recv().unwrap(),
        StateChangeSource::WorkspaceState("workspace".into())
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    // When
    usecase
        .add_session(&session, Some("first"), &[])
        .await
        .unwrap();
    // Then
    assert_eq!(
        repository.read("workspace").await.unwrap(),
        (version, Some(saved))
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test(start_paused = true)]
async fn test_sessionタブ保存_競合後の最新配置へ追加して一度だけ通知する() {
    use crate::domain::agent_session::aggregates::{AgentSession, AgentSessionTreeLocation};
    use crate::domain::provider_lifecycle::value_objects::provider_kind::ProviderKind;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    // Given
    let mut latest = state_with_panes();
    latest.add_session_tab("other", "other-node", None, &[]);
    let store = std::sync::Arc::new(Store {
        readable: true,
        previous: Some(state_with_panes()),
        retry_previous: Some(latest.clone()),
        conflicts_remaining: Mutex::new(1),
        ..Default::default()
    });
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        store.clone(),
        crate::usecase::workspace_tree::test_support::TestWorkspaceTreeRepository::new(),
        publisher,
    );
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo/worktree",
        ProviderKind::Claude,
        Default::default(),
        AgentSessionTreeLocation::workflow_node("workflow", "node").unwrap(),
    )
    .unwrap();
    // When
    usecase.add_session(&session, None, &[]).await.unwrap();
    // Then
    latest.add_session_tab("session", "node", None, &[]);
    let saved = store.saved.lock();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved.last(), Some(&latest));
    assert_eq!(
        changes.try_recv().unwrap(),
        crate::usecase::state_subscription::StateChangeSource::WorkspaceState("/repo".into())
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[tokio::test]
async fn test_sessionタブ保存_技術的失敗は再試行せず通知しない() {
    use crate::domain::agent_session::aggregates::{AgentSession, AgentSessionTreeLocation};
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    use crate::domain::provider_lifecycle::value_objects::provider_kind::ProviderKind;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    // Given
    let failure = TechnicalFailure {
        nature: TechnicalFailureNature::Transient,
        message: "save failure".into(),
    };
    let store = std::sync::Arc::new(Store {
        readable: true,
        save_failure: Some(failure.clone()),
        ..Default::default()
    });
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let usecase = SessionTabsUsecase::new(
        store.clone(),
        crate::usecase::workspace_tree::test_support::TestWorkspaceTreeRepository::new(),
        publisher,
    );
    let session = AgentSession::create(
        "session",
        WorkspaceIdentity::new("/repo"),
        "/repo/worktree",
        ProviderKind::Claude,
        Default::default(),
        AgentSessionTreeLocation::workflow_node("workflow", "node").unwrap(),
    )
    .unwrap();
    // When / Then
    assert_eq!(
        usecase.add_session(&session, None, &[]).await,
        Err(WorkspaceStateError::Technical(failure))
    );
    assert_eq!(store.reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(store.saved.lock().len(), 1);
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}
