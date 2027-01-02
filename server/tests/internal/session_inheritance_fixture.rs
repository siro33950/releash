use releashd::test_support::integration::{
    persistence::{LocalEventStore, LocalEventStoreConfig},
    platform::RetryLimiter,
    workflow::{
        append_single_fact, new_definition_id, parse_workflow_yaml, ConversationInheritance,
        ExecutionParentRef, ExecutionTreeLaunch, IsolatedWorktree, NodeExecutionId, NodeFact,
        NodeFactMeta, NodeKindName, SessionAttachedFact, SessionInheritedFact, StartedFact,
        StopReceivedFact, SubmitReceivedFact, TreeRootFact,
    },
};
use std::sync::Arc;

pub const TREE: &str = "00000000-0000-4000-8000-000000001916";

pub struct SessionInheritance {
    pub store: Arc<LocalEventStore>,
    pub first: NodeFactMeta,
    pub next: NodeFactMeta,
    pub started: NodeFact,
    pub inherited: NodeFact,
}

pub async fn connected_session(
    directory: &tempfile::TempDir,
    repository_root: &str,
    worktree_path: &str,
    yaml: &str,
    isolated: Option<IsolatedWorktree>,
) -> SessionInheritance {
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().join("sessions"),
        Arc::new(RetryLimiter::new()),
    ))
    .unwrap();
    let definition = parse_workflow_yaml(yaml)
        .unwrap()
        .load(&mut new_definition_id)
        .unwrap();
    let mut root = NodeFactMeta {
        tree_id: TREE.into(),
        node_execution_id: NodeExecutionId::new(TREE.into()).unwrap(),
        parent_id: None,
        node_name: "main".into(),
        kind: NodeKindName::Sequence,
        attempt: 1,
    };
    let first = NodeFactMeta {
        tree_id: TREE.into(),
        node_execution_id: NodeExecutionId::new("child".into()).unwrap(),
        parent_id: Some(root.node_execution_id.clone()),
        node_name: "impl".into(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    let parent = if isolated.is_some() { "stage" } else { "main" };
    let parent_id = definition.ids_by_display_name(parent)[0].clone();
    let isolated_session = definition
        .node(&parent_id)
        .unwrap()
        .sequence()
        .unwrap()
        .children[0]
        .placement
        .options
        .isolated;
    let dedicated = |meta: &NodeFactMeta| {
        isolated_session.then(|| {
            IsolatedWorktree::for_attempt(repository_root, &meta.node_execution_id, meta.attempt)
        })
    };
    let child = StartedFact {
        definition_id: definition.ids_by_display_name("impl")[0].clone(),
        parent: Some(ExecutionParentRef::sequence_child(
            root.node_execution_id.clone(),
        )),
        inheritance: ConversationInheritance::Fresh {
            worktree: dedicated(&first),
        },
        root: None,
    };
    let mut start = NodeFact::Started(StartedFact {
        definition_id: definition.entry().clone(),
        parent: None,
        inheritance: Default::default(),
        root: Some(Box::new(TreeRootFact {
            repository_root: Some(repository_root.into()),
            workspace_identity: worktree_path.into(),
            worktree_path: worktree_path.into(),
            request: "test".into(),
            workflow_name: "workflow".into(),
            launched_as: ExecutionTreeLaunch::Workflow,
            definition: Some(definition),
        })),
    });
    let attached = NodeFact::SessionAttached(SessionAttachedFact {
        session_id: "agent".into(),
        provider_session_id: None,
        transcript_ref: None,
        initial_instruction_admitted: true,
    });
    if let Some(worktree) = isolated {
        let outer = NodeFactMeta {
            node_execution_id: NodeExecutionId::new("outer".into()).unwrap(),
            ..root.clone()
        };
        append_single_fact(&store, &outer, &start, 1).await.unwrap();
        root.node_name = parent.into();
        root.parent_id = Some(outer.node_execution_id.clone());
        start = NodeFact::Started(StartedFact {
            definition_id: parent_id,
            root: None,
            parent: Some(ExecutionParentRef::sequence_child(outer.node_execution_id)),
            inheritance: ConversationInheritance::Never {
                worktree: Some(worktree),
            },
        });
    }
    append_single_fact(&store, &root, &start, 1).await.unwrap();
    append_single_fact(&store, &first, &NodeFact::Started(child.clone()), 2)
        .await
        .unwrap();
    append_single_fact(&store, &first, &attached, 3)
        .await
        .unwrap();
    let next = NodeFactMeta {
        node_execution_id: NodeExecutionId::new("next".into()).unwrap(),
        attempt: 2,
        ..first.clone()
    };
    let source = first.node_execution_id.clone();
    let started = NodeFact::Started(StartedFact {
        inheritance: ConversationInheritance::Successor {
            source: source.clone(),
            worktree: dedicated(&next),
        },
        ..child
    });
    let inherited = NodeFact::SessionInherited(SessionInheritedFact {
        session_id: "agent".into(),
        source,
    });
    SessionInheritance {
        store,
        first,
        next,
        started,
        inherited,
    }
}

pub async fn completed_session(
    directory: &tempfile::TempDir,
    repository_root: &str,
    worktree_path: &str,
) -> SessionInheritance {
    let fixture = connected_session(
        directory,
        repository_root,
        worktree_path,
        "name: workflow
description: test
nodes:
  main:
    sequence:
      children:
      - impl:
          lifetime: singleton
          loop_guard: {max_iterations: 2, on_exhausted: end}
          next: impl
      - end: {next: exit}
  end:
    command: {run: 'true'}
  impl:
    session:
      provider: codex
",
        None,
    )
    .await;
    for fact in [
        NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
        NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: Default::default(),
            result_summary: None,
            token_usage: None,
        }),
    ] {
        append_single_fact(&fixture.store, &fixture.first, &fact, 4)
            .await
            .unwrap();
    }
    fixture
}
