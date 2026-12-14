use crate::usecase_workflow_execution_progress_test_helpers::*;
use releashd::test_support::integration::providers::ProviderExecutionTreeStopTransaction;
use releashd::test_support::integration::workflow::current_timestamp;
use releashd::test_support::integration::workflow::NodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeStart;
use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workflow::{self, NodeExecutionId};
use std::collections::BTreeMap;

use releashd::test_support::integration::workflow::workflow_execution_ExecutionTree as DomainExecutionTree;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::RuntimeNodeExecution;
use releashd::test_support::integration::workflow::SubmitOutputArtifact;
use releashd::test_support::integration::workflow::SubmitOutputCommand;
use releashd::test_support::integration::workflow::WorkflowRuntimeUsecase;
use std::sync::atomic::Ordering;

async fn submit(control: &WorkflowRuntimeUsecase, id: &NodeExecutionId, value: serde_json::Value) {
    control
        .submit_output(SubmitOutputCommand {
            node_execution_id: id.to_string(),
            artifact: Some(SubmitOutputArtifact {
                contract: "result".into(),
                value: workflow::workflow_value_from_json(value),
            }),
        })
        .await
        .unwrap();
}

async fn stop(
    fixture: &Fixture,
    control: &WorkflowRuntimeUsecase,
    tree: &str,
    node: &RuntimeNodeExecution,
) {
    let recorded = control
        .commit_provider_stop(
            releashd::test_support::integration::providers::ProviderExecutionTreeStopCommand {
                agent_session_id: fixture
                    .host
                    .progress
                    .test_load_execution(tree)
                    .await
                    .unwrap()
                    .connected_session(&node.id)
                    .unwrap()
                    .to_owned(),
                tree_id: tree.into(),
                node_execution_id: node.id.to_string(),
                binding_id: "binding".into(),
            },
            Vec::new(),
        )
        .await
        .unwrap();
    recorded.await.unwrap();
}

fn definition(child_worktree: &str) -> String {
    format!("  main: {{worktree: isolated, artifact: result, session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}, completion: {{delegate: {{child: check, when: child.passed, max_iterations: 2}}}}}}\n  check: {{{child_worktree}artifact: result, session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}\nschemas:\n  result: {{type: object, properties: {{passed: {{type: boolean}}}}, required: [passed]}}")
}

#[tokio::test]
pub async fn test_delegate_child実行中の親再開とchild再開をまたいで継続先と再生が一致する() {
    // Given
    for lost_worktree in [false, true] {
        let (fixture, root) = Fixture::with_repository();
        let tree = fixture
            .start_at(
                &definition(if lost_worktree {
                    "worktree: isolated, "
                } else {
                    ""
                }),
                &root,
            )
            .await;
        let control = fixture.host.runtime.clone();
        let original_parent = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions[0]
            .clone();
        submit(
            &control,
            &original_parent.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        stop(&fixture, &control, &tree, &original_parent).await;
        let child_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let child = child_tree.node_executions.last().unwrap().clone();
        let child_session = child_tree.connected_session(&child.id).map(str::to_owned);
        let child_path = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .execution_worktree_path(&child.id)
            .unwrap()
            .to_string();
        let mut parent = original_parent.clone();
        for _ in 0..2 {
            let parent_session = fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .connected_session(&parent.id)
                .map(str::to_owned);
            fixture
                .sessions
                .live_sessions
                .lock()
                .unwrap()
                .remove(parent_session.as_ref().unwrap());
            if lost_worktree {
                std::fs::remove_dir_all(&parent.inheritance.own_worktree().unwrap().path).unwrap();
            } else {
                fixture
                    .sessions
                    .conversation_missing
                    .store(true, Ordering::SeqCst);
            }
            control
                .resume_session(
                    releashd::test_support::integration::workflow::ResumeSessionCommand {
                        execution_id: tree.clone(),
                        session_id: parent_session.clone().unwrap(),
                    },
                )
                .await
                .unwrap();
            parent = fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .node_executions
                .last()
                .unwrap()
                .clone();
        }
        // When / Then
        assert_eq!(parent.attempt, 3);
        assert_eq!(
            fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .execution_worktree_path(&child.id),
            Some(child_path.as_str())
        );
        let child = if lost_worktree {
            child
        } else {
            fixture
                .sessions
                .live_sessions
                .lock()
                .unwrap()
                .remove(child_session.as_ref().unwrap());
            fixture
                .sessions
                .conversation_missing
                .store(true, Ordering::SeqCst);
            control
                .resume_session(
                    releashd::test_support::integration::workflow::ResumeSessionCommand {
                        execution_id: tree.clone(),
                        session_id: child_session.clone().unwrap(),
                    },
                )
                .await
                .unwrap();
            fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .node_executions
                .last()
                .unwrap()
                .clone()
        };
        fixture
            .sessions
            .conversation_missing
            .store(false, Ordering::SeqCst);
        submit(&control, &child.id, serde_json::json!({"passed": false})).await;
        stop(&fixture, &control, &tree, &child).await;
        let live = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .clone();
        assert_eq!(
            live.node_execution(&child.id).unwrap().status,
            NodeExecutionStatus::Completed
        );
        assert_eq!(child.parent.as_ref().unwrap().parent_id, original_parent.id);
        assert!(live.pending_delegate_injections().is_empty());
        {
            let deliveries = fixture.sessions.continuations.lock().unwrap();
            assert_eq!(deliveries.len(), 1);
            assert_eq!(
                Some(deliveries[0].0.as_str()),
                live.connected_session(&parent.id)
            );
            let delivered: serde_json::Value =
                serde_json::from_str(deliveries[0].1.split_once("\n\n").unwrap().1).unwrap();
            assert_eq!(
                delivered["worktree"]["path"],
                parent.inheritance.own_worktree().unwrap().path
            );
        }
        let folded = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            ),
            &tree,
        )
        .await
        .unwrap()
        .unwrap();
        for id in [&original_parent.id, &parent.id, &child.id] {
            let actual = folded.aggregate.node_execution(id).unwrap();
            let expected = live.node_execution(id).unwrap();
            assert_eq!(actual.status, expected.status);
            assert_eq!(actual.artifact, expected.artifact);
            assert_eq!(actual.completion_signals, expected.completion_signals);
        }
        assert!(folded.aggregate.pending_delegate_injections().is_empty());
    }
}

#[tokio::test]
pub async fn test_submit受付_child起動の恒久失敗で再試行せず応答する() {
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    stop(&fixture, &control, &tree, &parent).await;
    fixture
        .sessions
        .preparation_fails
        .store(true, Ordering::SeqCst);
    let before = tokio::time::Instant::now();
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    assert!(before.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .len(),
        2
    );
    assert!(!fixture.host.progress.test_has_startup_retries().await);
    fixture.wait_startup_retries().await;
    let live = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .clone();
    assert_eq!(
        live.node_executions
            .iter()
            .filter(|node| node.node_name == "check")
            .count(),
        1
    );
}

#[tokio::test]
pub async fn test_delegate_注入を永続化して同じsessionへ戻しchildのworktreeを親から継承する() {
    for isolated in [false, true] {
        // Given
        let fixture = Fixture::new(0);
        let tree = fixture
            .start(&definition(if isolated {
                "worktree: isolated, "
            } else {
                ""
            }))
            .await;
        let control = fixture.host.runtime.clone();
        let parent_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let parent = parent_tree.node_executions[0].clone();
        let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
        for round in 1..=2 {
            // When
            submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
            let child = fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .node_executions
                .last()
                .unwrap()
                .clone();
            assert_eq!(child.node_name, "check");
            assert_eq!(child.attempt, round);
            stop(&fixture, &control, &tree, &parent).await;
            submit(&control, &child.id, serde_json::json!({"passed": false})).await;
            stop(&fixture, &control, &tree, &child).await;
            // Then
            let injected = {
                let continuations = fixture.sessions.continuations.lock().unwrap();
                assert_eq!(continuations.len(), round as usize);
                assert_eq!(
                    continuations.last().unwrap().0,
                    parent_session.as_ref().unwrap().as_str()
                );
                let injected: serde_json::Value = serde_json::from_str(
                    continuations
                        .last()
                        .unwrap()
                        .1
                        .split_once("\n\n")
                        .unwrap()
                        .1,
                )
                .unwrap();
                assert_eq!(injected["child"]["passed"], false);
                injected
            };
            let execution = fixture
                .host
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap();
            let execution = &execution;
            let current_parent = execution.node_execution(&parent.id).unwrap();
            assert_eq!(current_parent.attempt, 1);
            assert_eq!(
                execution
                    .connected_session(&current_parent.id)
                    .map(str::to_owned),
                parent_session
            );
            assert_eq!(current_parent.status, NodeExecutionStatus::Running);
            assert!(execution.pending_delegate_injections().is_empty());
            let parent_path = execution.execution_worktree_path(&parent.id).unwrap();
            let child_path = execution.execution_worktree_path(&child.id).unwrap();
            if isolated {
                assert_ne!(child_path, parent_path);
                let worktree = execution
                    .node_execution(&child.id)
                    .unwrap()
                    .inheritance
                    .own_worktree()
                    .unwrap();
                let expected =
                    serde_json::json!({"branch": worktree.branch, "path": worktree.path});
                assert_eq!(injected["child"]["worktree"], expected);
                assert_eq!(
                    workflow::workflow_value_to_json(current_parent.artifact.as_ref().unwrap())
                        ["child"]["worktree"],
                    expected
                );
                assert_eq!(worktree.path, child_path);
                assert!(worktree.branch.ends_with(&format!("-a{round}")));
            } else {
                assert_eq!(child_path, parent_path);
            }
        }
        {
            let calls = fixture.worktrees.calls.lock().unwrap();
            assert_eq!(calls.len(), if isolated { 3 } else { 1 });
            assert!(calls
                .iter()
                .skip(1)
                .all(|(from, _)| from == &parent.inheritance.own_worktree().unwrap().path));
        }
        submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
        stop(&fixture, &control, &tree, &parent).await;
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_)))
                .count(),
            2
        );
        let folded = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            ),
            &tree,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            folded.aggregate.node_execution(&parent.id).unwrap().status,
            NodeExecutionStatus::Completed
        );
        assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 3);
    }
}

#[tokio::test]
pub async fn test_delegate_結果注入の失敗は親をrunningに保ち注入済み事実を残さない() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    stop(&fixture, &control, &tree, &parent).await;
    submit(&control, &child.id, serde_json::json!({"passed": false})).await;
    fixture
        .sessions
        .continuation_fails
        .store(true, Ordering::SeqCst);
    // When
    stop(&fixture, &control, &tree, &child).await;
    // Then
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert!(!records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_))));
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    let failed = folded.aggregate.node_execution(&parent.id).unwrap();
    assert_eq!(failed.status, NodeExecutionStatus::Running);
    assert!(!folded.aggregate.can_retry_node(
        failed,
        releashd::test_support::integration::workflow::NodeProcessPresence::ConfirmedAbsent
    ));
}

#[tokio::test]
pub async fn test_delegate_再起動後のresumeは完了childを再実行せず未注入結果だけを送る() {
    for injected_before in [false, true] {
        // Given
        let fixture = Fixture::new(0);
        let tree = fixture.start(&definition("")).await;
        let initial_control = fixture.host.runtime.clone();
        let parent_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let parent = parent_tree.node_executions[0].clone();
        let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
        submit(
            &initial_control,
            &parent.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        let child = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .last()
            .unwrap()
            .clone();
        stop(&fixture, &initial_control, &tree, &parent).await;
        submit(
            &initial_control,
            &child.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        if injected_before {
            stop(&fixture, &initial_control, &tree, &child).await;
            fixture.sessions.live_sessions.lock().unwrap().clear();
        } else {
            append_recorded_fact(
                &fixture.store,
                &tree,
                &child.id,
                NodeFact::StopReceived(workflow::StopReceivedFact {
                    result_summary: None,
                    token_usage: None,
                }),
            )
            .await
            .unwrap();
        }
        fixture.sessions.live_sessions.lock().unwrap().clear();
        let restored = fixture.restarted_host();
        reconcile_startup(&restored, &fixture.app).await.unwrap();
        // When
        restored
            .progress
            .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
            .await
            .unwrap();
        // Then
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_)))
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| record.meta.node_name == "check"
                    && matches!(record.fact, NodeFact::Started(_)))
                .count(),
            1
        );
        {
            let continuations = fixture.sessions.continuations.lock().unwrap();
            assert_eq!(
                continuations
                    .iter()
                    .filter(|(_, instruction)| instruction.contains("\"child\""))
                    .count(),
                1
            );
            assert!(continuations
                .iter()
                .all(|(session, _)| Some(session) == parent_session.as_ref()));
        }
        assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 2);
        submit(
            &restored.runtime.clone(),
            &parent.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        assert_eq!(
            restored
                .progress
                .test_load_execution(&tree)
                .await
                .unwrap()
                .node_executions
                .last()
                .unwrap()
                .attempt,
            2
        );
    }
}

#[tokio::test]
pub async fn test_delegate_送信成功後の注入済み事実保存失敗からresumeしても再送しない() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let initial_control = fixture.host.runtime.clone();
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree.node_executions[0].clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    submit(
        &initial_control,
        &parent.id,
        serde_json::json!({"passed": false}),
    )
    .await;
    stop(&fixture, &initial_control, &tree, &parent).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    submit(
        &initial_control,
        &child.id,
        serde_json::json!({"passed": false}),
    )
    .await;
    append_recorded_fact(
        &fixture.store,
        &tree,
        &child.id,
        NodeFact::StopReceived(workflow::StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    )
    .await
    .unwrap();
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    let injection = folded
        .aggregate
        .pending_delegate_injection(&parent.id)
        .unwrap();
    let connection =
        rusqlite::Connection::open(fixture._directory.path().join("local-event-store.sqlite3"))
            .unwrap();
    connection.execute_batch("CREATE TRIGGER fail_delegate_injected BEFORE INSERT ON node_events WHEN NEW.event_type = 'delegate_result_injected' BEGIN SELECT RAISE(ABORT, 'injected delegate fact failure'); END;").unwrap();
    fixture
        .host
        .progress
        .test_inject_delegate(
            &tree,
            &injection,
            releashd::test_support::integration::workflow::DelegateInjectionOrigin::Automatic,
        )
        .await
        .unwrap();
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert!(!records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_))));
    connection
        .execute_batch("DROP TRIGGER fail_delegate_injected;")
        .unwrap();
    fixture.sessions.live_sessions.lock().unwrap().clear();
    let restored = fixture.restarted_host();
    reconcile_startup(&restored, &fixture.app).await.unwrap();

    // When
    restored
        .progress
        .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
        .await
        .unwrap();

    // Then
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|record| record.meta.node_name == "check"
                && matches!(record.fact, NodeFact::Started(_)))
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_)))
            .count(),
        1
    );
    let executions = restored.progress.test_load_execution(&tree).await.unwrap();
    let execution = &executions;
    let resumed_parent = execution.node_execution(&parent.id).unwrap();
    assert_eq!(resumed_parent.status, NodeExecutionStatus::Running);
    assert_eq!(
        execution
            .connected_session(&resumed_parent.id)
            .map(str::to_owned),
        parent_session
    );
    assert_eq!(resumed_parent.attempt, parent.attempt);
    assert!(execution.pending_delegate_injections().is_empty());
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
}

#[tokio::test]
pub async fn test_delegate_共有worktreeでもresume時のprovider復元失敗は親のattemptを維持する() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture
        .start(&definition("").replace("worktree: isolated, ", ""))
        .await;
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree.node_executions[0].clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    fixture.sessions.live_sessions.lock().unwrap().clear();
    fixture
        .sessions
        .recovery_fails
        .store(true, Ordering::SeqCst);
    // When
    let result = fixture
        .host
        .progress
        .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
        .await;
    // Then
    assert!(result.is_err());
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    let failed = folded.aggregate.node_execution(&parent.id).unwrap();
    assert_eq!(failed.status, NodeExecutionStatus::Running);
    assert!(!folded.aggregate.can_retry_node(
        failed,
        releashd::test_support::integration::workflow::NodeProcessPresence::ConfirmedAbsent
    ));
    assert!(fixture.sessions.continuations.lock().unwrap().is_empty());
    assert_eq!(failed.attempt, parent.attempt);
}

#[tokio::test]
pub async fn test_delegate_完了信号が先に届いてもartifact提出まで完了せず提出でchildを始める() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    // When
    control
        .submit_output(SubmitOutputCommand {
            node_execution_id: parent.id.to_string(),
            artifact: None,
        })
        .await
        .unwrap();
    stop(&fixture, &control, &tree, &parent).await;
    // Then
    {
        let executions = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        assert_eq!(executions.node_executions.len(), 1);
        assert_eq!(
            executions.node_execution(&parent.id).unwrap().status,
            NodeExecutionStatus::Running
        );
    }
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    assert_eq!(
        fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .last()
            .unwrap()
            .node_name,
        "check"
    );
}

#[tokio::test]
pub async fn test_delegate_sequenceとfanoutのchildを提出から起動して統合mapを注入し述語で完了する()
{
    for kind in ["sequence", "fanout"] {
        // Given
        let fixture = Fixture::new(0);
        let nodes = format!("  main: {{artifact: result, session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}, completion: {{delegate: {{child: checks, when: child.judge.passed, max_iterations: 2}}}}}}\n  checks: {{{kind}: {{children: [judge]}}}}\n  judge: {{artifact: result, session: {{provider: codex, facets: {{instruction: policy-confirmation}}}}}}\nschemas:\n  result: {{type: object, properties: {{passed: {{type: boolean}}}}, required: [passed]}}");
        let diagnosis = releashd::test_support::integration::workflow::diagnose_workflow_source(
            &format!("name: composite-delegate\ndescription: test\nnodes:\n{nodes}"),
            None,
        );
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{:?}",
            diagnosis.diagnostics
        );
        let tree = fixture.start(&nodes).await;
        let control = fixture.host.runtime.clone();
        let parent_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let parent = parent_tree.node_executions[0].clone();
        let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
        for (round, passed) in [(1, false), (2, true)] {
            // When
            submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
            stop(&fixture, &control, &tree, &parent).await;
            let (composite, judge) = {
                let executions = fixture
                    .host
                    .progress
                    .test_load_execution(&tree)
                    .await
                    .unwrap();
                let execution = &executions;
                (
                    execution
                        .node_executions
                        .iter()
                        .rev()
                        .find(|n| n.node_name == "checks")
                        .unwrap()
                        .clone(),
                    execution.node_executions.last().unwrap().clone(),
                )
            };
            assert_eq!(composite.attempt, round);
            assert_eq!(
                composite.parent,
                Some(releashd::test_support::integration::workflow::ExecutionParentRef::delegate_child(parent.id.clone()))
            );
            assert_eq!(judge.node_name, "judge");
            assert_eq!(judge.parent.as_ref().unwrap().parent_id, composite.id);
            assert!(fixture
                .sessions
                .activated
                .lock()
                .unwrap()
                .contains(&judge.id.to_string()));
            submit(&control, &judge.id, serde_json::json!({"passed": passed})).await;
            stop(&fixture, &control, &tree, &judge).await;
            // Then
            let folded = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                &tree,
            )
            .await
            .unwrap()
            .unwrap();
            let current = folded.aggregate.node_execution(&parent.id).unwrap();
            assert_eq!(
                workflow::workflow_value_to_json(current.artifact.as_ref().unwrap())["child"],
                serde_json::json!({"judge": {"passed": passed}})
            );
            assert_eq!(
                folded
                    .aggregate
                    .connected_session(&current.id)
                    .map(str::to_owned),
                parent_session
            );
            assert_eq!(current.attempt, 1);
            assert_eq!(
                current.status,
                if passed {
                    NodeExecutionStatus::Completed
                } else {
                    NodeExecutionStatus::Running
                }
            );
            let continuations = fixture.sessions.continuations.lock().unwrap();
            assert_eq!(continuations.len(), 1);
            let injected: serde_json::Value =
                serde_json::from_str(continuations[0].1.split_once("\n\n").unwrap().1).unwrap();
            assert_eq!(
                injected["child"],
                serde_json::json!({"judge": {"passed": false}})
            );
        }
    }
}

#[tokio::test]
pub async fn test_delegate_未完了childを持つ再起動resumeは既存childだけを再開し親を待機させる() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let initial_control = fixture.host.runtime.clone();
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree.node_executions[0].clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    submit(
        &initial_control,
        &parent.id,
        serde_json::json!({"passed": false}),
    )
    .await;
    stop(&fixture, &initial_control, &tree, &parent).await;
    let child_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let child = child_tree.node_executions.last().unwrap().clone();
    let child_session = child_tree.connected_session(&child.id).map(str::to_owned);
    fixture.sessions.live_sessions.lock().unwrap().clear();
    fixture.sessions.live_sessions.lock().unwrap().clear();
    let restored = fixture.restarted_host();
    reconcile_startup(&restored, &fixture.app).await.unwrap();
    // When
    restored
        .progress
        .test_resume_session_process(&tree, &child.id, child_session.as_deref().unwrap())
        .await
        .unwrap();
    // Then
    {
        let executions = restored.progress.test_load_execution(&tree).await.unwrap();
        let execution = &executions;
        assert_eq!(execution.node_executions.len(), 2);
        assert!(execution.delegate_waits_for_child(&parent.id));
        assert_eq!(
            execution.connected_session(&parent.id).map(str::to_owned),
            parent_session
        );
        assert_eq!(
            execution.node_execution(&child.id).unwrap().status,
            NodeExecutionStatus::Running
        );
        assert_eq!(execution.node_execution(&child.id).unwrap().attempt, 1);
    }
    assert!(fixture.sessions.continuations.lock().unwrap().is_empty());
    assert!(fixture
        .sessions
        .recovered
        .lock()
        .unwrap()
        .contains(&child.id.to_string()));
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 2);
    let resumed_control = restored.runtime.clone();
    submit(
        &resumed_control,
        &child.id,
        serde_json::json!({"passed": false}),
    )
    .await;
    stop(&fixture, &resumed_control, &tree, &child).await;
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|r| r.meta.node_name == "check" && matches!(r.fact, NodeFact::Started(_)))
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| matches!(r.fact, NodeFact::DelegateResultInjected(_)))
            .count(),
        1
    );
}

#[tokio::test]
pub async fn test_delegate_同じpendingを並行注入しても送信とcommitは一度になる() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &parent).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    submit(&control, &child.id, serde_json::json!({"passed": false})).await;
    append_recorded_fact(
        &fixture.store,
        &tree,
        &child.id,
        NodeFact::StopReceived(workflow::StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    )
    .await
    .unwrap();
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    let injection = folded
        .aggregate
        .pending_delegate_injection(&parent.id)
        .unwrap();
    fixture
        .sessions
        .block_continuation
        .store(true, Ordering::SeqCst);
    // When
    let first = fixture.host.progress.test_inject_delegate(
        &tree,
        &injection,
        releashd::test_support::integration::workflow::DelegateInjectionOrigin::Automatic,
    );
    let second = async {
        fixture.sessions.continuation_entered.notified().await;
        let second = fixture.host.progress.test_inject_delegate(
            &tree,
            &injection,
            releashd::test_support::integration::workflow::DelegateInjectionOrigin::Automatic,
        );
        tokio::pin!(second);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(25), &mut second)
                .await
                .is_err()
        );
        assert_eq!(fixture.sessions.recovered.lock().unwrap().len(), 1);
        fixture
            .sessions
            .block_continuation
            .store(false, Ordering::SeqCst);
        fixture.sessions.continuation_release.notify_one();
        second.await
    };
    let (first, second) = tokio::join!(first, second);
    // Then
    first.unwrap();
    second.unwrap();
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|r| matches!(r.fact, NodeFact::DelegateResultInjected(_)))
            .count(),
        1
    );
}

#[tokio::test]
pub async fn test_delegate_隔離合成子の準備中に空のchildが完了したら準備後に注入する() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start("  main: {artifact: result, session: {provider: codex, facets: {instruction: policy-confirmation}}, completion: {delegate: {child: checks, when: passed, max_iterations: 1}}}\n  checks: {worktree: isolated, fanout: {items: [], children: [{judge: {inputs: {item: items}}}]}}\n  judge: {input: [item], artifact: result, session: {provider: codex, facets: {instruction: policy-confirmation}}}\nschemas:\n  result: {type: object, properties: {passed: {type: boolean}}, required: [passed]}").await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    stop(&fixture, &control, &tree, &parent).await;
    // When
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    // Then
    let executions = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let execution = &executions;
    assert_eq!(execution.node_executions.len(), 2);
    assert_eq!(
        execution.node_executions[1].status,
        NodeExecutionStatus::Completed
    );
    assert_eq!(
        execution.node_executions[0].status,
        NodeExecutionStatus::Running
    );
    assert!(execution.pending_delegate_injections().is_empty());
    let instructions = fixture.sessions.continuations.lock().unwrap();
    assert_eq!(instructions.len(), 1);
    let value: serde_json::Value =
        serde_json::from_str(instructions[0].1.split_once("\n\n").unwrap().1).unwrap();
    assert!(value["child"]["worktree"].is_object());
    assert!(value["child"].get("judge").is_none());
    assert_eq!(fixture.sessions.prepared.lock().unwrap().len(), 1);
}

#[tokio::test]
pub async fn test_delegate_child待ち中の再submitは状態拒否となり保存済み成果を保持する() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    let before =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    // When
    let error = control
        .submit_output(SubmitOutputCommand {
            node_execution_id: parent.id.to_string(),
            artifact: Some(SubmitOutputArtifact {
                contract: "result".into(),
                value: workflow::workflow_value_from_json(serde_json::json!({"passed": true})),
            }),
        })
        .await
        .unwrap_err();
    // Then
    assert_eq!(
        error.to_string(),
        format!(
            "invalid_state: node execution '{}' cannot accept Artifact in its current state",
            parent.id
        )
    );
    assert_eq!(
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap(),
        before
    );
    let executions = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let execution = &executions;
    assert_eq!(
        execution.node_execution(&parent.id).unwrap().status,
        NodeExecutionStatus::Running
    );
    assert_eq!(
        workflow::workflow_value_to_json(
            execution
                .node_execution(&parent.id)
                .unwrap()
                .artifact
                .as_ref()
                .unwrap()
        )["passed"],
        false
    );
    assert!(execution.delegate_waits_for_child(&parent.id));
}

#[tokio::test]
pub async fn test_delegate_childの新attemptへのresumeは親を待機させ注入と次の発火を再生と一致させる(
) {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("worktree: isolated, ")).await;
    let control = fixture.host.runtime.clone();
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree.node_executions[0].clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &parent).await;
    let first_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let first = first_tree.node_executions.last().unwrap().clone();
    let first_session = first_tree.connected_session(&first.id).map(str::to_owned);
    fixture
        .host
        .progress
        .test_settle_runtime_failure_for_node(
            &tree,
            &first.id,
            &WorkflowError::AgentSessionRejected("child provider failed".into()),
        )
        .await
        .unwrap();
    fixture.sessions.live_sessions.lock().unwrap().clear();
    // When
    control
        .resume_session(
            releashd::test_support::integration::workflow::ResumeSessionCommand {
                execution_id: tree.clone(),
                session_id: first_session.clone().unwrap(),
            },
        )
        .await
        .unwrap();
    let retry = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    // Then
    assert_eq!(retry.attempt, 2);
    assert_ne!(retry.id, first.id);
    for child in [&first, &retry] {
        assert_eq!(
            child.parent,
            Some(
                releashd::test_support::integration::workflow::ExecutionParentRef::delegate_child(
                    parent.id.clone()
                )
            )
        );
    }
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(folded.aggregate.delegate_waits_for_child(&parent.id));
    assert_eq!(
        folded.aggregate.node_execution(&parent.id).unwrap().status,
        NodeExecutionStatus::Running
    );
    assert_eq!(
        folded.aggregate.node_execution(&retry.id).unwrap().status,
        NodeExecutionStatus::Running
    );
    // When
    submit(&control, &retry.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &retry).await;
    // Then
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert!(records
        .iter()
        .any(|record| record.fact == NodeFact::DelegateResultInjected(retry.id.clone())));
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
    assert_eq!(
        fixture.sessions.continuations.lock().unwrap()[0].0,
        parent_session.clone().unwrap()
    );
    // When: Retry は delegate の発火上限を消費しない
    let mut replayed = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap()
    .aggregate;
    let output = workflow::SubmittedOutput::validate(
        replayed.workflow.as_ref().unwrap(),
        &parent.definition_id,
        "result".into(),
        workflow::workflow_value_from_json(serde_json::json!({"passed": false})),
        &[],
    )
    .unwrap();
    let advance = replayed
        .accept_submission(
            &parent.id,
            parent.node_name.clone(),
            parent.attempt,
            parent_session.clone(),
            Some(output),
            &mut || NodeExecutionId::new("next-child".into()).unwrap(),
            &mut workflow::new_definition_id,
            current_timestamp(),
        )
        .unwrap()
        .unwrap();
    assert!(matches!(
        advance.advance,
        Some(
            releashd::test_support::integration::workflow::ExecutionAdvanceDecision::StartNodes(_)
        )
    ));
    assert_eq!(
        replayed
            .node_execution(&NodeExecutionId::new("next-child".into()).unwrap())
            .unwrap()
            .attempt,
        3
    );
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    let second = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    // Then
    assert_eq!(second.attempt, 3);
    assert_ne!(second.id, retry.id);
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    let executions = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let live = &executions;
    assert!(live.delegate_waits_for_child(&parent.id));
    assert!(folded.aggregate.delegate_waits_for_child(&parent.id));
    assert_replayed_nodes(live, &folded.aggregate);
    drop(executions);
    // When
    stop(&fixture, &control, &tree, &parent).await;
    submit(&control, &second.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &second).await;
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &parent).await;
    // Then
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .is_active());
    assert_eq!(
        folded.aggregate.node_execution(&parent.id).unwrap().status,
        NodeExecutionStatus::Completed
    );
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 2);
}

#[tokio::test]
pub async fn test_delegate_artifactを省略したisolated_session_childのworktree成果を注入する() {
    // Given
    let fixture = Fixture::new(0);
    let nodes = definition("worktree: isolated, ")
        .replace("when: child.passed", "when: passed")
        .replace(
            "check: {worktree: isolated, artifact: result,",
            "check: {worktree: isolated,",
        );
    let tree = fixture.start(&nodes).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &parent).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    // When
    control
        .submit_output(SubmitOutputCommand {
            node_execution_id: child.id.to_string(),
            artifact: None,
        })
        .await
        .unwrap();
    stop(&fixture, &control, &tree, &child).await;
    // Then
    let worktree = child.inheritance.own_worktree().unwrap();
    let expected =
        serde_json::json!({"worktree": {"branch": worktree.branch, "path": worktree.path}});
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &tree,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        workflow::workflow_value_to_json(
            folded
                .aggregate
                .node_execution(&parent.id)
                .unwrap()
                .artifact
                .as_ref()
                .unwrap()
        )["child"],
        expected
    );
    let continuations = fixture.sessions.continuations.lock().unwrap();
    assert_eq!(continuations.len(), 1);
    let injected: serde_json::Value =
        serde_json::from_str(continuations[0].1.split_once("\n\n").unwrap().1).unwrap();
    assert_eq!(injected["child"], expected);
}

#[tokio::test]
pub async fn test_delegate_非空inputsを保存した実行は再起動resume後も最新の供給元を解決する() {
    // Given
    let fixture = Fixture::new(0);
    let source = r#"
name: bindings
description: test
nodes:
  main:
    sequence:
      children:
        - worker: {inputs: {spec: request}}
  worker:
    input: [spec]
    session: {provider: codex, facets: {instruction: policy-confirmation}}
    artifact: result
    completion:
      delegate:
        child: check
        inputs: {spec: spec, task: worker.task, previous: worker.child.passed, requested: request}
        when: child.passed
        max_iterations: 2
  check:
    input: [spec, task, previous, requested]
    session: {provider: codex, facets: {instruction: policy-confirmation}}
    artifact: result
schemas:
  result: {type: object, properties: {passed: {type: boolean}, task: {type: string}}, required: [passed, task]}
"#;
    let definition: WorkflowDefinitionContent =
        releashd::test_support::integration::workflow::parse_workflow_yaml(source).unwrap();
    let tree = fixture
        .host
        .start(
            definition.clone(),
            "/repo-worktrees/development".into(),
            Some("specification".into()),
        )
        .await
        .unwrap();
    let initial_control = fixture.host.runtime.clone();
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree
        .node_executions
        .iter()
        .find(|node| node.node_name == "worker")
        .unwrap()
        .clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    submit(
        &initial_control,
        &parent.id,
        serde_json::json!({"passed": false, "task": "first"}),
    )
    .await;
    stop(&fixture, &initial_control, &tree, &parent).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    submit(
        &initial_control,
        &child.id,
        serde_json::json!({"passed": false, "task": "reviewed"}),
    )
    .await;
    append_recorded_fact(
        &fixture.store,
        &tree,
        &child.id,
        NodeFact::StopReceived(workflow::StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    )
    .await
    .unwrap();
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    let root = releashd::test_support::integration::workflow::decode(
        releashd::test_support::integration::workflow::event_type(&records[0].fact),
        &releashd::test_support::integration::workflow::encode_detail(&records[0].fact).unwrap(),
    )
    .unwrap();
    let NodeFact::Started(started) = root else {
        panic!("root must start the tree")
    };
    let stored = started.root.unwrap().definition.unwrap();
    let mut ids = definition
        .nodes
        .iter()
        .map(|node| stored.ids_by_display_name(&node.name).pop().unwrap());
    let expected = definition.load(&mut || ids.next().unwrap()).unwrap();
    let expected_inputs = &expected
        .node(&parent.definition_id)
        .unwrap()
        .completion
        .delegate
        .as_ref()
        .unwrap()
        .inputs;
    assert_eq!(
        &stored
            .node(&parent.definition_id)
            .unwrap()
            .completion
            .delegate
            .as_ref()
            .unwrap()
            .inputs,
        expected_inputs
    );
    fixture.sessions.live_sessions.lock().unwrap().clear();
    let restored = fixture.restarted_host();
    reconcile_startup(&restored, &fixture.app).await.unwrap();
    // When
    restored
        .progress
        .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
        .await
        .unwrap();
    submit(
        &restored.runtime.clone(),
        &parent.id,
        serde_json::json!({"passed": false, "task": "second"}),
    )
    .await;
    // Then
    let executions = restored.progress.test_load_execution(&tree).await.unwrap();
    let execution = &executions;
    let child = execution.node_executions.last().unwrap();
    assert_eq!(child.attempt, 2);
    assert_eq!(
        &execution
            .workflow
            .as_ref()
            .unwrap()
            .node(&parent.definition_id)
            .unwrap()
            .completion
            .delegate
            .as_ref()
            .unwrap()
            .inputs,
        expected_inputs
    );
    let instructions = fixture.sessions.initial_instructions.lock().unwrap();
    let bindings: BTreeMap<String, serde_json::Value> = instructions
        .last()
        .unwrap()
        .split("## input: ")
        .skip(1)
        .map(|block| {
            let (name, body) = block.split_once("\n```json\n").unwrap();
            (
                name.into(),
                serde_json::from_str(body.split_once("\n```").unwrap().0).unwrap(),
            )
        })
        .collect();
    assert_eq!(
        bindings,
        BTreeMap::from([
            ("spec".into(), serde_json::json!("specification")),
            ("task".into(), serde_json::json!("second")),
            ("previous".into(), serde_json::json!(false)),
            ("requested".into(), serde_json::json!("specification")),
        ])
    );
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
}

fn assert_replayed_nodes(live: &DomainExecutionTree, replayed: &DomainExecutionTree) {
    let mut persisted_nodes = live.node_executions.clone();
    for node in &mut persisted_nodes {
        node.started_at = (node.started_at * 1000.0) as i64 as f64 / 1000.0;
        node.completed_at = node
            .completed_at
            .map(|time| (time * 1000.0) as i64 as f64 / 1000.0);
    }
    assert_eq!(persisted_nodes, replayed.node_executions);
}

#[tokio::test]
pub async fn test_delegate_false_childが親stopより先に完了しても再開後のstopで一度だけ注入する() {
    for interrupted in [false, true] {
        // Given
        let fixture = Fixture::new(0);
        let tree = fixture.start(&definition("")).await;
        let initial_control = fixture.host.runtime.clone();
        let parent_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let parent = parent_tree.node_executions[0].clone();
        let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
        submit(
            &initial_control,
            &parent.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        let child = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .last()
            .unwrap()
            .clone();
        submit(
            &initial_control,
            &child.id,
            serde_json::json!({"passed": false}),
        )
        .await;
        stop(&fixture, &initial_control, &tree, &child).await;
        assert!(fixture.sessions.continuations.lock().unwrap().is_empty());
        assert!(fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .pending_delegate_injections()
            .is_empty());
        let restored = if interrupted {
            fixture.sessions.live_sessions.lock().unwrap().clear();
            let restored = fixture.restarted_host();
            reconcile_startup(&restored, &fixture.app).await.unwrap();
            restored
                .progress
                .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
                .await
                .unwrap();
            restored
        } else {
            fixture.host.clone()
        };
        assert!(restored
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .pending_delegate_injections()
            .is_empty());
        assert!(fixture
            .sessions
            .continuations
            .lock()
            .unwrap()
            .iter()
            .all(|(_, text)| !text.contains("\"child\"")));
        // When
        let resumed_control = restored.runtime.clone();
        stop(&fixture, &resumed_control, &tree, &parent).await;
        stop(&fixture, &resumed_control, &tree, &parent).await;
        // Then
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| record.meta.node_name == "check"
                    && matches!(record.fact, NodeFact::Started(_)))
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| record.fact == NodeFact::DelegateResultInjected(child.id.clone()))
                .count(),
            1
        );
        let executions = restored.progress.test_load_execution(&tree).await.unwrap();
        let execution = &executions;
        assert_eq!(
            execution.node_execution(&child.id).unwrap().status,
            NodeExecutionStatus::Completed
        );
        let current_parent = execution.node_execution(&parent.id).unwrap();
        assert_eq!(current_parent.attempt, parent.attempt);
        assert_eq!(
            execution
                .connected_session(&current_parent.id)
                .map(str::to_owned),
            parent_session
        );
        assert_eq!(
            workflow::workflow_value_to_json(current_parent.artifact.as_ref().unwrap())["child"]
                ["passed"],
            false
        );
        let continuations = fixture.sessions.continuations.lock().unwrap();
        let delivered = continuations
            .iter()
            .filter(|(_, text)| text.contains("\"child\""))
            .collect::<Vec<_>>();
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].0, parent_session.clone().unwrap());
        let value: serde_json::Value =
            serde_json::from_str(delivered[0].1.split_once("\n\n").unwrap().1).unwrap();
        assert_eq!(value["child"]["passed"], false);
    }
}

#[tokio::test]
pub async fn test_delegate_新attemptのresumeでも未注入結果を送り再生後も注入済みになる() {
    for lost_worktree in [false, true] {
        // Given
        let (fixture, root) = Fixture::with_repository();
        let tree = fixture.start_at(&definition(""), &root).await;
        let control = fixture.host.runtime.clone();
        let parent_tree = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap();
        let parent = parent_tree.node_executions[0].clone();
        let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
        submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
        stop(&fixture, &control, &tree, &parent).await;
        let child = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .node_executions
            .last()
            .unwrap()
            .clone();
        submit(&control, &child.id, serde_json::json!({"passed": false})).await;
        fixture
            .sessions
            .continuation_fails
            .store(true, Ordering::SeqCst);
        stop(&fixture, &control, &tree, &child).await;
        fixture.sessions.live_sessions.lock().unwrap().clear();
        if lost_worktree {
            std::fs::remove_dir_all(&parent.inheritance.own_worktree().unwrap().path).unwrap();
        } else {
            fixture
                .sessions
                .conversation_missing
                .store(true, Ordering::SeqCst);
        }
        fixture
            .sessions
            .continuation_fails
            .store(false, Ordering::SeqCst);
        // When
        control
            .resume_session(
                releashd::test_support::integration::workflow::ResumeSessionCommand {
                    execution_id: tree.clone(),
                    session_id: parent_session.clone().unwrap(),
                },
            )
            .await
            .unwrap();
        // Then
        let live = fixture
            .host
            .progress
            .test_load_execution(&tree)
            .await
            .unwrap()
            .clone();
        let next = live.node_executions.last().unwrap();
        assert_ne!(next.id, parent.id);
        assert_eq!(next.attempt, 2);
        assert_eq!(next.status, NodeExecutionStatus::Running);
        assert!(live.pending_delegate_injections().is_empty());
        {
            let deliveries = fixture.sessions.continuations.lock().unwrap();
            assert_eq!(deliveries.len(), 1);
            assert_eq!(
                Some(deliveries[0].0.as_str()),
                live.connected_session(&next.id)
            );
            let artifact: serde_json::Value =
                serde_json::from_str(deliveries[0].1.split_once("\n\n").unwrap().1).unwrap();
            assert_eq!(artifact["child"]["passed"], false);
        }
        assert_eq!(
            fixture.sessions.initial_instructions.lock().unwrap().len(),
            3
        );
        let folded = releashd::test_support::integration::workflow::fold_tree_from(
            &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                fixture.store.clone(),
            ),
            &tree,
        )
        .await
        .unwrap()
        .unwrap();
        let replayed = folded.aggregate.node_execution(&next.id).unwrap();
        assert_eq!(replayed.status, next.status);
        assert_eq!(
            folded.aggregate.connected_session(&replayed.id),
            live.connected_session(&next.id)
        );
        assert_eq!(replayed.attempt, next.attempt);
        assert_eq!(
            replayed.inheritance.own_worktree(),
            next.inheritance.own_worktree()
        );
        assert_eq!(replayed.artifact, next.artifact);
        assert_eq!(replayed.completion_signals, next.completion_signals);
        assert!(folded.aggregate.pending_delegate_injections().is_empty());
        let records =
            releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
                .await
                .unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|record| record.meta.node_name == "check"
                    && matches!(record.fact, NodeFact::Started(_)))
                .count(),
            1
        );
        assert_eq!(records.iter().filter(|record| record.meta.node_execution_id == next.id && matches!(&record.fact, NodeFact::DelegateResultInjected(id) if id == &child.id)).count(), 1);
    }
}

#[tokio::test]
pub async fn test_delegate_結果注入が競合しても同じ回の他leafを起動し親を失敗扱いにしない() {
    // Given
    let fixture = Fixture::new(0);
    let snapshot = fixture
        .persist_started(
            "  main: {fanout: {children: [parent, other, writer]}}\n  parent: {artifact: result, session: {provider: codex, facets: {instruction: policy-confirmation}}, completion: {delegate: {child: check, when: child.passed, max_iterations: 2}}}\n  check: {artifact: result, session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  other: {session: {provider: codex, facets: {instruction: policy-confirmation}}}\n  writer: {command: must-not-start}\nschemas:\n  result: {type: object, properties: {passed: {type: boolean}}, required: [passed]}",
            "/repo",
        )
        .await;
    let tree = snapshot.id.clone();
    let node = |execution: &DomainExecutionTree, name: &str| {
        execution
            .node_executions
            .iter()
            .find(|node| node.node_name == name)
            .unwrap()
            .clone()
    };
    let execution = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent_id = node(&execution, "parent").id;
    fixture
        .host
        .progress
        .test_start_nodes(
            &tree,
            "/repo",
            vec![NodeStart::Leaf(
                execution.leaf_start_for(&parent_id).unwrap(),
            )],
        )
        .await
        .unwrap();
    let control = fixture.host.runtime.clone();
    submit(&control, &parent_id, serde_json::json!({"passed": false})).await;
    let execution = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    stop(&fixture, &control, &tree, &node(&execution, "parent")).await;
    let child = node(&execution, "check");
    submit(&control, &child.id, serde_json::json!({"passed": false})).await;
    append_recorded_fact(
        &fixture.store,
        &tree,
        &child.id,
        NodeFact::StopReceived(workflow::StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    )
    .await
    .unwrap();
    let execution = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let injection = execution.pending_delegate_injection(&parent_id).unwrap();
    let other = node(&execution, "other").id;
    let writer = node(&execution, "writer").id;
    let starts = vec![
        NodeStart::InjectDelegate(injection),
        NodeStart::Leaf(execution.leaf_start_for(&other).unwrap()),
    ];
    fixture
        .sessions
        .block_continuation
        .store(true, Ordering::SeqCst);
    // When
    // 指示の送信中に記録を進め、注入済みの commit を競合させる。
    let operation = fixture
        .host
        .progress
        .test_start_nodes(&tree, "/repo", starts);
    let interleave = async {
        fixture.sessions.continuation_entered.notified().await;
        append_recorded_fact(
            &fixture.store,
            &tree,
            &writer,
            NodeFact::CommandSpawned(workflow::CommandSpawnedFact {
                display_command: "external".into(),
                shell: None,
                cwd: None,
            }),
        )
        .await
        .unwrap();
        fixture
            .sessions
            .block_continuation
            .store(false, Ordering::SeqCst);
        fixture.sessions.continuation_release.notify_one();
    };
    let (result, ()) = tokio::join!(operation, interleave);
    // Then
    result.unwrap();
    assert!(fixture
        .sessions
        .activated
        .lock()
        .unwrap()
        .contains(&other.to_string()));
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert_eq!(
        records
            .iter()
            .filter(|record| matches!(record.fact, NodeFact::DelegateResultInjected(_)))
            .count(),
        1
    );
    assert!(records
        .iter()
        .any(|record| record.meta.node_execution_id == writer
            && matches!(record.fact, NodeFact::CommandSpawned(_))));
    assert_eq!(fixture.sessions.continuations.lock().unwrap().len(), 1);
    assert!(!records
        .iter()
        .any(|record| record.meta.node_execution_id == parent_id
            && matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
    let execution = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    assert_eq!(
        execution.node_execution(&parent_id).unwrap().status,
        NodeExecutionStatus::Running
    );
    assert!(execution.pending_delegate_injection(&parent_id).is_none());
    submit(&control, &parent_id, serde_json::json!({"passed": false})).await;
}

#[tokio::test]
pub async fn test_delegate_child起動の失敗精算が競合しても提出は受理される() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions[0]
        .clone();
    fixture
        .sessions
        .preparation_conflicts
        .store(true, Ordering::SeqCst);
    // When
    let result = control
        .submit_output(SubmitOutputCommand {
            node_execution_id: parent.id.to_string(),
            artifact: Some(SubmitOutputArtifact {
                contract: "result".into(),
                value: workflow::workflow_value_from_json(serde_json::json!({"passed": false})),
            }),
        })
        .await;
    // Then
    result.unwrap();
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert!(records
        .iter()
        .any(|record| record.meta.node_name == "check"
            && matches!(record.fact, NodeFact::Started(_))));
    assert!(!records
        .iter()
        .any(|record| matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
}

#[tokio::test]
pub async fn test_delegate_resumeの注入失敗を返し親を失敗として確定しない() {
    // Given
    let fixture = Fixture::new(0);
    let tree = fixture.start(&definition("")).await;
    let control = fixture.host.runtime.clone();
    let parent_tree = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    let parent = parent_tree.node_executions[0].clone();
    let parent_session = parent_tree.connected_session(&parent.id).map(str::to_owned);
    submit(&control, &parent.id, serde_json::json!({"passed": false})).await;
    stop(&fixture, &control, &tree, &parent).await;
    let child = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap()
        .node_executions
        .last()
        .unwrap()
        .clone();
    submit(&control, &child.id, serde_json::json!({"passed": false})).await;
    append_recorded_fact(
        &fixture.store,
        &tree,
        &child.id,
        NodeFact::StopReceived(workflow::StopReceivedFact {
            result_summary: None,
            token_usage: None,
        }),
    )
    .await
    .unwrap();
    fixture.sessions.live_sessions.lock().unwrap().clear();
    fixture
        .sessions
        .continuation_fails
        .store(true, Ordering::SeqCst);
    // When
    let result = fixture
        .host
        .progress
        .test_resume_session_process(&tree, &parent.id, parent_session.as_deref().unwrap())
        .await;
    // Then
    assert!(matches!(
        result,
        Err(WorkflowError::AgentSessionRejected(_))
    ));
    let after = fixture
        .host
        .progress
        .test_load_execution(&tree)
        .await
        .unwrap();
    assert_eq!(
        after.node_execution(&parent.id).unwrap().status,
        NodeExecutionStatus::Running
    );
    assert!(after.pending_delegate_injection(&parent.id).is_some());
    let records =
        releashd::test_support::integration::workflow::read_tree_records(&fixture.store, &tree)
            .await
            .unwrap();
    assert!(!records
        .iter()
        .any(|record| record.meta.node_execution_id == parent.id
            && matches!(record.fact, NodeFact::RuntimeFailureObserved(_))));
}
