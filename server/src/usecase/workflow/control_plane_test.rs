use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::{
    definition_fixture, definition_id_source, execution_from_definition, id_source,
};
use crate::usecase::workflow::test_helpers::startup::{progress, FailedStartup};

#[test]
fn test_自動承認_承認待ちになった実行だけを対象にする() {
    // Given
    let mut main = definition_fixture::codex_session("main");
    main.completion = crate::domain::workflow::NodeCompletion::require_approval();
    let mut tree = execution_from_definition(definition_fixture::workflow("wf", vec![main]));
    tree.start_root(&mut id_source(), &mut definition_id_source(), 1.0)
        .unwrap();
    let node = tree.node_executions()[0].id.clone();
    assert!(auto_approval_request(&tree).is_none());
    // When
    tree.mark_node_waiting_approval(&node, 2.0);
    // Then
    assert_eq!(
        auto_approval_request(&tree),
        Some(ApprovalCommand {
            execution_id: tree.id.clone(),
            node_name: "main".into(),
            node_execution_id: Some(node),
            comment: None,
        })
    );
}

#[tokio::test]
async fn test_自動承認_設定が無効なら承認待ちの木を読み込まない() {
    // Given
    let reads = Arc::new(FailedStartup::default());
    let control = WorkflowControlPlaneUsecase::new(
        crate::test_support::retry::test_retrying(),
        progress(reads.clone()),
        crate::test_support::terminal_config(""),
    );
    // When
    control
        .auto_approve_if_needed(Some(ApprovalCommand {
            execution_id: "00000000-0000-4000-8000-000000000001".into(),
            node_name: "approval".into(),
            node_execution_id: None,
            comment: None,
        }))
        .await
        .unwrap();
    // Then
    assert_eq!(reads.0.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn test_承認_上限を超えるコメントを検証エラーで返す() {
    // Given
    let command = ApprovalCommand {
        execution_id: "00000000-0000-4000-8000-000000000001".into(),
        node_name: "approval".into(),
        node_execution_id: None,
        comment: Some("x".repeat(
            crate::domain::workflow::services::approval_rules::MAX_APPROVAL_COMMENT_CHARS + 1,
        )),
    };
    // When
    let error = crate::usecase::workflow::command::WorkflowRuntimeCommandPreflight
        .validate_approval(&command)
        .unwrap_err();
    // Then
    assert!(matches!(error, WorkflowError::Validation(_)));
}

use super::super::execution_progress::test_helpers::{self as sessions, Case, TREE};
use crate::domain::workflow as wf;

fn control(progress: ExecutionProgressUsecase) -> WorkflowControlPlaneUsecase {
    WorkflowControlPlaneUsecase::new(
        crate::test_support::retry::test_retrying(),
        progress,
        crate::test_support::terminal_config(""),
    )
}

#[tokio::test]
async fn test_セッションの再開と再試行_親の隔離作業場所を失うと拒み復旧後に続行できる() {
    use wf::entities::workflow_execution::{test_helpers::prepared_for_node, ExecutionTreeRestore};
    for retry in [false, true] {
        // Given
        let mut main =
            definition_fixture::sequence("main", vec![wf::ChildEntry::reference("work")]);
        main.worktree = Some(wf::WorktreeMode::Isolated);
        let mut agent = definition_fixture::codex_session("work");
        let wf::NodeKind::Session(spec) = &mut agent.kind else {
            unreachable!()
        };
        spec.facets.instruction = Some("implement".into());
        let workflow = definition_fixture::workflow("wf", vec![main, agent])
            .load(&mut definition_id_source())
            .unwrap();
        let mut restore = ExecutionTreeRestore::started(TREE.into(), workflow);
        restore.worktree_path = "/repo".into();
        restore.repository_root = Some("/repo".into());
        let mut tree = DomainExecutionTree::restore_runtime(restore);
        let mut ids = id_source();
        tree.start_root(&mut ids, &mut definition_id_source(), 1.)
            .unwrap();
        let root = tree.node_executions[0].id.clone();
        let applied = tree
            .start_prepared_composite_if_preparable(
                &root,
                &mut ids,
                &mut definition_id_source(),
                1.2,
            )
            .unwrap()
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(starts) = applied.decision else {
            unreachable!()
        };
        let node = tree.node_executions.last().unwrap().id.clone();
        let parent = tree.node_executions[0]
            .inheritance
            .own_worktree()
            .unwrap()
            .path
            .clone();
        assert_ne!(parent, "/repo");
        if !retry {
            tree.attach_prepared_session(&prepared_for_node(&tree, &node, "agent".into()), 1.5)
                .unwrap();
        }
        let (progress, gateway) = sessions::progress(tree, Case::Recoverable);
        if retry {
            sessions::fail_preparation(&progress, &gateway, starts).await;
        }
        let control = control(progress);
        let resume = || ResumeSessionCommand {
            execution_id: TREE.into(),
            session_id: "agent".into(),
        };
        let retry_command = || RetryNodeCommand {
            execution_id: TREE.into(),
            node_execution_id: node.to_string(),
        };
        let before = gateway.facts.lock().unwrap().len();
        gateway.observed.lock().unwrap().clear();
        *gateway.missing.lock().unwrap() = Some(parent.clone());
        // When
        if retry {
            assert!(control.retry_node(retry_command()).await.is_err());
        } else {
            assert!(control.resume_session(resume()).await.is_err());
        }
        // Then
        assert_eq!(gateway.facts.lock().unwrap().len(), before);
        assert!(gateway.targets.lock().unwrap().is_empty());
        assert_eq!(
            gateway.observed.lock().unwrap().as_slice(),
            std::slice::from_ref(&parent)
        );
        *gateway.missing.lock().unwrap() = None;
        if retry {
            control.retry_node(retry_command()).await.unwrap();
            assert_eq!(gateway.calls.lock().unwrap().last(), Some(&"activate"));
        } else {
            assert_eq!(
                control.resume_session(resume()).await.unwrap(),
                SessionResumeOutcome::ConversationResumed
            );
            assert_eq!(*gateway.targets.lock().unwrap(), [node]);
        }
    }
}

#[tokio::test]
async fn test_セッションの再試行_引き継ぎ前で未接続の今回の起動をやり直せる() {
    // Given
    let (tree, starts) = sessions::singleton_start();
    let current = tree.node_executions.last().unwrap();
    assert!(tree.connected_session(&current.id).is_none());
    assert_eq!(
        tree.session_connections().use_of(&current.id),
        crate::domain::workflow::NodeSessionUse::NotConnected
    );
    let previous = current.id.clone();
    let attempt = current.attempt;
    let (progress, gateway) = sessions::progress(tree, Case::Lost);
    sessions::fail_preparation(&progress, &gateway, starts).await;
    // When
    control(progress)
        .retry_node(RetryNodeCommand {
            execution_id: TREE.into(),
            node_execution_id: previous.to_string(),
        })
        .await
        .unwrap();
    // Then
    let facts = gateway.facts.lock().unwrap();
    let started = facts
        .iter()
        .find(|r| matches!(r.fact, wf::NodeFact::Started(_)))
        .unwrap();
    assert_ne!(previous, started.meta.node_execution_id);
    assert_eq!(started.meta.attempt, attempt + 1);
    assert!(facts.iter().any(
        |r| r.meta.node_execution_id == started.meta.node_execution_id
            && r.fact.connecting_session_id() == Some("fresh")
    ));
    assert_eq!(
        *gateway.calls.lock().unwrap(),
        ["prepare", "prepare", "activate"]
    );
    let instructions = gateway.instructions.lock().unwrap();
    let instruction = &instructions[1];
    assert!(instruction.contains("implement now"));
    assert!(instruction.contains("current request"));
    assert!(instruction.contains("releash workflow output submit"));
    assert!(instruction.contains(&format!(
        "--node-execution {}",
        started.meta.node_execution_id
    )));
}

#[tokio::test]
async fn test_再開した起動の確認_開始できなかった理由を実行木から返す() {
    // Given
    let (progress, gateway) = sessions::lost_session();
    gateway
        .fail_prepare
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let plane = control(progress);
    let SessionResumeOutcome::AttemptRestarted { restarted } = plane
        .resume_session(ResumeSessionCommand {
            execution_id: TREE.into(),
            session_id: "agent".into(),
        })
        .await
        .unwrap()
    else {
        panic!("expected restart")
    };
    // When
    let result = plane.settle_restarted_attempt(TREE, &restarted).await;
    // Then
    assert!(
        matches!(result,Err(WorkflowError::RestartedAttemptNotStarted(reason)) if reason.contains("preparation failed"))
    );
}

#[tokio::test(start_paused = true)]
async fn test_異常終了_待機中に手動で置き換えた場合も新しい指示は一度だけ渡す() {
    use crate::domain::agent_session::test_helpers::abnormal_exit;
    for manual in [false, true] {
        // Given
        let (progress, gateway) = sessions::lost_session();
        let control = control(progress);
        let exit = abnormal_exit(TREE, "agent");
        // When
        let start = tokio::time::Instant::now();
        let (node, ()) = tokio::join!(control.await_abnormal_exit_restart(TREE, "agent"), async {
            if manual {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                control
                    .resume_session(ResumeSessionCommand {
                        execution_id: TREE.into(),
                        session_id: "agent".into(),
                    })
                    .await
                    .unwrap();
            }
        });
        let elapsed = start.elapsed();
        control
            .restart_after_abnormal_exit(TREE, &node.unwrap().unwrap(), &exit)
            .await
            .unwrap();
        // Then
        assert!(elapsed >= std::time::Duration::from_secs(1));
        assert_eq!(*gateway.calls.lock().unwrap(), ["prepare", "activate"]);
        let facts = gateway.facts.lock().unwrap();
        let new = facts
            .iter()
            .find(|r| matches!(r.fact, wf::NodeFact::Started(_)))
            .unwrap();
        let count = facts.iter().find_map(|record| match record.fact {
            wf::NodeFact::AbnormalExitRestartCounted(count) => {
                Some((&record.meta.node_execution_id, count.get()))
            }
            _ => None,
        });
        assert_eq!(count, (!manual).then_some((&new.meta.node_execution_id, 1)));
        let instructions = gateway.instructions.lock().unwrap();
        assert_eq!(instructions.len(), 1);
        assert!(instructions[0].contains("implement now"));
        assert!(
            instructions[0].contains(&format!("--node-execution {}", new.meta.node_execution_id))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn test_異常終了_保存の競合後に実行木を読み直し別の試行があれば起動しない() {
    use crate::domain::agent_session::test_helpers::abnormal_exit;
    use std::sync::atomic::Ordering;
    // Given
    let (progress, gateway) = sessions::lost_session();
    let control = control(progress);
    let exit = abnormal_exit(TREE, "agent");
    let waited = control
        .await_abnormal_exit_restart(TREE, "agent")
        .await
        .unwrap()
        .unwrap();
    gateway.competing_restart.store(true, Ordering::SeqCst);
    let reads = gateway.reads.load(Ordering::SeqCst);
    // When
    let result = control
        .restart_after_abnormal_exit(TREE, &waited, &exit)
        .await;
    // Then
    assert_eq!(result, Ok(()));
    assert!(!gateway.competing_restart.load(Ordering::SeqCst));
    assert_eq!(gateway.reads.load(Ordering::SeqCst) - reads, 2);
    assert!(gateway.facts.lock().unwrap().is_empty());
    assert!(gateway.calls.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_異常終了_待機前の読み取りが一時的に失敗したら読み直してから待つ() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    // Given
    let (progress, gateway) = sessions::lost_session();
    let control = control(progress);
    *gateway.read_error.lock().unwrap() = Some(
        TechnicalFailure {
            nature: TechnicalFailureNature::Transient,
            message: "tree temporarily unavailable".into(),
        }
        .into(),
    );
    // When
    let start = tokio::time::Instant::now();
    let waited = control.await_abnormal_exit_restart(TREE, "agent").await;
    // Then
    assert!(waited.unwrap().is_some());
    assert_eq!(gateway.reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert!(start.elapsed() >= std::time::Duration::from_secs(1));
}

#[tokio::test]
async fn test_異常終了_待機前に実行木の破損を検出したら読み直さず実行木に要対応の理由を残す() {
    use crate::domain::failure::FailureRecordRepository;
    // Given
    let (progress, gateway) = sessions::lost_session();
    let (retrying, store) = crate::usecase::test_helpers::retry::test_retrying_with_store();
    let control = WorkflowControlPlaneUsecase::new(
        retrying,
        progress,
        crate::test_support::terminal_config(""),
    );
    let error = WorkflowError::CorruptStoredState("invalid node fact".into());
    *gateway.read_error.lock().unwrap() = Some(error.clone());
    // When
    let result = control.await_abnormal_exit_restart(TREE, "agent").await;
    // Then
    assert_eq!(result.err(), Some(error));
    assert_eq!(gateway.reads.load(std::sync::atomic::Ordering::SeqCst), 1);
    let messages = store.attention_messages(TREE);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].contains("invalid node fact"));
    assert_eq!(store.records(TREE)[0].operation, "workflow_control_plane");
    assert!(store.records("agent").is_empty());
}
