use crate::usecase_workflow_execution_progress_test_helpers::command_gate;
use crate::usecase_workflow_execution_progress_test_helpers::Fixture;
use releashd::test_support::integration::daemon::DaemonRepository;
use releashd::test_support::integration::process::CommandRunOutput;
use releashd::test_support::integration::process::CommandRunnerError;
use releashd::test_support::integration::workflow::NodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeFact;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::{
    self, CommandExit, TestCommand, WorkflowTechnicalFailure,
};
use std::sync::Arc;

async fn started_command(fixture: &Fixture, nodes: &str) -> TestCommand {
    let cwd = fixture._directory.path().to_str().unwrap();
    let snapshot = fixture.persist_started(nodes, cwd).await;
    let node = snapshot
        .node_executions
        .iter()
        .find(|node| node.kind == NodeKindName::Command)
        .unwrap();
    let input = TestCommand::new(node, cwd, "true");
    assert!(input
        .record_spawn(&fixture.host.progress, "true".into())
        .await
        .unwrap());
    input
}

#[tokio::test]
pub async fn test_command起動_起動済みの記録か登録があれば同じプロセスを生成しない() {
    for persisted in [false, true] {
        // Given
        let fixture = Fixture::new(0);
        let snapshot = fixture
            .persist_started("  main: {command: {run: 'true'}}", "/missing/worktree")
            .await;
        let node = &snapshot.node_executions[0];
        let input = TestCommand::new(node, "/missing/worktree", "must-not-start");
        if persisted {
            input
                .record_spawn(&fixture.host.progress, "true".into())
                .await
                .unwrap();
        } else {
            fixture
                .host
                .node_processes
                .test_active_commands()
                .lock()
                .unwrap()
                .insert(
                    node.id.clone(),
                    releashd::test_support::integration::process::ActiveCommandHandle::for_test(),
                );
        }
        let before = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &snapshot.id,
        )
        .await
        .unwrap();

        // When
        input.start(&fixture.host.progress).await.unwrap();

        // Then
        assert_eq!(
            releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &snapshot.id
            )
            .await
            .unwrap(),
            before
        );
        assert_eq!(
            fixture
                .host
                .node_processes
                .test_active_commands()
                .lock()
                .unwrap()
                .len(),
            usize::from(!persisted)
        );
        assert!(fixture
            .host
            .progress
            .test_command_completion_observers()
            .lock()
            .await
            .is_empty());
    }
}

#[tokio::test]
pub async fn test_終了処理_commandの終了結果も次回起動での喪失も記録しない() {
    for completion in ["", "approval: true, "] {
        for output in [
            Ok(CommandRunOutput {
                exit_code: 0,
                stdout: "finished".into(),
                stderr: String::new(),
                duration_ms: 1,
            }),
            Ok(CommandRunOutput {
                exit_code: 1,
                stdout: String::new(),
                stderr: "failed".into(),
                duration_ms: 1,
            }),
            Err(CommandRunnerError::Wait(std::io::Error::other(
                "wait failed",
            ))),
            Err(CommandRunnerError::Output(std::io::Error::other(
                "read failed",
            ))),
            Err(CommandRunnerError::Cancelled),
        ] {
            // Given
            let fixture = Fixture::new(0);
            let input = started_command(
                &fixture,
                &format!("  main: {{sequence: {{children: [{{job: {{{completion}next: exit}}}}]}}}}\n  job: {{command: {{run: 'true'}}}}"),
            )
            .await;
            let execution_id = input.launch.execution_tree_id.as_str().to_owned();
            let before = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &execution_id,
            )
            .await
            .unwrap()
            .len();

            // When
            releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
                fixture.host.daemon.clone(),
            )
            .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
            .await;
            fixture.host.runtime.shutdown_active_commands().await;
            input
                .finish(
                    &fixture.host.progress,
                    match output {
                        Ok(output) => CommandExit::Exited(workflow::process_output(output)),
                        Err(CommandRunnerError::Cancelled) => CommandExit::Cancelled,
                        Err(error) => {
                            CommandExit::Failed(WorkflowTechnicalFailure::other(error.to_string()))
                        }
                    },
                )
                .await;

            // Then
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &execution_id,
            )
            .await
            .unwrap();
            assert_eq!(
                records.len(),
                before,
                "shutdown must not append command facts"
            );
            let folded = releashd::test_support::integration::workflow::fold_tree_from(
                &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                    fixture.store.clone(),
                ),
                &execution_id,
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                folded.aggregate.node_executions[0].status,
                NodeExecutionStatus::Running
            );
            let restarted = fixture.restarted_host();
            crate::usecase_workflow_execution_progress_test_helpers::reconcile_startup(
                &restarted,
                &fixture.app,
            )
            .await
            .unwrap();
            let records = releashd::test_support::integration::workflow::read_tree_records(
                &fixture.store,
                &execution_id,
            )
            .await
            .unwrap();
            let exits = records
                .iter()
                .filter_map(|record| match &record.fact {
                    NodeFact::ProcessExited(fact) => Some(fact),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert!(exits.is_empty());
            assert_eq!(records.len(), before);
            assert!(!records
                .iter()
                .any(|record| matches!(record.fact, NodeFact::ArtifactProduced(_))));
        }
    }
}

#[tokio::test]
pub async fn test_終了処理_commandの保存待ちを終了し結果も後続commandも取り込まない() {
    for output in [
        Ok(CommandRunOutput {
            exit_code: 0,
            stdout: "finished".into(),
            stderr: String::new(),
            duration_ms: 1,
        }),
        Err(CommandRunnerError::Wait(std::io::Error::other(
            "wait failed",
        ))),
    ] {
        // Given
        let fixture = Fixture::new(0);
        let input = started_command(&fixture, "  main: {sequence: {children: [{work: {next: next}}, {next: {next: exit}}]}}\n  work: {command: {run: 'true'}}\n  next: {command: {run: 'true'}}").await;
        let execution_id = input.launch.execution_tree_id.as_str().to_owned();
        let node_execution_id = input.launch.node_execution_id.clone();
        let commit_lock = fixture.host.progress.test_commit_lock(&execution_id).await;
        let executions = commit_lock.lock().await;
        let mut completion = Box::pin(async {
            match output {
                Ok(output) => {
                    input
                        .commit_output(&fixture.host.progress, workflow::process_output(output))
                        .await
                }
                Err(error) => input.fail(&fixture.host.progress, error.to_string()).await,
            }
            .unwrap();
        });
        crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
            completion.as_mut(),
            || Arc::strong_count(&commit_lock) > 1,
        )
        .await;

        // When
        releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
            fixture.host.daemon.clone(),
        )
        .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
        .await;
        let mut shutdown = Box::pin(fixture.host.runtime.shutdown_active_commands());
        assert!(futures_util::poll!(shutdown.as_mut()).is_pending());
        drop(executions);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(completion, shutdown);
        })
        .await
        .expect(
            "waiting for completion and shutdown after releasing the commit lock, join pending",
        );

        // Then
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &execution_id,
        )
        .await
        .unwrap();
        assert!(!records.iter().any(|record| {
            record.meta.node_execution_id == node_execution_id
                && matches!(
                    record.fact,
                    NodeFact::ProcessExited(_)
                        | NodeFact::RuntimeFailureObserved(_)
                        | NodeFact::ArtifactProduced(_)
                )
        }));
        assert!(!records.iter().any(|record| {
            record.meta.node_name == "next" && matches!(record.fact, NodeFact::CommandSpawned(_))
        }));
        assert!(
            !fixture
                .host
                .daemon
                .admits(releashd::test_support::integration::daemon::DaemonRequest::Operation)
                .await
        );
    }
}

#[tokio::test]
pub async fn test_終了処理_commandの起動待ちを終了し停止後は起動しない() {
    // Given
    let fixture = Fixture::new(0);
    let cwd = fixture._directory.path().to_str().unwrap();
    let snapshot = fixture
        .persist_started("  main:\n    command: {run: 'true'}", cwd)
        .await;
    let node = snapshot
        .node_executions
        .iter()
        .find(|node| node.node_name == "main")
        .unwrap();
    let _gate = command_gate(fixture._directory.path());
    let input = TestCommand::new(node, cwd, "read -r line < release");
    let commit_lock = fixture
        .host
        .progress
        .test_commit_lock(input.launch.execution_tree_id.as_str())
        .await;
    let executions = commit_lock.lock().await;
    let mut spawn = Box::pin(input.clone().start(&fixture.host.progress));
    crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
        spawn.as_mut(),
        || Arc::strong_count(&commit_lock) > 1,
    )
    .await;

    // When
    releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
        fixture.host.daemon.clone(),
    )
    .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
    .await;
    let mut shutdown = Box::pin(fixture.host.runtime.shutdown_active_commands());
    assert!(futures_util::poll!(shutdown.as_mut()).is_pending());
    drop(executions);
    spawn.await.unwrap();
    assert!(!fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .contains_key(&node.id));
    assert!(!fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .contains_key(&node.id));
    tokio::time::timeout(std::time::Duration::from_secs(12), shutdown)
        .await
        .expect("waiting for shutdown after releasing the commit lock, shutdown pending");

    // Then
    input.start(&fixture.host.progress).await.unwrap();
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .is_empty());
    assert!(fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .is_empty());
    assert!(fixture
        .host
        .progress
        .test_active_command_executions()
        .lock()
        .await
        .is_empty());
    assert!(
        !fixture
            .host
            .daemon
            .admits(releashd::test_support::integration::daemon::DaemonRequest::Operation)
            .await
    );
    let folded = releashd::test_support::integration::workflow::fold_tree_from(
        &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
            fixture.store.clone(),
        ),
        &snapshot.id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        folded
            .aggregate
            .node_executions
            .iter()
            .find(|current| current.id == node.id)
            .unwrap()
            .status,
        NodeExecutionStatus::Running
    );
}

#[tokio::test]
pub async fn test_command起動_別executionのobserver登録を待たずプロセスを登録する() {
    // Given
    let fixture = Fixture::new(0);
    let mut inputs = Vec::new();
    let mut gates = Vec::new();
    for index in 0..2 {
        let directory = fixture._directory.path().join(format!("worktree-{index}"));
        std::fs::create_dir(&directory).unwrap();
        let cwd = directory.to_str().unwrap();
        let snapshot = fixture
            .persist_started("  main:\n    command: {run: 'true'}", cwd)
            .await;
        let node = snapshot
            .node_executions
            .iter()
            .find(|node| node.node_name == "main")
            .unwrap();
        gates.push(command_gate(&directory));
        inputs.push(TestCommand::new(node, cwd, "read -r line < release"));
    }
    let observers = fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await;
    let mut first = Box::pin(inputs[0].clone().start(&fixture.host.progress));
    crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
        first.as_mut(),
        || {
            fixture
                .host
                .node_processes
                .test_active_commands()
                .lock()
                .unwrap()
                .contains_key(&inputs[0].launch.node_execution_id)
        },
    )
    .await;
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .contains_key(&inputs[0].launch.node_execution_id));
    // When
    let mut second = Box::pin(inputs[1].clone().start(&fixture.host.progress));
    crate::usecase_workflow_execution_progress_test_helpers::poll_until_pending(
        second.as_mut(),
        || {
            fixture
                .host
                .node_processes
                .test_active_commands()
                .lock()
                .unwrap()
                .contains_key(&inputs[1].launch.node_execution_id)
        },
    )
    .await;
    let second_registered = fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .contains_key(&inputs[1].launch.node_execution_id);
    releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
        fixture.host.daemon.clone(),
    )
    .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
    .await;
    let mut shutdown = Box::pin(fixture.host.runtime.shutdown_active_commands());
    assert!(futures_util::poll!(shutdown.as_mut()).is_pending());
    drop(observers);
    let (first, second) = tokio::join!(first, second);
    first.unwrap();
    second.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(12), shutdown)
        .await
        .expect("waiting for shutdown after both launches, shutdown pending");
    // Then
    assert!(
        second_registered,
        "independent execution waited for another command's observer registration"
    );
    assert!(fixture
        .host
        .node_processes
        .test_active_commands()
        .lock()
        .unwrap()
        .is_empty());
    assert!(fixture
        .host
        .progress
        .test_command_completion_observers()
        .lock()
        .await
        .is_empty());
}

#[tokio::test]
pub async fn test_終了処理_workflowの後始末だけでは停止要求の終了コードを決めない() {
    // Given
    let fixture = Fixture::new(0);
    let daemon = releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
        fixture.host.daemon.clone(),
    );
    // When
    fixture.host.runtime.shutdown_active_commands().await;
    // Then
    assert_eq!(
        daemon
            .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 23 })
            .await,
        releashd::test_support::integration::daemon::StopAcceptance::Started { code: 23 }
    );
    assert_eq!(
        daemon
            .stop(releashd::test_support::integration::daemon::StopRequest::Exit { code: 99 })
            .await,
        releashd::test_support::integration::daemon::StopAcceptance::AlreadyAccepted
    );
    assert!(
        !daemon
            .admits(releashd::test_support::integration::daemon::DaemonRequest::Operation)
            .await
    );
}
