use super::*;
use crate::domain::workspace_state::value_objects::pane_layout::PaneLayout;

#[test]
fn test_配置の保存_省略だけ前の配置を保持し明示した空の配置で更新する() {
    // Given
    let original = WorkspaceState {
        panes: Some(PaneLayout::pane("original".into(), vec![], None).unwrap()),
        version: 1,
        tabs: Some(WorkspaceTabsState { editors: vec![] }),
        layout: Some(WorkspaceLayoutState {
            center_tab: "editor".into(),
            active_view: "git".into(),
            left_nav_collapsed: false,
            right_collapsed: false,
            right_bottom_collapsed: false,
        }),
    };
    assert_eq!(original.clone().initialize_panes(), original);
    let mut update = original.clone();
    update.panes = None;
    update.layout.as_mut().unwrap().left_nav_collapsed = true;
    // When / Then
    let saved = update
        .clone()
        .preserve_omitted_fields(Some(original.clone()));
    assert_eq!(saved.panes, original.panes);
    assert!(saved.layout.as_ref().unwrap().left_nav_collapsed);
    assert!(update.preserve_omitted_fields(None).panes.is_none());
    let omitted = WorkspaceState {
        panes: None,
        tabs: None,
        layout: None,
        version: 7,
    };
    let merged = omitted
        .clone()
        .preserve_omitted_fields(Some(original.clone()));
    assert_eq!(merged.tabs, original.tabs);
    assert_eq!(merged.layout, original.layout);
    assert_eq!(merged.panes, original.panes);
    assert_eq!(merged.version, 7);
    assert_eq!(omitted.clone().preserve_omitted_fields(None), omitted);
    let empty = PaneLayout::pane("empty".into(), vec![], None).unwrap();
    let mut update = original.clone();
    update.panes = Some(empty.clone());
    assert_eq!(
        update.preserve_omitted_fields(Some(original)).panes,
        Some(empty)
    );
}

use crate::domain::workspace_state::value_objects::pane_layout::{
    PaneLayoutView, PaneTab, PaneTabKind, SplitAxis,
};

fn tab(id: &str, kind: PaneTabKind, node: Option<&str>, session: Option<&str>) -> PaneTab {
    PaneTab {
        id: id.into(),
        kind,
        node_id: node.map(Into::into),
        agent_session_id: session.map(Into::into),
    }
}

fn pane(id: &str, tabs: Vec<PaneTab>, active: Option<&str>) -> PaneLayout {
    PaneLayout::pane(id.into(), tabs, active.map(Into::into)).unwrap()
}

fn pane_tabs(layout: &PaneLayout) -> (&[PaneTab], Option<&str>) {
    match layout.view() {
        PaneLayoutView::Pane {
            tabs, active_tab, ..
        } => (tabs, active_tab),
        _ => panic!("expected pane"),
    }
}

#[test]
fn test_sessionタブ追加_別paneのpendingへ束ね選択と順序を保持する() {
    // Given
    let first = pane(
        "first",
        vec![tab("command", PaneTabKind::Command, Some("node"), None)],
        Some("command"),
    );
    let pending = tab("pending", PaneTabKind::Session, Some("node"), None);
    let second = pane(
        "second",
        vec![
            pending.clone(),
            tab("terminal", PaneTabKind::Terminal, None, None),
        ],
        Some("pending"),
    );
    let mut state = WorkspaceState::default();
    state.panes = Some(
        PaneLayout::split(
            "split".into(),
            SplitAxis::Horizontal,
            0.5,
            first.clone(),
            second,
        )
        .unwrap(),
    );
    // When
    state.add_session_tab("session", "node", Some("first"), &[]);
    state.add_session_tab("session", "node", Some("first"), &[]);
    // Then
    match state.panes.as_ref().unwrap().view() {
        PaneLayoutView::Split {
            first: actual,
            second,
            ..
        } => {
            assert_eq!(actual, &first);
            let (tabs, active) = pane_tabs(second);
            assert_eq!(active, Some("pending"));
            assert_eq!(tabs.len(), 2);
            assert_eq!(
                tabs[0],
                PaneTab {
                    node_id: None,
                    agent_session_id: Some("session".into()),
                    ..pending
                }
            );
            assert_eq!(tabs[1].id, "terminal");
        }
        _ => panic!("expected split"),
    }
}

#[test]
fn test_sessionタブ追加_既存sessionが別paneにあればpendingも変更しない() {
    // Given
    let mut state = WorkspaceState::default();
    state.panes = Some(
        PaneLayout::split(
            "split".into(),
            SplitAxis::Vertical,
            0.4,
            pane(
                "first",
                vec![tab("pending", PaneTabKind::Session, Some("node"), None)],
                None,
            ),
            pane(
                "second",
                vec![tab("existing", PaneTabKind::Session, None, Some("session"))],
                Some("existing"),
            ),
        )
        .unwrap(),
    );
    let previous = state.clone();
    // When
    state.add_session_tab("session", "node", Some("first"), &[]);
    // Then
    assert_eq!(state, previous);
}

#[test]
fn test_sessionタブ追加_末尾に追加し全paneの選択と既存タブを保持する() {
    // Given
    let original = tab("session-new", PaneTabKind::Terminal, None, None);
    let second = pane("second", vec![], None);
    let mut state = WorkspaceState::default();
    state.panes = Some(
        PaneLayout::split(
            "split".into(),
            SplitAxis::Horizontal,
            0.5,
            pane("first", vec![original.clone()], Some("session-new")),
            second.clone(),
        )
        .unwrap(),
    );
    // When
    state.add_session_tab("new", "node", None, &[]);
    state.add_session_tab("new", "node", None, &[]);
    // Then
    match state.panes.as_ref().unwrap().view() {
        PaneLayoutView::Split {
            first,
            second: actual,
            ..
        } => {
            assert_eq!(actual, &second);
            let (tabs, active) = pane_tabs(first);
            assert_eq!(active, Some("session-new"));
            assert_eq!(tabs.len(), 2);
            assert_eq!(tabs[0], original);
            assert_ne!(tabs[0].id, tabs[1].id);
            assert_eq!(tabs[1].kind, PaneTabKind::Session);
            assert_eq!(tabs[1].agent_session_id.as_deref(), Some("new"));
            assert_eq!(tabs[1].node_id, None);
        }
        _ => panic!("expected split"),
    }
}

#[test]
fn test_sessionタブ削除_全paneから消し選択中なら隣へ移す() {
    // Given / When / Then
    for (ids, active, expected) in [
        (vec!["left", "gone", "right"], Some("gone"), Some("right")),
        (vec!["left", "gone"], Some("gone"), Some("left")),
        (vec!["gone"], Some("gone"), None),
        (
            vec!["left", "gone", "gone-again", "right"],
            Some("gone"),
            Some("right"),
        ),
        (vec!["gone", "right"], Some("right"), Some("right")),
        (vec!["gone", "right"], None, None),
    ] {
        let mut state = WorkspaceState::default();
        state.panes = Some(
            PaneLayout::split(
                "split".into(),
                SplitAxis::Horizontal,
                0.5,
                pane(
                    "first",
                    ids.iter()
                        .map(|id| {
                            tab(
                                id,
                                PaneTabKind::Session,
                                None,
                                Some(if id.starts_with("gone") {
                                    "session"
                                } else {
                                    id
                                }),
                            )
                        })
                        .collect(),
                    active,
                ),
                pane(
                    "second",
                    vec![tab(
                        "duplicate",
                        PaneTabKind::Session,
                        None,
                        Some("session"),
                    )],
                    Some("duplicate"),
                ),
            )
            .unwrap(),
        );
        state.remove_session_tab("session");
        match state.panes.as_ref().unwrap().view() {
            PaneLayoutView::Split { first, second, .. } => {
                let (tabs, active) = pane_tabs(first);
                assert_eq!(active, expected);
                assert_eq!(
                    tabs.iter().map(|tab| tab.id.as_str()).collect::<Vec<_>>(),
                    ids.into_iter()
                        .filter(|id| !id.starts_with("gone"))
                        .collect::<Vec<_>>()
                );
                assert_eq!(pane_tabs(second), (&[][..], None));
            }
            _ => panic!("expected split"),
        }
        let previous = state.clone();
        state.remove_session_tab("missing");
        assert_eq!(state, previous);
    }
}

#[test]
fn test_配置初期化_未保存だけ空paneを作り設定を保持する() {
    // Given
    let mut state = WorkspaceState::default();
    assert_eq!(state.version, 1);
    assert_eq!(pane_tabs(state.panes.as_ref().unwrap()), (&[][..], None));
    assert!(state.tabs.is_none());
    assert!(state.layout.is_none());
    state.panes = None;
    state.version = 9;
    // When
    let initialized = state.initialize_panes();
    // Then
    assert_eq!(initialized.version, 9);
    assert_eq!(
        pane_tabs(initialized.panes.as_ref().unwrap()),
        (&[][..], None)
    );
    assert_eq!(initialized.clone().initialize_panes(), initialized);
    let mut missing = initialized.clone();
    missing.panes = None;
    missing.remove_session_tab("missing");
    assert!(missing.panes.is_none());
    missing.add_session_tab("session", "node", None, &[]);
    let (tabs, active) = pane_tabs(missing.panes.as_ref().unwrap());
    assert_eq!(tabs.len(), 1);
    assert_eq!(active, None);
}

fn execution_tree() -> crate::domain::workspace_tree::WorkspaceTree {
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
            retry_predecessor_id: (index == 0).then(|| "node-old".into()),
            ..root.clone()
        });
    }
    nodes.push(WorkspaceTreeNode {
        id: "node-old".into(),
        parent_id: Some(root.id.clone()),
        sibling_order: 3,
        kind: WorkspaceNodeKind::WorkflowSession,
        status: WorkspaceNodeStatus::Completed,
        node_execution_id: Some("node-old".into()),
        node_name: Some("node-0".into()),
        attempt: Some(1),
        session: crate::domain::workflow::NodeSessionUse::Current("old".into()),
        activity: Some(
            crate::domain::agent_session::SessionActivity::default()
                .observed(AgentSessionActivity::Working),
        ),
        ..root.clone()
    });
    let tree = WorkspaceTree::restore("workspace", nodes).unwrap();
    assert!(tree
        .nodes()
        .iter()
        .any(|node| node.is_retry_history && node.session.current() == Some("old")));
    tree
}

#[test]
fn test_実行木のタブ増減_retry履歴を除くsessionを持つnodeだけ追加し全nodeを削除する() {
    use crate::domain::workspace_tree::WorkspaceTree;
    // Given
    let tree = execution_tree();
    let mut nodes = tree.nodes().to_vec();
    nodes
        .iter_mut()
        .find(|node| node.is_retry_history)
        .unwrap()
        .status = crate::domain::workspace_tree::WorkspaceNodeStatus::Running;
    let running_history = WorkspaceTree::restore("workspace", nodes).unwrap();
    for tree in [tree, running_history] {
        let mut state = WorkspaceState::default();
        let unrelated = tab("unrelated", PaneTabKind::Session, None, Some("other"));
        state.panes = Some(pane(
            "pane",
            vec![
                unrelated.clone(),
                tab("pending", PaneTabKind::Session, Some("node-0"), None),
            ],
            Some("unrelated"),
        ));
        // When
        state.add_execution_tabs(&tree);
        state.add_execution_tabs(&tree);
        // Then
        let (tabs, active) = pane_tabs(state.panes.as_ref().unwrap());
        assert_eq!(active, Some("unrelated"));
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[1].id, "pending");
        assert_eq!(tabs[1].agent_session_id.as_deref(), Some("one"));
        assert_eq!(tabs[2].agent_session_id.as_deref(), Some("two"));
        // When
        state.remove_execution_tabs(&tree);
        // Then
        assert_eq!(
            pane_tabs(state.panes.as_ref().unwrap()),
            (&[unrelated][..], Some("unrelated"))
        );
        let original = state.clone();
        state.add_execution_tabs(&WorkspaceTree::empty("empty"));
        state.remove_execution_tabs(&WorkspaceTree::empty("empty"));
        assert_eq!(state, original);
    }
}

#[test]
fn test_実行木のタブ増減_引き継ぎ先だけを開き引き継ぎ元の未確定タブも閉じる() {
    use crate::domain::workflow::NodeSessionUse;
    use crate::domain::workspace_tree::WorkspaceTree;
    // Given
    let mut nodes = execution_tree().nodes().to_vec();
    nodes.retain(|node| matches!(node.id.as_str(), "execution" | "node-1" | "node-2"));
    let previous = nodes.iter_mut().find(|n| n.id == "node-1").unwrap();
    previous.session = NodeSessionUse::HandedOver;
    let tree = WorkspaceTree::restore("workspace", nodes).unwrap();
    let mut state = WorkspaceState {
        panes: Some(pane(
            "pane",
            vec![
                tab("previous", PaneTabKind::Session, Some("node-1"), None),
                tab("current", PaneTabKind::Session, Some("node-2"), None),
            ],
            Some("previous"),
        )),
        ..Default::default()
    };
    // When
    state.add_execution_tabs(&tree);
    // Then
    let (tabs, _) = pane_tabs(state.panes.as_ref().unwrap());
    assert_eq!(tabs.len(), 2);
    let previous = tabs.iter().find(|t| t.id == "previous").unwrap();
    let current = tabs.iter().find(|t| t.id == "current").unwrap();
    assert_eq!(previous.agent_session_id, None);
    assert_eq!(current.agent_session_id.as_deref(), Some("two"));

    // When
    state.remove_execution_tabs(&tree);
    // Then
    assert!(pane_tabs(state.panes.as_ref().unwrap()).0.is_empty());
}

#[test]
fn test_実行木のタブ削除_旧node参照とsession未確定のタブも消す() {
    // Given
    let tree = execution_tree();
    let kept = vec![
        tab("command", PaneTabKind::Command, Some("node-0"), None),
        tab("unrelated", PaneTabKind::Session, Some("other-node"), None),
        tab("terminal", PaneTabKind::Terminal, None, None),
    ];
    let mut tabs = kept.clone();
    tabs.extend([
        tab("legacy", PaneTabKind::Session, Some("node-0"), None),
        tab("pending", PaneTabKind::Session, Some("node-1"), None),
        tab("session", PaneTabKind::Session, None, Some("two")),
        tab("history", PaneTabKind::Session, None, Some("old")),
    ]);
    let mut state = WorkspaceState {
        panes: Some(pane("pane", tabs, Some("command"))),
        ..WorkspaceState::default()
    };
    // When
    state.remove_execution_tabs(&tree);
    // Then
    assert_eq!(
        pane_tabs(state.panes.as_ref().unwrap()),
        (kept.as_slice(), Some("command"))
    );
}

fn followed_session() -> AgentSession {
    AgentSession::create(
        "session",
        crate::domain::workspace_tree::WorkspaceIdentity::new("workspace"),
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        Default::default(),
        crate::domain::agent_session::aggregates::AgentSessionTreeLocation::workflow_node(
            "tree", "node",
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn test_session追従_正常終了と異常終了で対象だけ閉じ未保存の配置は作らない() {
    // Given
    let session = followed_session();
    for abnormal in [false, true] {
        let kept = tab("other", PaneTabKind::Session, None, Some("other"));
        let mut state = WorkspaceState {
            panes: Some(pane(
                "pane",
                vec![
                    kept.clone(),
                    tab("target", PaneTabKind::Session, None, Some("session")),
                ],
                Some("other"),
            )),
            ..WorkspaceState::default()
        };
        let event = AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: abnormal,
        };
        // When
        state.follow_session(&session, &event);
        // Then
        assert!(WorkspaceState::follows_session_event(&event));
        assert_eq!(
            pane_tabs(state.panes.as_ref().unwrap()),
            (&[kept][..], Some("other"))
        );
        let closed = state.clone();
        state.follow_session(&session, &event);
        assert_eq!(state, closed);
        state.panes = None;
        state.follow_session(&session, &event);
        assert!(state.panes.is_none());
    }
}

#[test]
fn test_session追従_再開で追加しpendingを関連付け既存タブと選択を保持する() {
    // Given
    let session = followed_session();
    let other = tab("other", PaneTabKind::Session, None, Some("other"));
    for (tabs, expected_id) in [
        (vec![other.clone()], None),
        (
            vec![
                other.clone(),
                tab("pending", PaneTabKind::Session, Some("node"), None),
            ],
            Some("pending"),
        ),
        (
            vec![
                other.clone(),
                tab("existing", PaneTabKind::Session, None, Some("session")),
            ],
            Some("existing"),
        ),
    ] {
        let mut state = WorkspaceState {
            panes: Some(pane("pane", tabs, Some("other"))),
            ..WorkspaceState::default()
        };
        let mut expected = state.clone();
        expected.add_session_tab("session", "node", None, &[]);
        for _ in 0..2 {
            // When
            state.follow_session(&session, &AgentSessionLifecycleEvent::Resumed);
            // Then
            assert_eq!(state, expected);
            let (tabs, active) = pane_tabs(state.panes.as_ref().unwrap());
            assert_eq!(active, Some("other"));
            assert_eq!(tabs.len(), 2);
            assert_eq!(tabs[0], other);
            if let Some(id) = expected_id {
                assert_eq!(tabs[1].id, id);
            }
            assert_eq!(tabs[1].kind, PaneTabKind::Session);
            assert_eq!(tabs[1].node_id, None);
            assert_eq!(tabs[1].agent_session_id.as_deref(), Some("session"));
        }
    }
    assert!(WorkspaceState::follows_session_event(
        &AgentSessionLifecycleEvent::Resumed
    ));
    let mut state = WorkspaceState {
        panes: None,
        ..WorkspaceState::default()
    };
    let mut expected = state.clone();
    expected.add_session_tab("session", "node", None, &[]);
    state.follow_session(&session, &AgentSessionLifecycleEvent::Resumed);
    assert_eq!(state, expected);
    let (tabs, active) = pane_tabs(state.panes.as_ref().unwrap());
    assert_eq!(active, None);
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].agent_session_id.as_deref(), Some("session"));
}

#[test]
fn test_session追従_停止と再開以外の全事実は開き直したタブも閉じた配置も変えない() {
    use crate::domain::agent_session::AgentSessionDisplayName;
    // Given
    let mut session = followed_session();
    let mut events = session.take_uncommitted_events();
    events.extend([
        AgentSessionLifecycleEvent::ProviderSessionAssociated {
            provider_session_id: "provider".into(),
            transcript_ref: None,
        },
        AgentSessionLifecycleEvent::SessionNodeRenamed {
            name: AgentSessionDisplayName::new("name").unwrap(),
        },
        AgentSessionLifecycleEvent::ProviderSessionTitleObserved {
            title: AgentSessionDisplayName::new("title").unwrap(),
        },
        AgentSessionLifecycleEvent::InitialInstructionAdmitted,
        AgentSessionLifecycleEvent::ContinuationAdmitted {
            request_id: "request".into(),
        },
    ]);
    session.observe_provider_process_exit(Some(0));
    for panes in [
        None,
        Some(pane(
            "pane",
            vec![tab("reopened", PaneTabKind::Session, None, Some("session"))],
            Some("reopened"),
        )),
    ] {
        let initial = WorkspaceState {
            panes,
            ..WorkspaceState::default()
        };
        for event in &events {
            let mut state = initial.clone();
            // When
            state.follow_session(&session, event);
            // Then
            assert!(!WorkspaceState::follows_session_event(event), "{event:?}");
            assert_eq!(state, initial, "{event:?}");
        }
    }
}

#[test]
fn test_sessionタブ追加_指定paneと省略不在時の先頭paneへ追加し選択を保持する() {
    // Given
    for (target, expected_pane) in [
        (Some("third"), "third"),
        (Some("second"), "second"),
        (Some("first"), "first"),
        (None, "first"),
        (Some("missing"), "first"),
        (Some("outer"), "first"),
    ] {
        let leaf = |id: &str| {
            pane(
                id,
                vec![tab(
                    &format!("selected-{id}"),
                    PaneTabKind::Terminal,
                    None,
                    None,
                )],
                Some(&format!("selected-{id}")),
            )
        };
        let mut state = WorkspaceState {
            panes: Some(
                PaneLayout::split(
                    "outer".into(),
                    SplitAxis::Horizontal,
                    0.5,
                    PaneLayout::split(
                        "inner".into(),
                        SplitAxis::Vertical,
                        0.5,
                        leaf("first"),
                        leaf("second"),
                    )
                    .unwrap(),
                    leaf("third"),
                )
                .unwrap(),
            ),
            ..WorkspaceState::default()
        };
        // When
        state.add_session_tab("new", "node", target, &[]);
        // Then
        let PaneLayoutView::Split {
            first,
            second: third,
            ..
        } = state.panes.as_ref().unwrap().view()
        else {
            panic!("outer split")
        };
        let PaneLayoutView::Split { first, second, .. } = first.view() else {
            panic!("inner split")
        };
        for (id, actual) in [("first", first), ("second", second), ("third", third)] {
            let (tabs, active) = pane_tabs(actual);
            assert_eq!(active, Some(format!("selected-{id}").as_str()));
            assert_eq!(tabs[0], pane_tabs(&leaf(id)).0[0]);
            assert_eq!(
                tabs.len(),
                if id == expected_pane { 2 } else { 1 },
                "{target:?}: {id}"
            );
            if id == expected_pane {
                assert_eq!(tabs[1].kind, PaneTabKind::Session);
                assert_eq!(tabs[1].agent_session_id.as_deref(), Some("new"));
                assert_eq!(tabs[1].node_id, None);
            }
        }
    }
}

#[test]
fn test_sessionタブ追加_別nodeの未確定タブと確定済みタブには関連付けない() {
    // Given
    for existing in [
        tab("pending", PaneTabKind::Session, Some("other-node"), None),
        tab("bound", PaneTabKind::Session, None, Some("other-session")),
    ] {
        let first = pane("first", vec![existing], None);
        let mut state = WorkspaceState {
            panes: Some(
                PaneLayout::split(
                    "split".into(),
                    SplitAxis::Horizontal,
                    0.5,
                    first.clone(),
                    pane("second", vec![], None),
                )
                .unwrap(),
            ),
            ..WorkspaceState::default()
        };
        // When
        state.add_session_tab("new", "node", Some("second"), &[]);
        // Then
        let PaneLayoutView::Split {
            first: actual,
            second,
            ..
        } = state.panes.as_ref().unwrap().view()
        else {
            panic!("split")
        };
        assert_eq!(actual, &first);
        let (tabs, active) = pane_tabs(second);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].kind, PaneTabKind::Session);
        assert_eq!(tabs[0].agent_session_id.as_deref(), Some("new"));
        assert_eq!(tabs[0].node_id, None);
        assert_eq!(active, None);
    }
}

#[test]
fn test_後継タブ_新しい候補の位置と選択を保ち重複と未確定を除く() {
    // Given
    let first = pane(
        "first",
        vec![
            tab("old", PaneTabKind::Session, None, Some("a")),
            tab("pending", PaneTabKind::Session, Some("node"), None),
            tab("duplicate", PaneTabKind::Session, None, Some("c")),
            tab("terminal", PaneTabKind::Terminal, None, None),
        ],
        Some("old"),
    );
    let second = pane(
        "second",
        vec![
            tab("kept", PaneTabKind::Session, None, Some("b")),
            tab("also-b", PaneTabKind::Session, None, Some("b")),
        ],
        Some("kept"),
    );
    let mut state = WorkspaceState {
        panes: Some(
            PaneLayout::split("split".into(), SplitAxis::Horizontal, 0.5, first, second).unwrap(),
        ),
        ..Default::default()
    };
    // When
    state.add_session_tab(
        "c",
        "node",
        None,
        &["missing".into(), "b".into(), "a".into()],
    );
    // Then
    let PaneLayoutView::Split { first, second, .. } = state.panes.as_ref().unwrap().view() else {
        panic!("expected split")
    };
    assert_eq!(
        first,
        &pane(
            "first",
            vec![tab("terminal", PaneTabKind::Terminal, None, None)],
            Some("terminal")
        )
    );
    assert_eq!(
        second,
        &pane(
            "second",
            vec![tab("kept", PaneTabKind::Session, None, Some("c"))],
            Some("kept")
        )
    );
}

#[test]
fn test_実行木復元_現在のsessionでも完了したnodeのタブは追加しない() {
    use crate::domain::workspace_tree::{WorkspaceNodeStatus, WorkspaceTree};
    // Given
    let mut nodes = execution_tree().nodes().to_vec();
    nodes
        .iter_mut()
        .find(|node| node.session.current() == Some("two"))
        .unwrap()
        .status = WorkspaceNodeStatus::Completed;
    let tree = WorkspaceTree::restore("workspace", nodes).unwrap();
    let mut state = WorkspaceState::default();
    // When
    state.add_execution_tabs(&tree);
    // Then
    let (tabs, _) = pane_tabs(state.panes.as_ref().unwrap());
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].agent_session_id.as_deref(), Some("one"));
}
