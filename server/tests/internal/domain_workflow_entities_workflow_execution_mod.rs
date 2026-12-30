use releashd::test_support::integration::fixtures::fixtures_domain_workflow_entities_workflow_execution_mod_execution_id_of as execution_id_of;
use releashd::test_support::integration::fixtures::fixtures_domain_workflow_entities_workflow_execution_mod_id_source as id_source;
use releashd::test_support::integration::fixtures::fixtures_domain_workflow_entities_workflow_execution_mod_started_names as started_names;
use releashd::test_support::integration::workflow as wf;
use releashd::test_support::integration::workflow::workflow_execution_ExecutionTree as ExecutionTree;
use releashd::test_support::integration::workflow::ExecutionAdvanceDecision;
use releashd::test_support::integration::workflow::ExecutionTreeRestore;
use releashd::test_support::integration::workflow::NodeCompletionSignal;
use releashd::test_support::integration::workflow::NodeExecutionStatus as RuntimeNodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::TransitionOutcome;
use releashd::test_support::integration::workflow::WorkflowDefinitionContent;

fn start_tasks() -> (
    ExecutionTree,
    impl FnMut() -> wf::NodeExecutionId,
    Vec<wf::NodeStart>,
) {
    // Given
    let source_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../workflows/examples/full-cycle-development.yml");
    let source = std::fs::read_to_string(source_path).unwrap();
    let workflow: WorkflowDefinitionContent =
        releashd::test_support::integration::workflow::parse_workflow_yaml(&source).unwrap();
    let definition = workflow.load(&mut wf::new_definition_id).unwrap();
    let mut restored = ExecutionTreeRestore::started(
        "00000000-0000-4000-8000-000000000001".into(),
        definition.clone(),
    );
    restored.repository_root = Some("/repo".into());
    restored.worktree_path = "/repo".into();
    let mut execution = ExecutionTree::restore_runtime(restored);
    let node_id = |value: &str| wf::NodeExecutionId::new(value.into()).unwrap();
    for (id, name, kind, parent, timestamp) in [
        ("main", "main", NodeKindName::Sequence, None, 1.0),
        (
            "implementation",
            "implementation",
            NodeKindName::Sequence,
            Some("main"),
            2.0,
        ),
        (
            "create-detailed-design",
            "create_detailed_design",
            NodeKindName::Session,
            Some("implementation"),
            3.0,
        ),
    ] {
        let meta = wf::NodeFactMeta {
            tree_id: execution.id.clone(),
            node_execution_id: node_id(id),
            node_name: name.into(),
            kind,
            attempt: 1,
            parent_id: parent.map(node_id),
        };
        let started = wf::StartedFact {
            definition_id: definition.ids_by_display_name(name)[0].clone(),
            inheritance: Default::default(),
            parent: parent.map(|id| wf::ExecutionParentRef::sequence_child(node_id(id))),
            root: None,
        };
        wf::replay_start_for_test(&mut execution, &meta, &started, timestamp).unwrap();
    }

    let tasks = serde_json::json!({
        "tasks": [
            {
                "task_id": "task-1",
                "requirements": [],
                "depends_on": [],
                "parallel": true,
                "files": [],
                "outputs": [],
                "verify": []
            },
            {
                "task_id": "task-2",
                "requirements": [],
                "depends_on": [],
                "parallel": true,
                "files": [],
                "outputs": [],
                "verify": []
            }
        ]
    });
    assert_eq!(
        execution.record_pending_result(
            &releashd::test_support::integration::workflow::NodeExecutionId::new(
                "create-detailed-design".into()
            )
            .unwrap(),
            Some("created two tasks".to_string()),
            Some(releashd::test_support::integration::workflow::workflow_value_from_json(tasks)),
            Some("implement-tasks".to_string()),
            None,
            4.0,
        ),
        TransitionOutcome::Applied
    );

    let mut new_id = id_source();
    // When
    let applied = settle_session_leaf(&mut execution, "create-detailed-design", &mut new_id, 5.0);
    assert_eq!(
        {
            let mut names = started_names(&applied.facts);
            names.sort();
            names
        },
        [
            "implement_all",
            "implement_and_verify#0",
            "implement_and_verify#1"
        ]
    );
    let Some(ExecutionAdvanceDecision::StartNodes(scopes)) = applied.advance else {
        panic!("canonical example must start one implementation leaf per task");
    };
    assert_eq!(scopes.len(), 2);
    assert_ne!(
        execution.execution_worktree_path(scopes[0].node_execution_id()),
        execution.execution_worktree_path(scopes[1].node_execution_id())
    );

    let mut implement_leaves = scopes
        .iter()
        .map(|scope| {
            let prepared = execution
                .start_prepared_composite(
                    scope.node_execution_id(),
                    &mut new_id,
                    &mut wf::new_definition_id,
                    5.0,
                )
                .unwrap();
            let ExecutionAdvanceDecision::StartNodes(mut starts) = prepared.decision else {
                panic!("implementation must start")
            };
            assert_eq!(starts.len(), 1);
            starts.remove(0)
        })
        .collect::<Vec<_>>();
    implement_leaves.sort_by_key(|leaf| leaf.node_name().to_owned());
    (execution, new_id, implement_leaves)
}

#[test]
pub fn test_正本サンプル_検証結果を同じ会話へ渡し実装を3回で打ち切る() {
    // Given
    let (mut execution, mut new_id, implementations) = start_tasks();
    let mut work = implementations[0].node_execution_id().clone();
    let session = work.to_string();
    execution
        .attach_prepared_session(
            &wf::prepared_for_node(&execution, &work, session.clone()),
            6.0,
        )
        .unwrap();

    for round in 1..=3 {
        // When
        let timestamp = 6.0 + f64::from(round) * 3.0;
        let check = submit_implementation(&mut execution, &work, 0, &mut new_id, timestamp);
        let verify = check.node_execution_id();
        let reason = format!("revise-{round}");
        assert_eq!(
            execution.record_pending_result(
                verify,
                None,
                Some(wf::workflow_value_from_json(
                    serde_json::json!({"task_id":"task-1","complete":false,"reason":reason})
                )),
                Some("implement-task-check-result".into()),
                None,
                timestamp + 1.0
            ),
            TransitionOutcome::Applied
        );
        let checked = settle_session_leaf(
            &mut execution,
            verify.as_str(),
            &mut new_id,
            timestamp + 1.0,
        );
        // Then
        let Some(ExecutionAdvanceDecision::StartNodes(next)) = checked.advance else {
            panic!("expected next step")
        };
        assert_eq!(next.len(), 1);
        if round == 3 {
            assert_eq!(next[0].node_name(), "task_done#0");
            break;
        }
        assert_eq!(next[0].node_name(), "implement_task#0");
        work = next[0].node_execution_id().clone();
        let leaf = execution.leaf_start_for(&work).unwrap();
        let Some(wf::LeafLaunch::InheritedSession(candidate)) =
            execution.leaf_launch(&leaf).unwrap()
        else {
            panic!("expected inherited session")
        };
        let wf::InheritedSessionStart::Decided(wf::InheritedSessionLaunch::Continue(call)) =
            execution
                .inherited_session_start(candidate, wf::NodeProcessPresence::Live)
                .unwrap()
        else {
            panic!("expected continuation")
        };
        assert_eq!(call.session_id(), session);
        assert!(
            call.instruction().contains(&reason),
            "{}",
            call.instruction()
        );
        execution
            .attach_inherited_session(&work, timestamp + 2.0)
            .unwrap()
            .unwrap();
    }
}

#[test]
pub fn test_正本サンプル_fanout内の隔離sequenceが実装と検証の成果をmergeへ渡す() {
    // Given
    let (mut execution, mut new_id, implement_leaves) = start_tasks();
    // When
    let mut verify_leaves = Vec::new();
    for (index, leaf) in implement_leaves.iter().enumerate() {
        let id = leaf.node_execution_id();
        let timestamp = 6.0 + index as f64;
        execution
            .attach_prepared_session(
                &wf::prepared_for_node(&execution, id, id.to_string()),
                timestamp,
            )
            .unwrap();
        verify_leaves.push(submit_implementation(
            &mut execution,
            id,
            index,
            &mut new_id,
            timestamp,
        ));
    }

    let mut final_started = Vec::new();
    for (index, leaf) in verify_leaves.iter().enumerate() {
        assert_eq!(
            execution.record_pending_result(
                leaf.node_execution_id(),
                Some("verified".to_string()),
                Some(
                    releashd::test_support::integration::workflow::workflow_value_from_json(
                        serde_json::json!({
                            "task_id": format!("task-{}", index + 1),
                            "complete": true,
                            "reason": "ok"
                        })
                    )
                ),
                Some("implement-task-check-result".to_string()),
                None,
                8.0 + index as f64,
            ),
            TransitionOutcome::Applied
        );
        let applied = settle_session_leaf(
            &mut execution,
            leaf.node_execution_id().as_str(),
            &mut new_id,
            10.0 + index as f64,
        );
        let Some(ExecutionAdvanceDecision::StartNodes(done)) = applied.advance else {
            panic!("task completion must start")
        };
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].node_name(), format!("task_done#{index}"));
        let completed = execution
            .apply_command_output(
                done[0].node_execution_id(),
                "done".into(),
                wf::workflow_value_from_json(serde_json::json!({"ok":true})),
                None,
                &mut new_id,
                &mut wf::new_definition_id,
                12.0 + index as f64,
            )
            .unwrap();
        final_started.extend(started_names(&completed.facts));
    }

    // Then
    assert_eq!(final_started, ["merge_implementations"]);
    let worktrees = ["implement_and_verify#0", "implement_and_verify#1"].map(|name| {
        execution
            .node_executions
            .iter()
            .find(|node| node.node_name == name)
            .unwrap()
            .inheritance
            .own_worktree()
            .unwrap()
    });
    let expected_results = serde_json::json!({
        "implement_and_verify": {
            "0": {"task_done":{"ok":true},"implement_task":{"task_id": "task-1", "summary": "implemented"}, "verify_task": {"task_id": "task-1", "complete": true, "reason": "ok"}, "worktree": {"branch": worktrees[0].branch, "path": worktrees[0].path}},
            "1": {"task_done":{"ok":true},"implement_task":{"task_id": "task-2", "summary": "implemented"}, "verify_task": {"task_id": "task-2", "complete": true, "reason": "ok"}, "worktree": {"branch": worktrees[1].branch, "path": worktrees[1].path}}
        }
    });
    let merge_id = execution_id_of(&execution, "merge_implementations");
    let merge = execution.leaf_start_for(&merge_id).unwrap();
    let Some(wf::LeafLaunch::Session(candidate)) = execution.leaf_launch(&merge).unwrap() else {
        panic!("merge session")
    };
    let launch = wf::instruction_for(&execution)
        .session_leaf_launch(&candidate)
        .unwrap();
    let results = launch
        .initial_instruction()
        .split_once("## input: results")
        .unwrap()
        .1
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(results).unwrap(),
        expected_results
    );
    assert_eq!(
        execution
            .node_executions()
            .iter()
            .filter(|node| matches!(
                node.node_name.as_str(),
                "implement_task#0" | "implement_task#1"
            ))
            .map(|node| node.status)
            .collect::<Vec<_>>(),
        [
            RuntimeNodeExecutionStatus::Completed,
            RuntimeNodeExecutionStatus::Completed,
        ]
    );
    assert_eq!(
        execution
            .node_executions()
            .iter()
            .find(|node| node.node_name == "implement_all")
            .expect("canonical fanout must have started")
            .status,
        RuntimeNodeExecutionStatus::Completed
    );
}

fn submit_implementation(
    execution: &mut ExecutionTree,
    id: &wf::NodeExecutionId,
    index: usize,
    new_id: &mut dyn FnMut() -> wf::NodeExecutionId,
    timestamp: f64,
) -> wf::NodeStart {
    let node = execution.node_execution(id).unwrap();
    let output = wf::SubmittedOutput::validate(
        execution.workflow_definition().unwrap(),
        &node.definition_id,
        "implement-task-result".into(),
        wf::workflow_value_from_json(
            serde_json::json!({"task_id": format!("task-{}", index + 1), "summary": "implemented"}),
        ),
        &[],
    )
    .unwrap();
    let submitted = execution
        .accept_submission(
            id,
            node.node_name.clone(),
            node.attempt,
            execution.connected_session(id).map(str::to_owned),
            Some(output),
            new_id,
            &mut wf::new_definition_id,
            timestamp,
        )
        .unwrap()
        .unwrap();
    let session_id = execution.connected_session(id).unwrap().to_owned();
    let stopped = execution
        .record_provider_stop(
            id,
            releashd::test_support::integration::sessions::conversation_after_stop(&session_id),
            new_id,
            &mut wf::new_definition_id,
            timestamp,
        )
        .unwrap();
    let Some(ExecutionAdvanceDecision::StartNodes(mut leaves)) =
        submitted.advance.or(stopped.advance)
    else {
        panic!("expected verification");
    };
    assert_eq!(
        leaves
            .iter()
            .map(|leaf| leaf.node_name())
            .collect::<Vec<_>>(),
        [format!("verify_task#{index}")]
    );
    leaves.remove(0)
}

fn settle_session_leaf(
    execution: &mut ExecutionTree,
    node_execution_id: &str,
    new_id: &mut dyn FnMut() -> wf::NodeExecutionId,
    timestamp: f64,
) -> wf::ProviderStopAccepted {
    let node = wf::NodeExecutionId::new(node_execution_id.into()).unwrap();
    execution
        .attach_prepared_session(
            &wf::prepared_for_node(&execution, &node, node_execution_id.into()),
            timestamp,
        )
        .unwrap();
    assert_eq!(
        execution.record_node_completion_signal(&node, NodeCompletionSignal::Submit, timestamp),
        TransitionOutcome::Applied
    );
    let stopped = execution
        .record_provider_stop(
            &node,
            releashd::test_support::integration::sessions::conversation_after_stop(
                node_execution_id,
            ),
            new_id,
            &mut wf::new_definition_id,
            timestamp,
        )
        .unwrap();
    assert_eq!(stopped.node_signal, TransitionOutcome::Applied);
    stopped
}
