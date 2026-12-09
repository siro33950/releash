use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::workflow::execution_worktree_path;
use releashd::test_support::integration::workflow::workspace_worktree_path_with;
use releashd::test_support::integration::workflow::FactLogReadBackend;
use releashd::test_support::integration::workflow::IsolatedWorktree;
use releashd::test_support::integration::workflow::NodeFactMeta;
use releashd::test_support::integration::workflow::StoredWorkspaceWorktreePathQuery;
use releashd::test_support::integration::workflow::WorktreeContextReadError;
use releashd::test_support::integration::workflow::{
    NodeExecutionFailureKind, RuntimeFailureObservedFact,
};

use releashd::test_support::integration::workflow::ArtifactProducedFact;
use releashd::test_support::integration::workflow::ExecutionParentRef;
use releashd::test_support::integration::workflow::ExecutionTreeLaunch;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::SchemaDef;
use releashd::test_support::integration::workflow::WorkflowDefinitionContent;

use releashd::test_support::integration::workflow::SessionAttachedFact;
use releashd::test_support::integration::workflow::StartedFact;
use releashd::test_support::integration::workflow::StopReceivedFact;
use releashd::test_support::integration::workflow::SubmitReceivedFact;
use releashd::test_support::integration::workflow::TreeRootFact;

use std::sync::Arc;

use releashd::test_support::integration::workflow::{
    new_definition_id, NodeDefinitionId, NodeExecutionId, WorkflowValue,
};

fn id(value: &str) -> NodeExecutionId {
    NodeExecutionId::new(value.into()).unwrap()
}

fn json(value: &WorkflowValue) -> serde_json::Value {
    serde_json::from_str(&value.to_compact_json_text()).unwrap()
}

const TREE: &str = "00000000-0000-4000-8000-000000001733";
const ROOT: &str = "/repo-worktrees/development";

struct Fixture {
    directory: tempfile::TempDir,
    store: Arc<LocalEventStore>,
    backend: FactLogReadBackend,
    root: NodeFactMeta,
    child: NodeFactMeta,
    root_definition: NodeDefinitionId,
    second_definition: Option<NodeDefinitionId>,
}

impl Fixture {
    async fn new(isolated_child: bool) -> Self {
        Self::with_contract(isolated_child, false).await
    }

    async fn with_contract(isolated_child: bool, contract: bool) -> Self {
        Self::with_slots(isolated_child, contract, false).await
    }

    async fn with_slots(isolated_child: bool, contract: bool, fanout: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let mut definition: WorkflowDefinitionContent = releashd::test_support::integration::workflow::parse_workflow_yaml(&format!("name: context\ndescription: test\nnodes:\n  main: {{worktree: isolated, sequence: {{children: [child]}}}}\n  child: {{worktree: {}, session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}", if isolated_child {"isolated"} else {"shared"})).unwrap();
        if fanout {
            definition.nodes.iter_mut().find(|node| node.name == "main").unwrap().kind =
                releashd::test_support::integration::workflow::parse_workflow_yaml("name: test\ndescription: test\nnodes:\n  main: {fanout: {items: [x, y], children: [child]}}\n  child: {session: {provider: codex}}")
                    .unwrap().node_by_name("main").unwrap().kind.clone();
        }
        if contract {
            definition.schemas.insert(
                "result".into(),
                SchemaDef::Object {
                    properties: [("summary".into(), SchemaDef::String { r#enum: None })].into(),
                    required: ["summary".into()].into(),
                },
            );
            definition
                .nodes
                .iter_mut()
                .find(|node| node.name == "child")
                .unwrap()
                .artifact = Some("result".into());
        }
        let definition = definition.load(&mut new_definition_id).unwrap();
        let root_definition = definition.entry().clone();
        let (child_definition, second_definition, items) = if fanout {
            let (expanded, items) = definition
                .with_item_definitions(&root_definition, 2, &mut new_definition_id)
                .unwrap();
            (
                expanded.ids_by_display_name("child#0")[0].clone(),
                Some(expanded.ids_by_display_name("child#1")[0].clone()),
                items,
            )
        } else {
            (
                definition.ids_by_display_name("child")[0].clone(),
                None,
                vec![],
            )
        };
        let root = NodeFactMeta {
            tree_id: TREE.into(),
            node_execution_id: id(TREE),
            parent_id: None,
            node_name: "main".into(),
            kind: if fanout {
                NodeKindName::Fanout
            } else {
                NodeKindName::Sequence
            },
            attempt: 1,
        };
        releashd::test_support::integration::workflow::append_single_fact(
            &store,
            &root,
            &NodeFact::Started(StartedFact {
                definition_id: root_definition.clone(),
                worktree: Some(IsolatedWorktree::for_attempt("/repo", &id(TREE), 1)),
                parent: None,
                root: Some(Box::new(TreeRootFact {
                    repository_root: Some("/repo".into()),
                    workspace_identity: ROOT.into(),
                    worktree_path: ROOT.into(),
                    request: String::new(),
                    workflow_name: definition.name().into(),
                    definition: Some(definition),
                    launched_as: ExecutionTreeLaunch::Workflow,
                })),
            }),
            1,
        )
        .await
        .unwrap();
        if !items.is_empty() {
            releashd::test_support::integration::workflow::append_single_fact(
                &store,
                &root,
                &NodeFact::ItemDefinitionsCreated(items),
                1,
            )
            .await
            .unwrap();
        }
        let child = NodeFactMeta {
            tree_id: TREE.into(),
            node_execution_id: id("child-attempt"),
            parent_id: Some(id(TREE)),
            node_name: "child".into(),
            kind: NodeKindName::Session,
            attempt: 2,
        };
        releashd::test_support::integration::workflow::append_single_fact(
            &store,
            &child,
            &NodeFact::Started(StartedFact {
                definition_id: child_definition,
                worktree: isolated_child
                    .then(|| IsolatedWorktree::for_attempt("/repo", &child.node_execution_id, 2)),
                parent: Some(if fanout {
                    ExecutionParentRef::fanout_child(id(TREE), Some(0), 0)
                } else {
                    ExecutionParentRef::sequence_child(id(TREE))
                }),
                root: None,
            }),
            2,
        )
        .await
        .unwrap();
        let backend = FactLogReadBackend::Live(store.clone());
        Self {
            directory,
            store,
            backend,
            root_definition,
            second_definition,
            root,
            child,
        }
    }

    fn read(&self) -> releashd::test_support::integration::workflow::WorkflowUsecase {
        releashd::test_support::integration::platform::workflow_services(
            self.store.clone(),
            Some(self.directory.path().join("workflows")),
        )
    }

    async fn append_child(&self, fact: NodeFact) {
        releashd::test_support::integration::workflow::append_single_fact(
            &self.store,
            &self.child,
            &fact,
            3,
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
pub async fn test_隔離読み取り_sessionの起動先を直近の隔離祖先から導出しworkspaceを維持する() {
    // Given
    for isolated_child in [false, true] {
        let fixture = Fixture::new(isolated_child).await;
        let owner = if isolated_child {
            &fixture.child
        } else {
            &fixture.root
        };
        let expected =
            IsolatedWorktree::for_attempt("/repo", &owner.node_execution_id, owner.attempt);

        // When
        use releashd::test_support::integration::sessions::AgentSessionRepository;
        fixture
            .append_child(NodeFact::SessionAttached(SessionAttachedFact {
                session_id: "agent".into(),
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: false,
            }))
            .await;
        let repository =
            releashd::test_support::integration::sessions::LocalAgentSessionRepository::new(
                fixture.store.clone(),
            );
        let context = repository.find("agent").await.unwrap().unwrap();
        let workspace = workspace_worktree_path(&fixture.backend, &expected.path)
            .await
            .unwrap();

        // Then
        assert_eq!(context.session().worktree_path(), expected.path);
        assert_eq!(context.session().workspace().as_str(), ROOT);
        assert_eq!(workspace, ROOT);
    }
}

#[tokio::test]
pub async fn test_隔離読み取り_実体なしでも実行中と失敗後とabort後のbranchとpathを再構築する() {
    // Given
    for terminal in [
        None,
        Some(NodeFact::RuntimeFailureObserved(
            RuntimeFailureObservedFact {
                reason: "creation failed".into(),
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            },
        )),
        Some(NodeFact::ExecutionCompleted),
    ] {
        let fixture = Fixture::new(true).await;
        let expected = IsolatedWorktree::for_attempt("/repo", &fixture.child.node_execution_id, 2);
        if let Some(fact) = terminal {
            fixture.append_child(fact).await;
        }

        // When
        let state = fixture
            .read()
            .get_execution_state(TREE)
            .await
            .unwrap()
            .unwrap();
        let node = state
            .node_executions
            .iter()
            .find(|node| node.id == fixture.child.node_execution_id)
            .unwrap();
        let dto = releashd::test_support::integration::workflow::workflow_execution_to_view(
            state.clone(),
        );

        // Then
        assert_eq!(node.worktree.as_ref(), Some(&expected));
        assert!(node.artifact.is_none());
        let node = dto
            .node_executions
            .iter()
            .find(|node| node.id == fixture.child.node_execution_id.as_str())
            .unwrap();
        assert_eq!(node.attempt, fixture.child.attempt);
        let worktree = node.worktree.as_ref().unwrap();
        assert_eq!(worktree.branch, expected.branch);
        assert_eq!(worktree.path, expected.path);
    }
}

#[tokio::test]
pub async fn test_隔離出力_再構築後もcontractなしsessionと合成子の成果を取得する() {
    // Given
    let fixture = Fixture::new(true).await;
    fixture
        .append_child(NodeFact::SubmitReceived(SubmitReceivedFact {
            request_id: Some("submitted".into()),
        }))
        .await;
    fixture
        .append_child(NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }))
        .await;
    let expected = IsolatedWorktree::for_attempt("/repo", &fixture.child.node_execution_id, 2);

    // When
    let read = fixture.read();
    let child = read.get_output(TREE, "child").await.unwrap();
    let composite = read.get_output(TREE, "main").await.unwrap();

    // Then
    let child = json(&child.unwrap().value);
    assert_eq!(
        child,
        serde_json::json!({"worktree": {"branch": expected.branch, "path": expected.path}})
    );
    let composite = json(&composite.unwrap().value);
    assert_eq!(composite["child"], child);
    assert_eq!(
        composite["worktree"]["path"],
        IsolatedWorktree::for_attempt("/repo", &id(TREE), 1).path
    );
}

#[tokio::test]
pub async fn test_隔離読み取り_所有者やattemptや配置が一致しないpathを拒否する() {
    // Given
    let fixture = Fixture::new(true).await;
    let owned = IsolatedWorktree::for_attempt("/repo", &fixture.child.node_execution_id, 2);

    // When / Then
    for path in [
        IsolatedWorktree::for_attempt("/repo", &id("unknown"), 2).path,
        IsolatedWorktree::for_attempt("/repo", &fixture.child.node_execution_id, 3).path,
        owned.path.replace("/repo-worktrees", "/another-worktrees"),
    ] {
        assert!(
            workspace_worktree_path(&fixture.backend, &path)
                .await
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(
        workspace_worktree_path(&fixture.backend, ROOT)
            .await
            .unwrap(),
        ROOT
    );
}

#[tokio::test]
pub async fn test_隔離出力_contractの提出情報を保ちworktreeを合成する() {
    // Given
    let fixture = Fixture::with_contract(true, true).await;
    fixture
        .append_child(NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: Some("result".into()),
            value: WorkflowValue::Object(
                [("summary".into(), WorkflowValue::String("done".into()))].into(),
            ),
            request_id: Some("request-1".into()),
        }))
        .await;
    fixture
        .append_child(NodeFact::SubmitReceived(SubmitReceivedFact {
            request_id: Some("request-1".into()),
        }))
        .await;
    fixture
        .append_child(NodeFact::StopReceived(StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }))
        .await;
    // When
    let output = fixture.read().get_output(TREE, "child").await.unwrap();
    // Then
    let output = output.unwrap();
    let structured_output = json(&output.value);
    assert_eq!(output.contract.as_deref(), Some("result"));
    assert_eq!(output.request_id.as_deref(), Some("request-1"));
    assert_eq!(structured_output["summary"], "done");
    assert_eq!(
        structured_output["worktree"]["path"],
        IsolatedWorktree::for_attempt("/repo", &id("child-attempt"), 2).path
    );
}

#[tokio::test]
pub async fn test_隔離出力_同名slotの開始順と提出順が異なっても提出した所有者の値を返す() {
    // Given
    let fixture = Fixture::with_slots(true, true, true).await;
    let second = NodeFactMeta {
        node_execution_id: id("second-slot"),
        attempt: 1,
        ..fixture.child.clone()
    };
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        &second,
        &NodeFact::Started(StartedFact {
            definition_id: fixture.second_definition.clone().unwrap(),
            worktree: None,
            parent: Some(ExecutionParentRef::fanout_child(id(TREE), Some(1), 0)),
            root: None,
        }),
        3,
    )
    .await
    .unwrap();
    for (meta, timestamp, request) in [
        (&fixture.child, 4, "first"),
        (&second, 5, "second"),
        (&fixture.child, 6, "last"),
    ] {
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            meta,
            &NodeFact::SubmitReceived(SubmitReceivedFact {
                request_id: Some(request.into()),
            }),
            timestamp,
        )
        .await
        .unwrap();
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            meta,
            &NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: Some("result".into()),
                value: WorkflowValue::Object(
                    [("summary".into(), WorkflowValue::String(request.into()))].into(),
                ),
                request_id: Some(request.into()),
            }),
            timestamp,
        )
        .await
        .unwrap();
        // When
        let name = if meta == &fixture.child {
            "child#0"
        } else {
            "child#1"
        };
        let output = fixture.read().get_output(TREE, name).await.unwrap();
        // Then
        let expected =
            IsolatedWorktree::for_attempt("/repo", &meta.node_execution_id, meta.attempt);
        let output = output.unwrap();
        assert_eq!(output.contract.as_deref(), Some("result"));
        assert_eq!(
            json(&output.value),
            serde_json::json!({"summary": request, "worktree": {"branch": expected.branch, "path": expected.path}})
        );
        assert_eq!(output.request_id.as_deref(), Some(request));
        assert_eq!(output.submitted_at, Some(timestamp as f64 / 1000.0));
        assert_eq!(output.produced_at, timestamp as f64 / 1000.0);
    }
}

#[tokio::test]
pub async fn test_隔離出力_contractなしslotも最後に提出した所有者の成果を返す() {
    // Given
    let fixture = Fixture::with_slots(true, false, true).await;
    let second = NodeFactMeta {
        node_execution_id: id("second-slot"),
        attempt: 1,
        ..fixture.child.clone()
    };
    releashd::test_support::integration::workflow::append_single_fact(
        &fixture.store,
        &second,
        &NodeFact::Started(StartedFact {
            definition_id: fixture.second_definition.clone().unwrap(),
            worktree: None,
            parent: Some(ExecutionParentRef::fanout_child(id(TREE), Some(1), 0)),
            root: None,
        }),
        3,
    )
    .await
    .unwrap();
    for (meta, timestamp) in [(&fixture.child, 4), (&second, 6)] {
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            meta,
            &NodeFact::SubmitReceived(SubmitReceivedFact {
                request_id: Some(meta.node_execution_id.to_string()),
            }),
            timestamp,
        )
        .await
        .unwrap();
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            meta,
            &NodeFact::StopReceived(StopReceivedFact {
                result_summary: None,
                token_usage: None,
            }),
            timestamp + 1,
        )
        .await
        .unwrap();
        // When
        let name = if meta == &fixture.child {
            "child#0"
        } else {
            "child#1"
        };
        let output = fixture.read().get_output(TREE, name).await.unwrap();
        // Then
        let structured_output = json(&output.unwrap().value);
        let expected =
            IsolatedWorktree::for_attempt("/repo", &meta.node_execution_id, meta.attempt);
        assert_eq!(
            structured_output,
            serde_json::json!({"worktree": {"branch": expected.branch, "path": expected.path}})
        );
        let folded =
            releashd::test_support::integration::workflow::fold_tree_from(&fixture.backend, TREE)
                .await
                .unwrap()
                .unwrap();
        let node = folded
            .aggregate
            .node_execution(&meta.node_execution_id)
            .unwrap();
        assert_eq!(json(node.artifact.as_ref().unwrap()), structured_output);
    }
}

#[tokio::test]
pub async fn test_隔離context_取得済みrootだけで隔離cwdを導出しroot行を再取得しない() {
    // Given
    let fixture = Fixture::new(false).await;
    let row = fixture
        .backend
        .run_indexed(|connection| {
            Ok(
                releashd::test_support::integration::persistence::first_row_of_tree(
                    connection, TREE,
                )
                .unwrap()
                .unwrap(),
            )
        })
        .await
        .unwrap();
    let root = releashd::test_support::integration::workflow::read_tree_context(&row.detail)
        .unwrap()
        .unwrap();
    let root_meta =
        releashd::test_support::integration::workflow::node_meta_from_row(&row).unwrap();
    rusqlite::Connection::open(fixture.directory.path().join("local-event-store.sqlite3"))
        .unwrap()
        .execute(
            "DELETE FROM node_events WHERE node_execution_id = ?1",
            [TREE],
        )
        .unwrap();
    // When
    let path = execution_worktree_path(&fixture.backend, fixture.child, root_meta, root)
        .await
        .unwrap();
    // Then
    assert_eq!(
        path,
        IsolatedWorktree::for_attempt("/repo", &id(TREE), 1).path
    );
}

#[tokio::test]
pub async fn test_実効cwd_自身か直近の隔離祖先で確定したら上位行と定義を読まない() {
    // Given
    for isolated_child in [true, false] {
        let fixture = Fixture::new(isolated_child).await;
        let row = fixture
            .backend
            .run_indexed(|connection| {
                Ok(
                    releashd::test_support::integration::persistence::first_row_of_tree(
                        connection, TREE,
                    )
                    .unwrap()
                    .unwrap(),
                )
            })
            .await
            .unwrap();
        let mut root =
            releashd::test_support::integration::workflow::read_tree_context(&row.detail)
                .unwrap()
                .unwrap();
        let root_meta =
            releashd::test_support::integration::workflow::node_meta_from_row(&row).unwrap();
        root.definition["entry"] = serde_json::json!("unread-root");
        let ancestor = NodeFactMeta {
            node_execution_id: id("nearest"),
            parent_id: Some(id("missing-parent")),
            ..fixture.root.clone()
        };
        releashd::test_support::integration::workflow::append_single_fact(
            &fixture.store,
            &ancestor,
            &NodeFact::Started(StartedFact {
                definition_id: fixture.root_definition.clone(),
                worktree: None,
                parent: Some(ExecutionParentRef::sequence_child(id("missing-parent"))),
                root: None,
            }),
            4,
        )
        .await
        .unwrap();
        let mut child = fixture.child;
        child.parent_id = Some(id(if isolated_child {
            "missing-parent"
        } else {
            "nearest"
        }));
        let owner = if isolated_child { &child } else { &ancestor };
        let expected =
            IsolatedWorktree::for_attempt("/repo", &owner.node_execution_id, owner.attempt);
        // When
        let path = execution_worktree_path(&fixture.backend, child, root_meta, root)
            .await
            .unwrap();
        // Then
        assert_eq!(path, expected.path);
    }
}

#[tokio::test]
pub async fn test_実効cwd_祖先の欠落と循環と別木と不正定義はcorruptになる() {
    for invalid in [
        "missing",
        "cycle",
        "other-tree",
        "definition",
        "missing-definition",
    ] {
        // Given
        let fixture = Fixture::new(false).await;
        let row = fixture
            .backend
            .run_indexed(|connection| {
                Ok(
                    releashd::test_support::integration::persistence::first_row_of_tree(
                        connection, TREE,
                    )
                    .unwrap()
                    .unwrap(),
                )
            })
            .await
            .unwrap();
        let mut root =
            releashd::test_support::integration::workflow::read_tree_context(&row.detail)
                .unwrap()
                .unwrap();
        let mut root_meta =
            releashd::test_support::integration::workflow::node_meta_from_row(&row).unwrap();
        let mut child = fixture.child;
        match invalid {
            "missing" => child.parent_id = Some(id("missing")),
            "cycle" => child.parent_id = Some(child.node_execution_id.clone()),
            "other-tree" => root_meta.tree_id = "another".into(),
            "missing-definition" => root.definition["entry"] = serde_json::json!("missing"),
            "definition" => {
                root.definition["nodes"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|node| node["id"] == fixture.root_definition.as_str())
                    .unwrap()["worktree"] = serde_json::json!(123)
            }
            _ => unreachable!(),
        }
        // When / Then
        assert!(matches!(
            execution_worktree_path(&fixture.backend, child, root_meta, root).await,
            Err(WorktreeContextReadError::Corrupt(_))
        ));
    }
}

#[tokio::test]
pub async fn test_実効cwd_祖先sql読み取り障害はinternalへ伝わる() {
    // Given
    let fixture = Fixture::new(false).await;
    let row = fixture
        .backend
        .run_indexed(|connection| {
            Ok(
                releashd::test_support::integration::persistence::first_row_of_tree(
                    connection, TREE,
                )
                .unwrap()
                .unwrap(),
            )
        })
        .await
        .unwrap();
    let root = releashd::test_support::integration::workflow::read_tree_context(&row.detail)
        .unwrap()
        .unwrap();
    let root_meta =
        releashd::test_support::integration::workflow::node_meta_from_row(&row).unwrap();
    let mut child = fixture.child;
    child.parent_id = Some(id("ancestor"));
    rusqlite::Connection::open(fixture.directory.path().join("local-event-store.sqlite3"))
        .unwrap()
        .execute("DROP TABLE node_events", [])
        .unwrap();
    // When
    let error = execution_worktree_path(&fixture.backend, child, root_meta, root)
        .await
        .unwrap_err();
    // Then
    assert!(matches!(
        error,
        WorktreeContextReadError::Read(
            releashd::test_support::integration::platform::LocalEventQueryError::Internal { .. }
        )
    ));
}

#[tokio::test]
pub async fn test_workspace解決_通常pathではstoreを構築せず隔離pathだけ保存事実を読む() {
    // Given
    use releashd::test_support::integration::workspace::WorkspaceWorktreePathQuery;
    let fixture = Fixture::new(true).await;
    let query = StoredWorkspaceWorktreePathQuery::new(
        fixture.directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    );
    let isolated = IsolatedWorktree::for_attempt(
        "/repo",
        &fixture.child.node_execution_id,
        fixture.child.attempt,
    );
    // When / Then
    assert_eq!(
        query.workspace_worktree_path(&isolated.path).await.unwrap(),
        ROOT
    );
    let missing_store = fixture.directory.path().join("missing");
    let query = StoredWorkspaceWorktreePathQuery::new(
        missing_store.clone(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    );
    assert_eq!(query.workspace_worktree_path(ROOT).await.unwrap(), ROOT);
    assert!(!missing_store.exists());
    assert!(query.workspace_worktree_path(&isolated.path).await.is_err());
    assert_eq!(
        workspace_worktree_path_with(ROOT, || panic!("ordinary paths must not construct a store"))
            .await
            .unwrap(),
        ROOT
    );
}

async fn workspace_worktree_path(
    backend: &FactLogReadBackend,
    path: &str,
) -> Result<String, releashd::test_support::integration::workflow::WorkflowError> {
    workspace_worktree_path_with(path, || Ok(backend.clone())).await
}

#[tokio::test]
pub async fn test_実効cwd_rootのretryで初回rootとidが変わってもworkspaceを継承する() {
    // Given
    let fixture = Fixture::new(false).await;
    let row = fixture
        .backend
        .run_indexed(|connection| {
            Ok(
                releashd::test_support::integration::persistence::first_row_of_tree(
                    connection, TREE,
                )
                .unwrap()
                .unwrap(),
            )
        })
        .await
        .unwrap();
    let mut root = releashd::test_support::integration::workflow::read_tree_context(&row.detail)
        .unwrap()
        .unwrap();
    root.definition["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == fixture.root_definition.as_str())
        .unwrap()["worktree"] = serde_json::Value::Null;
    let mut root_meta =
        releashd::test_support::integration::workflow::node_meta_from_row(&row).unwrap();
    root_meta.kind = NodeKindName::Session;
    let current = NodeFactMeta {
        node_execution_id: id("retried-root"),
        attempt: 2,
        ..root_meta.clone()
    };
    // When
    let path = execution_worktree_path(&fixture.backend, current, root_meta, root)
        .await
        .unwrap();
    // Then
    assert_eq!(path, ROOT);
}

#[tokio::test]
pub async fn test_workspace所在地読取_実経路で失敗分類を保持する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    use releashd::test_support::integration::transport::classified_error;
    // Given
    let fixture = Fixture::new(false).await;
    let isolated = IsolatedWorktree::for_attempt("/repo", &id(TREE), 1);
    for (failure, expected) in ReadFailure::cases() {
        fixture.store.fail_next_read(failure);
        // When
        let error = workspace_worktree_path(&fixture.backend, &isolated.path)
            .await
            .unwrap_err();
        // Then
        assert_eq!(classified_error(error).code, expected);
    }
}

#[tokio::test]
pub async fn test_workspace所在地読取_保存されたrootの破損をdata_lossとして返す() {
    // Given
    let fixture = Fixture::new(false).await;
    let isolated = IsolatedWorktree::for_attempt("/repo", &id(TREE), 1);
    rusqlite::Connection::open(fixture.directory.path().join("local-event-store.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE node_events SET detail = '{' WHERE parent_id IS NULL",
            [],
        )
        .unwrap();
    // When
    let error = workspace_worktree_path(&fixture.backend, &isolated.path)
        .await
        .unwrap_err();
    // Then
    assert_eq!(
        releashd::test_support::integration::transport::classified_error(error).code,
        connectrpc::ErrorCode::DataLoss
    );
}
