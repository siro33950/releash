use super::*;

#[test]
fn test_診断の転送_facetの種類と指定を一緒に転送または省略する() {
    use crate::domain::workflow::{
        value_objects::diagnostic::{DiagnosticFacet, DiagnosticItem, DiagnosticStage, Severity},
        FacetKind,
    };
    // Given
    let without_facet = DiagnosticItem {
        code: "WFS002".into(),
        severity: Severity::Error,
        stage: DiagnosticStage::ParseShape,
        span: None,
        message: "unknown field".into(),
        workflow_name: Some("wf".into()),
        node_name: Some("main".into()),
        facet: None,
        field: None,
        file: None,
    };
    let with_facet = DiagnosticItem {
        code: "FAC002".into(),
        stage: DiagnosticStage::Resolve,
        message: "missing facet".into(),
        facet: Some(DiagnosticFacet {
            kind: FacetKind::Knowledge,
            path: "docs/guide.md".into(),
        }),
        field: Some("knowledge".into()),
        ..without_facet.clone()
    };
    // When
    let present = wire::DiagnosticItem::try_from(with_facet).unwrap();
    let absent = wire::DiagnosticItem::try_from(without_facet).unwrap();
    // Then
    assert_eq!(present.facet_kind.as_deref(), Some("knowledge"));
    assert_eq!(present.facet_path.as_deref(), Some("docs/guide.md"));
    assert_eq!(absent.facet_kind, None);
    assert_eq!(absent.facet_path, None);
}

#[test]
fn test_workflow設定入力_転送値の真偽と欠落を入力データへ写す() {
    // Given
    let values = [(Some(true), true), (Some(false), false), (None, false)];

    // When
    for (wire_value, expected) in values {
        let input =
            crate::usecase::app_config::WorkflowConfigInput::try_from(wire::WorkflowSection {
                approval_auto_approve: wire_value.map(|value| value.try_into().unwrap()),
            })
            .unwrap();
        // Then
        assert_eq!(input.approval_auto_approve, expected);
    }
}

#[test]
fn test_review転送_解決済みthreadの全項目を既存のjsonの形で保持する() {
    use crate::domain::comment::{Author, Comment, Resolve, State, Target, Thread};
    // Given
    let actor = Author::provider_agent("codex".into(), Some("session".into()));
    let thread = Thread {
        id: "thread".into(),
        worktree_name: "/repo".into(),
        target: Target {
            file_path: Some("src/main.rs".into()),
            line_number: Some(3),
            end_line: Some(5),
            side: None,
            end_side: None,
        },
        state: State::Resolved,
        comments: vec![Comment {
            id: "comment".into(),
            thread_id: "thread".into(),
            author: actor.clone(),
            content: "content".into(),
            created_at: 1.0,
        }],
        resolve: Some(Resolve {
            actor,
            outcome: "fixed".into(),
            summary: "summary".into(),
            resolved_at: 2.0,
        }),
        created_at: 1.0,
        updated_at: 2.0,
        version: 3,
        can_resolve: false,
        metadata: [
            (
                "rank".into(),
                crate::domain::comment::MetadataValue::Integer(i64::MIN),
            ),
            (
                "active".into(),
                crate::domain::comment::MetadataValue::Boolean(false),
            ),
        ]
        .into_iter()
        .collect(),
    };
    // When
    let created = wire::CreateReviewThreadResponse::try_from(thread.clone()).unwrap();
    let appended = wire::AppendReviewCommentResponse::try_from(thread.clone()).unwrap();
    let resolved = wire::ResolveReviewThreadResponse::try_from(thread.clone()).unwrap();
    let message = wire::ReviewThreadDto::try_from(thread).unwrap();
    let json = wire::from_message("releash.client.v1.ReviewThreadDto", &message).unwrap();
    // Then
    for response in [created.thread, appended.thread, resolved.thread] {
        assert_eq!(response.as_ref(), Some(&message));
    }
    let actor = serde_json::json!({"kind":"agent", "backendId":"codex", "model":null, "displayName":"codex"});
    assert_eq!(
        json,
        serde_json::json!({
            "id":"thread", "worktreeName":"/repo", "author":actor,
            "target":{"filePath":"src/main.rs", "lineNumber":3, "endLine":5}, "state":"resolved",
            "comments":[{"id":"comment", "threadId":"thread", "author":actor, "content":"content", "createdAt":1.0}],
            "resolve":{"actor":actor, "outcome":"fixed", "summary":"summary", "resolvedAt":2.0},
            "createdAt":1.0, "updatedAt":2.0, "version":3, "canResolve":false, "metadata":{"rank":i64::MIN,"active":false},
        })
    );
}

#[test]
fn test_review転送_最初のcommentの作者を保持しcommentがなければ拒否する() {
    use crate::domain::comment::{Author, Comment, State, Target, Thread};
    // Given
    let mut agent = Author::provider_agent("codex".into(), Some("private-session".into()));
    agent.model = Some("model".into());
    let mut thread = Thread {
        id: "thread".into(),
        worktree_name: "/repo".into(),
        target: Target {
            file_path: None,
            line_number: None,
            end_line: None,
            side: None,
            end_side: None,
        },
        state: State::Open,
        comments: vec![
            Comment {
                id: "first".into(),
                thread_id: "thread".into(),
                author: Author::human(),
                content: "first".into(),
                created_at: 1.0,
            },
            Comment {
                id: "reply".into(),
                thread_id: "thread".into(),
                author: agent,
                content: "reply".into(),
                created_at: 2.0,
            },
        ],
        resolve: None,
        created_at: 1.0,
        updated_at: 2.0,
        version: 2,
        can_resolve: true,
        metadata: Default::default(),
    };
    // When
    let message = wire::ReviewThreadDto::try_from(thread.clone()).unwrap();
    let json = wire::from_message("releash.client.v1.ReviewThreadDto", &message).unwrap();
    thread.comments.clear();
    let empty = wire::ReviewThreadDto::try_from(thread);
    // Then
    let human =
        serde_json::json!({"kind":"human", "backendId":null, "model":null, "displayName":"Human"});
    assert_eq!(json["author"], human);
    assert_eq!(json["comments"][0]["author"], human);
    assert_eq!(
        json["comments"][1]["author"],
        serde_json::json!({"kind":"agent", "backendId":"codex", "model":"model", "displayName":"codex"})
    );
    assert_eq!(empty.unwrap_err(), "Missing first review comment");
}

#[test]
fn test_pane転送_分割と全タブを往復して欠落と未知の種類を拒否する() {
    use crate::domain::workspace_state::value_objects::pane_layout::{
        PaneLayout, PaneTab, PaneTabKind, SplitAxis,
    };
    let pane = PaneLayout::pane(
        "a".into(),
        vec![
            PaneTab {
                agent_session_id: None,
                node_id: None,
                id: "terminal".into(),
                kind: PaneTabKind::Terminal,
            },
            PaneTab {
                agent_session_id: None,
                node_id: None,
                id: "workflow".into(),
                kind: PaneTabKind::Command,
            },
            PaneTab {
                agent_session_id: Some("agent-session".into()),
                node_id: None,
                id: "session".into(),
                kind: PaneTabKind::Session,
            },
            PaneTab {
                agent_session_id: None,
                node_id: Some("command-node".into()),
                id: "command".into(),
                kind: PaneTabKind::Command,
            },
        ],
        Some("terminal".into()),
    )
    .unwrap();
    for axis in [SplitAxis::Horizontal, SplitAxis::Vertical] {
        let layout = PaneLayout::split(
            "split".into(),
            axis,
            0.7,
            pane.clone(),
            PaneLayout::pane("b".into(), vec![], None).unwrap(),
        )
        .unwrap();
        let message = wire::PaneLayout::try_from(layout.clone()).unwrap();
        assert_eq!(PaneLayout::try_from(message).unwrap(), layout);
    }
    let mut state = crate::domain::workspace_state::WorkspaceState {
        version: 1,
        panes: None,
        tabs: Some(
            crate::domain::workspace_state::value_objects::WorkspaceTabsState { editors: vec![] },
        ),
        layout: Some(
            crate::domain::workspace_state::value_objects::WorkspaceLayoutState {
                center_tab: "agent".into(),
                active_view: "git".into(),
                left_nav_collapsed: true,
                right_collapsed: false,
                right_bottom_collapsed: false,
            },
        ),
    };
    state.panes = Some(pane.clone());
    for tabs in [false, true] {
        for layout in [false, true] {
            // Given
            let mut expected = state.clone();
            if !tabs {
                expected.tabs = None;
            }
            if !layout {
                expected.layout = None;
            }
            // When
            let message = wire::WorkspaceStateDto::try_from(expected.clone()).unwrap();
            // Then
            assert!(message.pane_layout.is_some());
            assert_eq!(message.tabs.is_some(), tabs);
            assert_eq!(message.layout.is_some(), layout);
            assert_eq!(
                crate::domain::workspace_state::WorkspaceState::try_from(message).unwrap(),
                expected
            );
        }
    }
    for version in [None, Some(0), Some(2), Some(u32::MAX)] {
        let mut message = wire::WorkspaceStateDto::try_from(state.clone()).unwrap();
        message.version = version;
        assert_eq!(
            crate::domain::workspace_state::WorkspaceState::try_from(message).unwrap_err(),
            "Expected workspace state version 1"
        );
    }
    assert!(PaneLayout::try_from(wire::PaneLayout::default()).is_err());
    let mut message = wire::PaneLayout::try_from(pane).unwrap();
    for kind in [2, 999] {
        if let Some(wire::pane_layout::Node::Pane(pane)) = &mut message.node {
            pane.tabs[0].kind = kind;
        }
        assert!(PaneLayout::try_from(message.clone()).is_err());
    }
    for axis in [0, 999, wire::SplitAxis::Horizontal as i32] {
        assert!(PaneLayout::try_from(wire::PaneLayout {
            node: Some(wire::pane_layout::Node::Split(Box::new(wire::PaneSplit {
                axis,
                ..Default::default()
            })))
        })
        .is_err());
    }
}

#[test]
fn test_行の側_proto変換で前後を保持し不明な値を拒否する() {
    use crate::domain::comment::LineSide as ReviewLineSide;
    // Given / When / Then
    for side in [ReviewLineSide::Additions, ReviewLineSide::Deletions] {
        let wire = wire::ReviewLineSideDto::try_from(side).unwrap();
        assert_eq!(ReviewLineSide::try_from(wire).unwrap(), side);
    }
    for value in [None, Some(0), Some(99)] {
        assert!(ReviewLineSide::try_from(wire::ReviewLineSideDto { value }).is_err());
    }
}

#[test]
fn test_session表示状態_全状態をwireのenumへ変換する() {
    use crate::domain::agent_session::aggregates::AgentSessionAvailability;
    use wire::AgentSessionAvailability as Value;
    // Given / When / Then
    for (availability, value) in [
        (AgentSessionAvailability::Open, Value::Open),
        (AgentSessionAvailability::Paused, Value::Paused),
        (
            AgentSessionAvailability::Indeterminate,
            Value::Indeterminate,
        ),
        (AgentSessionAvailability::Archived, Value::Archived),
    ] {
        assert_eq!(wire::AgentSessionAvailability::from(availability), value);
    }
}

#[test]
fn test_node詳細の転送_分類と実行識別とmodelと過去の試行の値を保持する() {
    use crate::usecase::workflow::*;
    // Given
    let detail = WorkspaceNodeDetailDto {
        classification: "attention".into(),
        node_execution_id: Some("visit".into()),
        node_name: Some("review".into()),
        model: Some("test-model".into()),
        past_attempts: vec![WorkspaceNodeAttemptDto {
            id: "previous".into(),
            title: "Previous review".into(),
            updated_at: 123.5,
            error_reason: Some("Failed review".into()),
        }],
        execution_id: Some("execution".into()),
        archive_stops_process: true,
        process_presence: "confirmed_absent",
        worktree: None,
        id: "current".into(),
        title: "Review".into(),
        status: "waiting".into(),
        submit_received: false,
        stop_received: false,
        waiting_for: None,
        has_artifact: true,
        error_reason: None,
        capabilities: WorkspaceNodeCapabilitiesDto {
            can_rename: false,
            can_approve: true,
            can_retry: false,
        },
        updated_at: 124.0,
        content: WorkspaceNodeContentDto::Session(WorkspaceSessionNodeContentDto {
            session_handed_over: false,
            session_id: None,
        }),
    };
    // When
    let wire = wire::WorkspaceNodeDetailDto::try_from(detail).unwrap();
    // Then
    assert_eq!(
        wire.classification.unwrap().value,
        Some(wire::workspace_status_classification::Value::Attention as i32)
    );
    assert_eq!(wire.node_execution_id.as_deref(), Some("visit"));
    assert_eq!(wire.node_name.as_deref(), Some("review"));
    assert_eq!(wire.model.as_deref(), Some("test-model"));
    assert_eq!(wire.past_attempts.len(), 1);
    let attempt = &wire.past_attempts[0];
    assert_eq!(attempt.id.as_deref(), Some("previous"));
    assert_eq!(attempt.title.as_deref(), Some("Previous review"));
    assert_eq!(attempt.updated_at, Some(123.5));
    assert_eq!(attempt.error_reason.as_deref(), Some("Failed review"));
}

#[test]
fn test_node詳細の変換_sequenceとfanoutの種別を保つ() {
    // Given
    use crate::usecase::workflow::WorkspaceNodeContentDto;
    use wire::workspace_node_content_dto::Variant;
    let cases = [
        (
            WorkspaceNodeContentDto::Sequence,
            Variant::Sequence(wire::WorkspaceSequenceNodeContentDto {}),
        ),
        (
            WorkspaceNodeContentDto::Fanout,
            Variant::Fanout(wire::WorkspaceFanoutNodeContentDto {}),
        ),
    ];
    for (content, expected) in cases {
        // When
        let wire = wire::WorkspaceNodeContentDto::try_from(content).unwrap();
        // Then
        assert_eq!(wire.variant, Some(expected));
    }
}

#[test]
fn test_session詳細の転送_ドメインの状態と操作可否を既存の形式で配る() {
    use crate::domain::workflow::{NodeCompletionSignalState as S, NodeProcessPresence};
    use crate::domain::workspace_tree::{
        WorkspaceNodeKind, WorkspaceNodeStatus, WorkspaceNodeStatusClassification,
        WorkspaceTreeNode,
    };
    // Given
    let node = WorkspaceTreeNode {
        id: "node".into(),
        title: "Review".into(),
        parent_id: Some("execution".into()),
        sibling_order: 0,
        kind: WorkspaceNodeKind::WorkflowSession,
        status: WorkspaceNodeStatus::Waiting,
        process_presence: NodeProcessPresence::ConfirmedAbsent,
        status_classification: WorkspaceNodeStatusClassification::Attention,
        background_failure: false,
        activity: None,
        error_reason: Some("needs attention".into()),
        updated_at_bits: 124.0_f64.to_bits(),
        execution_id: Some("execution".into()),
        node_execution_id: Some("visit".into()),
        node_name: Some("review".into()),
        attempt: Some(2),
        retry_predecessor_id: None,
        past_attempt_ids: vec!["previous".into()],
        is_retry_history: false,
        completion_signals: S::Pending,
        has_artifact: true,
        session: crate::domain::workflow::NodeSessionUse::Current("session".into()),
        model: Some("test-model".into()),
        provider: None,
        can_rename: true,
        can_approve: true,
        can_retry: false,

        archive_stops_process: false,
        can_archive: false,
        display_command: None,
        shell: None,
        cwd: None,
        command_result: None,
        worktree: None,
        dynamic_fanout: false,
    };
    for (session, expected) in [
        (crate::domain::workflow::NodeSessionUse::NotConnected, false),
        (crate::domain::workflow::NodeSessionUse::HandedOver, true),
    ] {
        let mut row = node.clone();
        row.session = session;
        let dto = crate::usecase::workflow::WorkspaceSessionNodeContentDto {
            session_id: None,
            session_handed_over: expected,
        };
        // When
        let message = wire::WorkspaceNodeDetailDto::try_from((row, false)).unwrap();
        let content = wire::WorkspaceSessionNodeContentDto::try_from(dto).unwrap();
        // Then
        assert_eq!(content.session_handed_over, Some(expected));
        assert_eq!(
            message.content.unwrap().variant,
            Some(wire::workspace_node_content_dto::Variant::Session(content))
        );
    }
    {
        // When
        let message = wire::WorkspaceNodeDetailDto::try_from((node, true)).unwrap();
        let actual =
            wire::from_message("releash.client.v1.WorkspaceNodeDetailDto", &message).unwrap();
        // Then
        let expected = serde_json::json!({
            "id": "node", "title": "Review", "classification": "attention", "status": "waiting",
            "processPresence": "confirmed_absent", "nodeExecutionId": "visit", "nodeName": "review",
            "model": "test-model", "pastAttempts": [], "executionId": "execution", "archiveStopsProcess": true,
            "hasArtifact": true, "errorReason": "needs attention", "updatedAt": 124.0,
            "capabilities": {"canRename": true, "canApprove": true, "canRetry": false},
            "content": {"kind": "session", "sessionId": "session", "sessionHandedOver": false}
        });
        assert_eq!(actual, expected);
    }
}

mod workflow_definition {
    use super::*;
    use crate::domain::workflow as domain;

    #[test]
    fn test_完了要求の転送_承認を往復し指定がなければ省略する() {
        // Given
        let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml("name: test\ndescription: test\nnodes:\n  main: {session: {provider: codex}, artifact: result, completion: {require: approval}}").unwrap();
        let approval = serde_json::json!({"require": "approval"});
        for (node, expected) in [
            (domain::NodeDefinition::default(), None),
            (
                domain::NodeDefinition {
                    completion: domain::NodeCompletion::require_approval(),
                    ..Default::default()
                },
                Some(&approval),
            ),
            (
                workflow.node_by_name("main").unwrap().clone(),
                Some(&approval),
            ),
        ] {
            // When
            let dto = wire::NodeDefinitionDto::try_from(node).unwrap();
            let value = wire::from_message("releash.client.v1.NodeDefinitionDto", &dto).unwrap();
            // Then
            assert_eq!(value.get("completion"), expected);
            assert_eq!(
                wire::from_message(
                    "releash.client.v1.NodeDefinitionDto",
                    &wire::to_message::<wire::NodeDefinitionDto>(
                        "releash.client.v1.NodeDefinitionDto",
                        value.clone()
                    )
                    .unwrap()
                )
                .unwrap(),
                value
            );
        }
    }

    #[test]
    fn test_workflow出力_既存の転送形式で直列化する() {
        // Given
        let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
            r#"
name: wf
description: desc
schemas:
  plan: {type: object, properties: {passed: {type: boolean}}, required: [passed]}
nodes:
  node:
    session: {provider: claude, facets: {instruction: inst}}
    artifact: plan
    input: [{item: plan}]
"#,
        )
        .unwrap();
        // When
        let actual = workflow_json(&workflow, domain::WorkflowSourceFormat::Yaml);

        // Then
        assert_eq!(
            actual,
            serde_json::json!({
                "name": "wf",
                "description": "desc",
                "origin":"user", "files":[{"origin":"user","path":"wf.yml"}],
                "diagnostics": [],
                "sourceFormat": "yaml",
                "canOpenInEditor": true,
                "nodes": [{
                    "name": "node",
                    "kind": "session",
                    "session": {
                        "provider": "claude",
                        "facets": {
                            "instruction": "inst"
                        }
                    },
                    "artifact": "plan",
                    "input": [{"name": "item", "contract": "plan"}]
                }]
            })
        );
    }

    #[test]
    fn test_定義の形式_luaを出所の情報だけに含める() {
        // Given
        let workflow = domain::WorkflowDefinitionContent {
            name: "lua-workflow".to_string(),
            description: "Lua".to_string(),
            ..domain::WorkflowDefinitionContent::default()
        };

        // When
        let value = workflow_json(&workflow, domain::WorkflowSourceFormat::Lua);

        // Then
        assert_eq!(value["sourceFormat"], "lua");
        assert!(serde_json::to_value(
            crate::adaptor::gateway::workflow::schema::WorkflowDefinitionYaml {
                name: workflow.name.clone(),
                description: workflow.description.clone(),
                schemas: workflow.schemas.clone(),
                nodes: workflow.nodes.clone()
            }
        )
        .unwrap()
        .get("sourceFormat")
        .is_none());
    }

    #[test]
    fn test_セッションの転送_知識の指定順とproviderと権限を保つ() {
        // Given
        let definition = domain::WorkflowDefinitionContent {
            name: "wf".to_string(),
            description: String::new(),
            nodes: vec![domain::NodeDefinition {
                name: "review".to_string(),
                kind: domain::NodeKind::Session(domain::SessionSpec {
                    provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                    permission: Some(domain::SessionPermission::ReadOnly),
                    facets: domain::FacetRefs {
                        knowledge: vec!["knowledge-a".to_string(), "knowledge-b".to_string()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
            entry: "review".to_string(),
            ..Default::default()
        };

        // When
        let value = workflow_json(&definition, domain::WorkflowSourceFormat::Yaml);

        // Then
        assert_eq!(
            value["nodes"][0]["session"]["facets"]["knowledge"],
            serde_json::json!(["knowledge-a", "knowledge-b"])
        );
        assert_eq!(
            value["nodes"][0]["session"]["provider"],
            serde_json::json!("codex")
        );
        assert_eq!(
            value["nodes"][0]["session"]["permission"],
            serde_json::json!("read-only")
        );
    }

    #[test]
    fn test_並列実行の転送_子と配列または成果物の参照を保持する() {
        // Given
        let literal = domain::FanoutSpec {
            children: vec![domain::ChildEntry {
                name: "review".into(),
                inputs: vec![],
                rules: None,
            }],
            items: Some(domain::ItemsSource::Literal(vec![
                crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
                    serde_json::json!({"thread_id":"thread-1"}),
                ),
            ])),
        };
        // When / Then
        assert_eq!(
            wire::from_message(
                "releash.client.v1.FanoutSpecDto",
                &wire::FanoutSpecDto::try_from(literal).unwrap()
            )
            .unwrap(),
            serde_json::json!({
                "children": [{"name": "review"}],
                "items": [{"thread_id": "thread-1"}]
            })
        );

        let reference = domain::FanoutSpec {
            children: ["review-opus", "review-gpt"]
                .into_iter()
                .map(|name| domain::ChildEntry {
                    name: name.into(),
                    inputs: vec![],
                    rules: None,
                })
                .collect(),
            items: Some(domain::ItemsSource::ArtifactField {
                node: "scan".into(),
                field_path: domain::value_objects::FieldPath::new(["threads"]),
            }),
        };
        assert_eq!(
            wire::from_message(
                "releash.client.v1.FanoutSpecDto",
                &wire::FanoutSpecDto::try_from(reference).unwrap()
            )
            .unwrap(),
            serde_json::json!({
                "children": [{"name": "review-opus"}, {"name": "review-gpt"}],
                "items": "scan.threads"
            })
        );
    }

    #[test]
    fn test_定義詳細_重複した定義も出所とファイルと診断を返す() {
        // Given
        let user = &crate::usecase::workflow::test_helpers::test_origins().directories()[0];
        let catalog = domain::WorkflowCatalog::new(vec![
            user.child("dup.yml").unwrap(),
            user.child("dup.lua").unwrap(),
        ]);
        let entry = catalog.find("dup").unwrap();
        let definition =
            domain::WorkflowDefinition::restore(entry.clone(), |_| panic!("duplicate"));
        // When
        let dto = wire::WorkflowDto::try_from((definition, entry.diagnostics())).unwrap();
        // Then
        assert_eq!(dto.name.as_deref(), Some("dup"));
        assert_eq!(dto.description.as_deref(), Some(""));
        assert!(dto.nodes.unwrap().items.is_empty());
        assert!(dto.source_format.is_none());
        assert_eq!(dto.origin, wire::DefinitionOrigin::User as i32);
        assert_eq!(
            dto.files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            ["dup.lua", "dup.yml"]
        );
        assert_eq!(dto.diagnostics[0].code.as_deref(), Some("WFS006"));
    }

    fn workflow_json(
        content: &domain::WorkflowDefinitionContent,
        format: domain::WorkflowSourceFormat,
    ) -> serde_json::Value {
        let ext = match format {
            domain::WorkflowSourceFormat::Yaml => "yml",
            domain::WorkflowSourceFormat::Lua => "lua",
        };
        let file = crate::usecase::workflow::test_helpers::test_origins().directories()[0]
            .child(&format!("{}.{ext}", content.name))
            .unwrap();
        let definition = domain::WorkflowDefinition::restore(
            domain::WorkflowCatalog::new(vec![file]).entries()[0].clone(),
            |_| domain::ParsedDefinition::Valid {
                content: content.clone(),
                node_spans: Default::default(),
            },
        );
        wire::from_message(
            "releash.client.v1.WorkflowDto",
            &wire::WorkflowDto::try_from((definition, vec![])).unwrap(),
        )
        .unwrap()
    }
}

#[test]
fn test_workspace転送_省略されていない不正な設定を拒否する() {
    use crate::domain::workspace_state::WorkspaceState;
    // Given
    for (tabs, layout) in [
        (Some(wire::WorkspaceTabsStateDto::default()), None),
        (None, Some(wire::WorkspaceLayoutStateDto::default())),
    ] {
        let message = wire::WorkspaceStateDto {
            version: Some(1),
            tabs,
            layout,
            ..Default::default()
        };
        // When / Then
        assert!(WorkspaceState::try_from(message).is_err());
    }
}

#[test]
fn test_thread状態_未指定を拒否する() {
    // Given
    let state = wire::ReviewThreadStateDto {
        value: Some(wire::review_thread_state_dto::Value::Unspecified as i32),
    };
    // When
    let result = crate::domain::comment::State::try_from(state);
    // Then
    assert_eq!(result.unwrap_err(), "Invalid ReviewThreadStateDto");
}

#[test]
fn test_workflow応答_connectの詳細と一覧は三状態の値を保ち削除項目を含まない() {
    use prost::Message;
    use serde_json::json;
    use wire::{from_message, WorkflowExecutionView};
    // Given / When / Then
    use crate::adaptor::presenter::workflow_wire as view;
    for (status, expected) in [
        (view::ExecutionStatusView::Running, "running"),
        (view::ExecutionStatusView::Completed, "completed"),
        (view::ExecutionStatusView::Unreadable, "unreadable"),
    ] {
        let value = json!({
            "id": "execution-1", "workflowName": "review", "status": expected,
            "currentNode": "review", "worktreePath": "/repo",
            "startedAt": 1.0, "updatedAt": 2.0, "completedAt": null,
            "totalTokenUsage": {"inputTokens": 13, "outputTokens": 8},
            "nodeExecutions": [], "artifacts": [], "fanouts": [], "approvalTarget": null
        });
        let view = view::WorkflowExecutionView {
            id: "execution-1".into(),
            workflow_name: "review".into(),
            status,
            current_node: Some("review".into()),
            worktree_path: "/repo".into(),
            started_at: 1.0,
            updated_at: 2.0,
            completed_at: None,
            total_token_usage: view::TokenUsageView {
                input_tokens: 13,
                output_tokens: 8,
            },
            node_executions: vec![],
            artifacts: vec![],
            fanouts: vec![],
            approval_target: None,
        };
        let wire = WorkflowExecutionView::try_from(view).unwrap();
        let decoded = WorkflowExecutionView::decode(wire.encode_to_vec().as_slice()).unwrap();
        assert_eq!(
            from_message("releash.client.v1.WorkflowExecutionView", &decoded).unwrap(),
            value
        );
    }
}

#[test]
fn test_三層のファセット_一覧と診断で隠れた二件を順に送る() {
    use crate::domain::workflow::{
        services::facet_loading::ReferencedFacet,
        value_objects::diagnostic::{DiagnosedFacet, DiagnosticReport},
        Facet, FacetKind, FacetPath, ManagedWorktree, RepositoryTrust,
    };
    // Given
    let tree = ManagedWorktree::new("/wt".into(), "/repo".into(), RepositoryTrust::Trusted);
    let origins = crate::usecase::workflow::test_helpers::test_origins().for_worktree(&tree);
    let path = FacetPath::new("a.md").unwrap();
    let files = origins
        .directories()
        .iter()
        .map(|dir| dir.facet(&path))
        .collect::<Vec<_>>();
    let item = ReferencedFacet {
        kind: FacetKind::Policy,
        facet: Facet::restore(files[0].clone(), "abc".into()),
        hidden: files[1..].to_vec(),
        usage: vec![],
    };
    let report = DiagnosticReport {
        items: vec![],
        workflows: vec![],
        facets: vec![DiagnosedFacet {
            kind: item.kind,
            path,
            file: files[0].clone(),
            hidden: item.hidden.clone(),
            summary: Default::default(),
        }],
    };
    // When
    let summary = wire::FacetSummaryDto::try_from(item).unwrap();
    let report = wire::DiagnosticReport::try_from(report).unwrap();
    // Then
    assert_eq!(summary.hidden_files, report.facets[0].hidden_files);
    assert_eq!(
        summary
            .hidden_files
            .iter()
            .map(|f| f.origin())
            .collect::<Vec<_>>(),
        [
            wire::DefinitionOrigin::User,
            wire::DefinitionOrigin::Builtin
        ]
    );
}

#[test]
fn test_定義概要_転送型に各項目を保持する() {
    use crate::domain::workflow;
    // Given
    let domain = (
        crate::usecase::workflow::test_helpers::definition(workflow::WorkflowDefinitionContent {
            name: "wf".into(),
            description: "desc".into(),
            ..Default::default()
        }),
        true,
    );
    // When
    let mapped = crate::adaptor::presenter::client::WorkflowSummaryDto::try_from(domain).unwrap();
    // Then
    assert_eq!(mapped.name.as_deref(), Some("wf"));
    assert_eq!(mapped.description.as_deref(), Some("desc"));
    assert_eq!(mapped.origin, 1);
    assert_eq!(mapped.is_running, Some(true));
    assert_eq!(
        mapped.source_format.unwrap().value,
        Some(crate::adaptor::presenter::client::workflow_source_format::Value::Yaml as i32)
    );
    assert!(!mapped.duplicated);
}

#[test]
fn test_facet概要_転送型に各項目を保持する() {
    use crate::domain::workflow;
    // Given
    let file = crate::usecase::workflow::test_helpers::test_origins().directories()[0]
        .child("coding")
        .unwrap();
    let domain = workflow::services::facet_loading::ReferencedFacet {
        facet: workflow::Facet::restore(
            file,
            "
# desc
body"
                .into(),
        ),
        kind: workflow::FacetKind::Policy,
        usage: vec![],
        hidden: vec![],
    };
    // When
    let mapped = crate::adaptor::presenter::client::FacetSummaryDto::try_from(domain).unwrap();
    // Then
    assert_eq!(mapped.path, "coding");
    assert_eq!(mapped.kind.as_deref(), Some("policy"));
    assert!(mapped.hidden_files.is_empty());
    assert_eq!(mapped.origin, 1);
}

#[test]
fn test_定義の概要と詳細_読取失敗と名前の重複を区別する() {
    use crate::adaptor::presenter::client::{WorkflowDto, WorkflowSummaryDto};
    use crate::domain::workflow::*;
    // Given
    let directories = crate::usecase::workflow::test_helpers::test_origins().directories();
    let user = &directories[0];
    let catalog = WorkflowCatalog::new(vec![
        user.child("broken.yml").unwrap(),
        user.child("duplicate.yml").unwrap(),
        user.child("duplicate.lua").unwrap(),
        directories[1].child("builtin.yml").unwrap(),
    ]);
    for entry in catalog.entries() {
        let definition = WorkflowDefinition::restore(entry.clone(), |_| {
            crate::usecase::workflow::test_helpers::unreadable("broken", "unreadable")
        });
        let Err(WorkflowError::Diagnostics(items)) = definition.content() else {
            panic!()
        };
        // When
        let summary = WorkflowSummaryDto::try_from((definition.clone(), false)).unwrap();
        let detail = WorkflowDto::try_from((definition.clone(), items.clone())).unwrap();
        // Then
        assert_eq!(summary.duplicated, entry.is_duplicated());
        assert_eq!(detail.duplicated, entry.is_duplicated());
        assert_eq!(
            detail.can_open_in_editor,
            !entry.is_duplicated() && entry.origin() == DefinitionOrigin::User
        );
        assert_eq!(
            detail.diagnostics[0].code.as_deref(),
            Some(if entry.is_duplicated() {
                "WFS006"
            } else {
                "WFS001"
            })
        );
    }
}

#[test]
fn test_実行の転送_公開項目の名前と実行状態と成果物を保持する() {
    // Given
    use crate::adaptor::presenter::workflow_wire::*;
    fn execution() -> WorkflowExecutionView {
        WorkflowExecutionView {
            id: "execution-1".to_string(),
            workflow_name: "review".to_string(),
            status: ExecutionStatusView::Running,
            current_node: Some("review".to_string()),
            worktree_path: "/repo".to_string(),
            started_at: 1.0,
            updated_at: 2.0,
            completed_at: None,
            total_token_usage: TokenUsageView::default(),
            node_executions: Vec::new(),
            artifacts: vec![ArtifactView {
                node_name: "request".to_string(),
                contract: None,
                value: crate::domain::workflow::WorkflowValue::String("review".to_string()),
                produced_at: 1.0,
            }],
            fanouts: Vec::new(),
            approval_target: None,
        }
    }

    // When
    let value = crate::adaptor::presenter::client::from_message(
        "releash.client.v1.WorkflowExecutionView",
        &crate::adaptor::presenter::client::WorkflowExecutionView::try_from(execution()).unwrap(),
    )
    .unwrap();
    // Then
    assert_eq!(value["id"], "execution-1");
    assert_eq!(value["status"], "running");
    assert_eq!(value["artifacts"][0]["nodeName"], "request");
    let mut keys = value
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "approvalTarget",
            "artifacts",
            "completedAt",
            "currentNode",
            "fanouts",
            "id",
            "nodeExecutions",
            "startedAt",
            "status",
            "totalTokenUsage",
            "updatedAt",
            "workflowName",
            "worktreePath",
        ]
    );
}

#[test]
fn test_公開actor投影_sessionidを公開しない() {
    // Given
    use crate::domain::comment::{Author, Comment, State, Target, Thread};
    let thread = Thread {
        id: "thread".into(),
        worktree_name: "wt".into(),
        target: Target {
            file_path: None,
            line_number: None,
            end_line: None,
            side: None,
            end_side: None,
        },
        state: State::Open,
        comments: vec![Comment {
            id: "comment".into(),
            thread_id: "thread".into(),
            author: Author::provider_agent("codex".into(), Some("secret-session".into())),
            content: "Claim".into(),
            created_at: 1.0,
        }],
        resolve: None,
        created_at: 1.0,
        updated_at: 1.0,
        version: 1,
        can_resolve: true,
        metadata: Default::default(),
    };
    assert_eq!(
        thread.comments[0].author.session_id.as_deref(),
        Some("secret-session")
    );

    // When
    let wire = wire::ReviewThreadDto::try_from(thread).unwrap();
    let json = wire::from_message("releash.client.v1.ReviewThreadDto", &wire).unwrap();
    // Then
    assert_eq!(json["author"]["kind"], "agent");
    assert_eq!(json["comments"][0]["author"]["kind"], "agent");
    let json = json.to_string();
    assert!(!json.contains("sessionId"));
    assert!(!json.contains("secret-session"));
}
