use super::*;
use wire::command_request::Command as C;
use wire::command_result::Command as R;

const BEFORE_DEFINITION_IDS: &str = "00000000-0000-4000-8000-000000000007";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000001";
const DELETE_UNKNOWN: &str = "00000000-0000-4000-8000-000000000006";
const SHAPE: &str = "00000000-0000-4000-8000-000000000002";
const DEFINITION: &str = "00000000-0000-4000-8000-000000000003";
const UNOWNED: &str = "00000000-0000-4000-8000-000000000004";
const STATE: &str = "00000000-0000-4000-8000-000000000005";

async fn begin(socket: &mut Socket, path: &str, name: &str) -> String {
    let R::StartWorkflow(result) = request(
        socket,
        "start",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some(name.into()),
            worktree_path: Some(path.into()),
            ..Default::default()
        }),
    )
    .await
    else {
        panic!("workflow start")
    };
    result.value.unwrap()
}

async fn archive(socket: &mut Socket, path: &str, id: &str) {
    request(
        socket,
        "archive",
        C::ArchiveWorkspaceWorkflowExecution(wire::ArchiveWorkspaceWorkflowExecutionRequest {
            worktree_path: Some(path.into()),
            execution_id: Some(id.into()),
        }),
    )
    .await;
}

async fn create_worktree(socket: &mut Socket, repo: &str) -> String {
    let R::CreateWorktrees(result) = request(
        socket,
        "create",
        C::CreateWorktrees(wire::CreateWorktreesRequest {
            repo_path: repo.into(),
            branches: vec!["acceptance".into()],
            ..Default::default()
        }),
    )
    .await
    else {
        panic!("worktree creation")
    };
    result.items.into_iter().next().unwrap()
}

fn second_node(value: &wire::WorkspaceListSnapshot, path: &str, execution: &str) -> bool {
    let Some(nodes) = find_worktree(value, path)
        .and_then(|tree| tree.snapshot.as_ref())
        .and_then(|s| s.nodes.as_ref())
    else {
        return false;
    };
    nodes.items.iter().any(|item| {
        let Some(wire::workspace_tree_item::Variant::Sequence(sequence)) = &item.variant else {
            return false;
        };
        sequence
            .children
            .iter()
            .flat_map(|c| &c.items)
            .any(|child| {
                let Some(wire::workspace_tree_item::Variant::Node(node)) = &child.variant else {
                    return false;
                };
                node.execution_id.as_deref() == Some(execution)
                    && node.node_name.as_deref() == Some("second")
                    && node.node_execution_id.is_some()
            })
    })
}

fn has_node(tree: &wire::WorkspaceWorktreeList, id: &str) -> bool {
    tree.snapshot.iter().flat_map(|s| &s.nodes).flat_map(|n| &n.items).any(|item|
        matches!(&item.variant, Some(wire::workspace_tree_item::Variant::Node(n)) if n.id.as_deref() == Some(id)))
}

#[tokio::test(flavor = "multi_thread")]
async fn test_読めない実行木と同じworktreeで一覧と詳細と開始とアーカイブと削除が使える() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let repo = root.join("repo");
    let repository = git2::Repository::init(&repo).unwrap();
    let signature = git2::Signature::now("Acceptance", "acceptance@example.test").unwrap();
    let tree = repository.index().unwrap().write_tree().unwrap();
    repository
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            "initial",
            &repository.find_tree(tree).unwrap(),
            &[],
        )
        .unwrap();
    let repo = repo.to_str().unwrap();
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    request(
        &mut socket,
        "repository",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(repo.into()),
        }),
    )
    .await;
    let path = create_worktree(&mut socket, repo).await;
    let workflows = if cfg!(target_os = "macos") {
        "Library/Application Support/releash/workflows"
    } else {
        "config/releash/workflows"
    };
    std::fs::write(root.join(workflows).join("unreadable-acceptance.yml"), "name: unreadable-acceptance\ndescription: acceptance\nnodes:\n  main:\n    command: printf done\n    completion:\n      require: approval\n").unwrap();
    let archived = begin(&mut socket, &path, "unreadable-acceptance").await;
    archive(&mut socket, &path, &archived).await;
    let healthy = begin(&mut socket, &path, "unreadable-acceptance").await;
    let mut states = subscribe_workspaces(&socket).await;
    expect_workspace(&mut states, "approval", |v| {
        find_worktree(v, &path).is_some_and(|t| {
            t.executions
                .iter()
                .any(|e| e.id == healthy && e.status == "attention")
        })
    })
    .await;
    std::fs::write(root.join(workflows).join("recovery.yml"), "name: recovery\ndescription: recovery\nnodes:\n  main:\n    sequence:\n      children: [first, second]\n  first:\n    command: printf first\n  second:\n    command: printf second\n    completion:\n      require: approval\n").unwrap();
    let recovery = begin(&mut socket, repo, "recovery").await;
    expect_workspace(&mut states, "second node before interruption", |v| {
        second_node(v, repo, &recovery)
    })
    .await;
    quit(&mut daemon, &mut socket).await;
    let db = rusqlite::Connection::open(root.join("local-event-store.sqlite3")).unwrap();
    let old_start = serde_json::json!({"root": {
        "repositoryRoot": repo, "workspaceIdentity": path, "worktreePath": path,
        "request": "", "workflowName": "before-ids", "launchedAs": "workflow",
        "definition": {"name": "before-ids", "description": "legacy", "entry": "main",
                       "nodes": {"main": {"command": "printf ok"}}}
    }});
    db.execute(
        "INSERT INTO node_events (tree_id, seq, node_execution_id, node_name, kind, attempt, event_type, detail, timestamp)
         VALUES (?1, 1, ?1, 'main', 'command', 1, 'started', ?2, 1)",
        [BEFORE_DEFINITION_IDS, &old_start.to_string()],
    ).unwrap();
    for id in [UNKNOWN, DELETE_UNKNOWN, SHAPE, DEFINITION, UNOWNED, STATE] {
        assert_eq!(db.execute("INSERT INTO node_events SELECT ?2,seq,?2,NULL,node_name,kind,attempt,event_type,session_id,detail,timestamp FROM node_events WHERE tree_id=?1 AND seq=1", [&healthy[..],id]).unwrap(),1);
    }
    db.execute("INSERT INTO node_events SELECT ?2,seq,?2,parent_id,node_name,kind,attempt,event_type,session_id,detail,timestamp FROM node_events WHERE tree_id=?1 AND seq>1",[healthy.as_str(),UNKNOWN]).unwrap();
    db.execute(
        "UPDATE node_events SET detail=json_set(detail,'$.root.definition',0) WHERE tree_id=?1",
        [DEFINITION],
    )
    .unwrap();
    db.execute(
        "UPDATE node_events SET detail='{}' WHERE tree_id=?1",
        [UNOWNED],
    )
    .unwrap();
    for (id, kind, detail) in [
        (UNKNOWN, "abort_requested", "{}"),
        (DELETE_UNKNOWN, "future_fact", "{}"),
        (SHAPE, "session_attached", "[]"),
    ] {
        db.execute("INSERT INTO node_events SELECT tree_id,(SELECT max(seq)+1 FROM node_events WHERE tree_id=?1),node_execution_id,parent_id,node_name,kind,attempt,?2,NULL,?3,timestamp FROM node_events WHERE tree_id=?1 AND seq=1",[id,kind,detail]).unwrap();
    }
    let missing_definition = uuid::Uuid::new_v4().to_string();
    db.execute(
        "INSERT INTO node_events SELECT tree_id,2,'absent-child',node_execution_id,'missing',kind,attempt,'started',NULL,json_object('definitionId',?2),timestamp FROM node_events WHERE tree_id=?1 AND seq=1",
        [STATE, &missing_definition],
    )
    .unwrap();
    assert!(db.execute("DELETE FROM node_events WHERE tree_id=?1 AND seq >= (SELECT min(seq) FROM node_events WHERE tree_id=?1 AND node_name='second' AND event_type='started')",[&recovery]).unwrap()>0);
    drop(db);
    // When
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    let mut states = subscribe_workspaces(&socket).await;
    // Then: recovery advances the second node and both kinds of execution are visible.
    let snapshot = expect_workspace(&mut states, "readable and unreadable rows", |v| {
        find_worktree(v, &path).is_some_and(|t| has_node(t, &healthy))
            && second_node(v, repo, &recovery)
    })
    .await;
    let tree = worktree_state(&snapshot, &path);
    assert!(tree
        .executions
        .iter()
        .any(|e| e.id == healthy && e.status == "attention"));
    assert!(tree
        .unreadable_executions
        .iter()
        .any(|row| row.execution_id == BEFORE_DEFINITION_IDS));
    let attention = wire::workspace_status_classification::Value::Attention as i32;
    assert!(tree
        .snapshot
        .iter()
        .flat_map(|s| &s.nodes)
        .flat_map(|n| &n.items)
        .any(|item| {
            let Some(wire::workspace_tree_item::Variant::Node(node)) = &item.variant else {
                return false;
            };
            node.id.as_ref() == Some(&healthy)
                && node.status.and_then(|s| s.value) == Some(attention)
        }));
    for (id, cause, fact) in [
        (
            UNKNOWN,
            wire::UnreadableCause::UnknownFactType,
            Some("abort_requested"),
        ),
        (
            SHAPE,
            wire::UnreadableCause::FactShapeMismatch,
            Some("session_attached"),
        ),
        (
            DEFINITION,
            wire::UnreadableCause::DefinitionUnreadable,
            Some("started"),
        ),
        (STATE, wire::UnreadableCause::StateUnderivable, None),
    ] {
        let rows: Vec<_> = tree
            .unreadable_executions
            .iter()
            .filter(|r| r.execution_id == id)
            .collect();
        assert_eq!(rows.len(), 1, "{id}");
        assert_eq!(
            (rows[0].cause(), rows[0].fact_type.as_deref()),
            (cause, fact)
        );
    }
    for repo in &snapshot.repositories.unwrap().items {
        for t in &repo.worktrees.as_ref().unwrap().items {
            assert!(!t
                .unreadable_executions
                .iter()
                .any(|r| r.execution_id == UNOWNED));
            assert!(!t.executions.iter().any(|r| r.id == UNOWNED));
        }
    }
    // When: open the menu with readable and unreadable executions present.
    let wire::state_payload::Value::ExecutionOverview(menu) =
        read_state(&socket, "execution-overview").await
    else {
        panic!("menu")
    };
    // Then
    let mut actual = menu
        .executions
        .iter()
        .map(|entry| (entry.worktree_path.as_str(), entry.name.as_str()))
        .collect::<Vec<_>>();
    let mut expected = [(path.as_str(), "unreadable-acceptance"), (repo, "recovery")];
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    assert!(menu.failures.is_empty(), "{:?}", menu.failures);
    // When: display the workflow definitions.
    let wire::state_payload::Value::Workflows(definitions) = read_state(&socket, "workflows").await
    else {
        panic!("definitions")
    };
    // Then
    assert!(definitions
        .items
        .iter()
        .any(|w| w.name.as_deref() == Some("unreadable-acceptance")));
    // When: open the readable node.
    let mut detail =
        subscribe_state(&socket, "node-detail", vec![path.clone(), healthy.clone()]).await;
    // Then
    expect_state(&mut detail,"healthy detail",|v| matches!(v,wire::state_payload::Value::NodeDetail(d) if d.value.as_ref().and_then(|n| n.id.as_ref())==Some(&healthy))).await;
    // When: open History.
    let mut history = subscribe_state(&socket, "archived-history", vec![path.clone()]).await;
    // Then
    expect_state(&mut history,"archived execution",|v| matches!(v,wire::state_payload::Value::ArchivedHistory(h) if h.items.iter().any(|r| matches!(&r.variant,Some(wire::archived_history_item::Variant::Workflow(w)) if w.execution_id.as_ref()==Some(&archived))))).await;
    // Then: the diagnostic identifies the execution and explains its missing ownership.
    let log = std::fs::read_to_string(root.join("logs/releash.log")).unwrap();
    let diagnostic = format!("execution tree {UNOWNED} is unreadable: ownership unreadable");
    assert!(
        log.lines().any(|line| line.contains(&diagnostic)),
        "missing diagnostic: {diagnostic}"
    );
    // Given: copy the recovered execution and remove the injected unknown fact so its status can be read.
    let probe = tempfile::tempdir().unwrap();
    let (mut seed, discovery) = start(probe.path());
    let (mut seed_socket, _) = connect(&discovery).await;
    request(
        &mut seed_socket,
        "repository",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(repo.into()),
        }),
    )
    .await;
    quit(&mut seed, &mut seed_socket).await;
    let db = rusqlite::Connection::open(probe.path().join("local-event-store.sqlite3")).unwrap();
    db.execute(
        "ATTACH DATABASE ?1 AS recovered",
        [root.join("local-event-store.sqlite3").to_str().unwrap()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO main.node_events SELECT * FROM recovered.node_events WHERE tree_id=?1",
        [UNKNOWN],
    )
    .unwrap();
    assert_eq!(
        db.execute(
            "DELETE FROM node_events WHERE tree_id=?1 AND event_type='abort_requested'",
            [UNKNOWN]
        )
        .unwrap(),
        1
    );
    drop(db);
    // When: read the recovered execution through the API.
    let (mut probe_daemon, discovery) = start(probe.path());
    let (mut probe_socket, _) = connect(&discovery).await;
    let mut execution =
        subscribe_state(&probe_socket, "workflow-execution", vec![UNKNOWN.into()]).await;
    // Then
    expect_state(
        &mut execution,
        "startup did not abort the execution",
        |value| {
            matches!(value, wire::state_payload::Value::WorkflowExecution(view)
            if view.value.as_ref().and_then(|e| e.status).and_then(|status| status.value)
                == Some(wire::execution_status_view::Value::Running as i32))
        },
    )
    .await;
    quit(&mut probe_daemon, &mut probe_socket).await;
    // Given: the readable workflow has been archived and the unreadable workflows remain.
    archive(&mut socket, &path, &healthy).await;
    // When: start a workflow in that worktree.
    let new_id = begin(&mut socket, &path, "unreadable-acceptance").await;
    // Then
    expect_workspace(&mut states, "started workflow", |v| {
        find_worktree(v, &path).is_some_and(|t| has_node(t, &new_id))
    })
    .await;
    // When: archive the unreadable execution.
    archive(&mut socket, &path, UNKNOWN).await;
    // Then
    expect_workspace(&mut states, "archived unreadable row", |v| {
        find_worktree(v, &path).is_some_and(|t| {
            has_node(t, &new_id)
                && t.unreadable_executions
                    .iter()
                    .any(|r| r.execution_id == DELETE_UNKNOWN)
                && !t
                    .unreadable_executions
                    .iter()
                    .any(|r| r.execution_id == UNKNOWN)
        })
    })
    .await;
    // When: remove the worktree while another unreadable execution remains.
    request(
        &mut socket,
        "remove",
        C::RemoveWorktree(wire::RemoveWorktreeRequest {
            repo_path: Some(repo.into()),
            worktree_path: Some(path.clone()),
            force: Some(true),
        }),
    )
    .await;
    // Then
    expect_workspace(&mut states, "removed worktree", |v| {
        find_worktree(v, &path).is_none()
    })
    .await;
    // When: recreate the removed worktree.
    let recreated = create_worktree(&mut socket, repo).await;
    // Then
    assert_eq!(recreated, path);
    expect_workspace(&mut states, "recreated worktree", |v| {
        find_worktree(v, &path)
            .is_some_and(|t| t.snapshot.is_some() && t.unreadable_executions.is_empty())
    })
    .await;
    // Given: the recreated worktree has a file Thread and an unreadable execution.
    std::fs::write(Path::new(&path).join("old.txt"), "old").unwrap();
    let R::CreateReviewThread(thread) = request(
        &mut socket,
        "file thread",
        C::CreateReviewThread(wire::CreateReviewThreadRequest {
            worktree_name: Some(path.clone()),
            file_path: Some("old.txt".into()),
            content: Some("before GC".into()),
            ..Default::default()
        }),
    )
    .await
    else {
        panic!("file thread creation")
    };
    let thread_id = thread.id.unwrap();
    let layout = vec![path.clone(), path.clone()];
    let wire::state_payload::Value::WorkspaceState(before) = expect_state(
        &mut subscribe_state(&socket, "workspace-state", layout.clone()).await,
        "layout before GC",
        |v| matches!(v, wire::state_payload::Value::WorkspaceState(_)),
    )
    .await
    else {
        unreachable!()
    };
    request(
        &mut socket,
        "terminal tab",
        C::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
            worktree_name: Some(path.clone()),
            state: Some(wire::WorkspaceStateDto {
                version: Some(1),
                etag: Some(
                    before
                        .value
                        .and_then(|state| state.etag)
                        .unwrap_or_else(|| "0".into()),
                ),
                pane_layout: Some(wire::PaneLayout {
                    node: Some(wire::pane_layout::Node::Pane(wire::Pane {
                        id: "pane".into(),
                        tabs: vec![wire::PaneTab {
                            id: "terminal-before-gc".into(),
                            kind: wire::PaneTabKind::Terminal as i32,
                            ..Default::default()
                        }],
                        active_tab: Some("terminal-before-gc".into()),
                    })),
                }),
                ..Default::default()
            }),
        }),
    )
    .await;
    expect_state(
        &mut subscribe_state(&socket, "workspace-state", layout.clone()).await,
        "terminal tab saved",
        |v| {
            matches!(v, wire::state_payload::Value::WorkspaceState(state) if matches!(
                state.value.as_ref().and_then(|state| state.pane_layout.as_ref()).and_then(|layout| layout.node.as_ref()),
                Some(wire::pane_layout::Node::Pane(pane)) if pane.tabs.iter().any(|tab| tab.id == "terminal-before-gc")
            ))
        },
    )
    .await;
    let gc_tree = begin(&mut socket, &path, "unreadable-acceptance").await;
    quit(&mut daemon, &mut socket).await;
    let db = rusqlite::Connection::open(root.join("local-event-store.sqlite3")).unwrap();
    db.execute("INSERT INTO node_events SELECT tree_id,1+(SELECT max(seq) FROM node_events WHERE tree_id=?1),node_execution_id,parent_id,node_name,kind,attempt,'future_fact',NULL,'{}',timestamp FROM node_events WHERE tree_id=?1 AND seq=1",[&gc_tree]).unwrap();
    drop(db);
    assert!(Command::new("git")
        .args(["-C", repo, "worktree", "remove", "--force", &path])
        .status()
        .unwrap()
        .success());
    // Workspace cleanup precedes the filesystem sweep in execute_startup_gc.
    let cache = root.join("lsp/typescript");
    std::fs::create_dir_all(&cache).unwrap();
    let entry = cache.join("cache.bin");
    std::fs::write(&entry, b"expired").unwrap();
    let expired = filetime::FileTime::from_unix_time(1, 0);
    filetime::set_file_mtime(&entry, expired).unwrap();
    filetime::set_file_mtime(&cache, expired).unwrap();
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if !cache.try_exists().unwrap() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("startup GC finished");
    // When
    assert_eq!(create_worktree(&mut socket, repo).await, path);
    let mut states = subscribe_workspaces(&socket).await;
    // Then
    expect_workspace(&mut states, "GC archived unreadable execution", |v| {
        find_worktree(v, &path).is_some_and(|t| {
            t.snapshot.is_some()
                && !t
                    .unreadable_executions
                    .iter()
                    .any(|r| r.execution_id == gc_tree)
        })
    })
    .await;
    let mut threads = subscribe_state(
        &socket,
        "review-worktree-threads",
        vec![path.clone(), format!("thread={thread_id}")],
    )
    .await;
    expect_state(&mut threads,"file Thread removed",|v| matches!(v,wire::state_payload::Value::ReviewThreads(list) if !list.items.iter().any(|r|r.id.as_ref()==Some(&thread_id)))).await;
    expect_state(
        &mut subscribe_state(&socket, "workspace-state", layout).await,
        "terminal tab removed",
        |v| {
            let wire::state_payload::Value::WorkspaceState(state) = v else {
                return false;
            };
            let Some(wire::pane_layout::Node::Pane(pane)) = state
                .value
                .as_ref()
                .and_then(|state| state.pane_layout.as_ref())
                .and_then(|layout| layout.node.as_ref())
            else {
                return state.value.is_none();
            };
            !pane.tabs.iter().any(|tab| tab.id == "terminal-before-gc")
        },
    )
    .await;
    quit(&mut daemon, &mut socket).await;
}
