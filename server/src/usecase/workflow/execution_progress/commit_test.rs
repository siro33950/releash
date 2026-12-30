use super::*;
use crate::domain::workflow::{NodeExecutionId, NodeSessionLaunch};
use crate::usecase::workflow::NodeSessionService;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Sessions {
    stopped: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl NodeSessionService for Sessions {
    async fn prepare(
        &self,
        _: &NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, WorkflowError> {
        unreachable!()
    }
    async fn activate(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn rollback(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn resume(&self, _: &str, _: &NodeExecutionId) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn dispatch_continuation(
        &self,
        _: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn has_recoverable_conversation(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }
    async fn stop(&self, session: &str, node: &NodeExecutionId) -> Result<(), WorkflowError> {
        self.stopped
            .lock()
            .unwrap()
            .push((node.to_string(), session.into()));
        if session == "agent-session-1" {
            return Err(WorkflowError::technical("stop failed"));
        }
        Ok(())
    }
}

#[tokio::test]
async fn test_停止失敗後も残りのagent_sessionを停止する() {
    let sessions = Arc::new(Sessions::default());
    let expected = [
        ("node-1".to_string(), "agent-session-1".to_string()),
        ("node-2".to_string(), "agent-session-2".to_string()),
    ];
    let stops = expected
        .iter()
        .map(|(node, session)| NewlyTerminalSession {
            node_execution_id: NodeExecutionId::new(node.clone()).unwrap(),
            agent_session_id: session.clone(),
        })
        .collect();

    stop_sessions(sessions.clone(), stops).await;

    assert_eq!(sessions.stopped.lock().unwrap().as_slice(), expected);
}

#[derive(Default)]
struct RecordedFacts {
    saved: Mutex<Vec<PendingNodeFact>>,
    failure: Option<WorkflowError>,
}

#[async_trait::async_trait]
impl crate::domain::workflow::ExecutionTreeRepository for RecordedFacts {
    fn next_id(&self) -> ExecutionTreeId {
        unreachable!()
    }
    async fn find_started_prompts<'a>(
        &self,
        _: &'a crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    ) -> Result<crate::domain::workflow::StartedPrompts<'a>, WorkflowError> {
        unreachable!()
    }
    async fn append_start(
        &self,
        _: &crate::domain::workflow::ExecutionTreeStart<'_>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn find(
        &self,
        _: &ExecutionTreeId,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        unreachable!()
    }
    async fn find_tree_id_of_node(
        &self,
        _: &NodeExecutionId,
    ) -> Result<Option<ExecutionTreeId>, WorkflowError> {
        unreachable!()
    }
    async fn append(
        &self,
        _: &ExecutionTreeId,
        revision: ExecutionTreeRevision,
        facts: &[PendingNodeFact],
    ) -> Result<ExecutionTreeRevision, WorkflowError> {
        if revision != ExecutionTreeRevision::new(1) {
            return Err(WorkflowError::Conflict("stale".into()));
        }
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        self.saved.lock().unwrap().extend_from_slice(facts);
        Ok(ExecutionTreeRevision::new(1 + facts.len() as i64))
    }
}

#[tokio::test]
async fn test_実行木の記録_保存成功後だけ終端sessionを停止し競合と失敗なら保存しない() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        definition_fixture::{codex_session, workflow},
        execution_from_definition, id_source, new_definition_id,
    };
    use crate::domain::workflow::{NodeCompletionSignal, NodeFact};
    use crate::usecase::workflow::test_helpers::test_progress;

    for (revision, failure) in [
        (1, None),
        (1, Some(WorkflowError::technical("disk"))),
        (0, None),
    ] {
        // Given
        let repository = Arc::new(RecordedFacts {
            failure: failure.clone(),
            ..Default::default()
        });
        let sessions = Arc::new(Sessions::default());
        let mut progress = test_progress(
            repository.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
            Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
        );
        progress.sessions = sessions.clone();
        let mut before = execution_from_definition(workflow("wf", vec![codex_session("main")]));
        before.id = "00000000-0000-4000-8000-000000000001".into();
        let started = before
            .start_root(&mut id_source(), &mut new_definition_id, 1.0)
            .unwrap();
        let meta = started.facts[0].meta.clone();
        let node = &meta.node_execution_id;
        before.attach_prepared_session(&crate::domain::workflow::entities::workflow_execution::test_helpers::prepared_for_node(&before,node, "agent".into()),1.0)
            .unwrap();
        let mut after = before.clone();
        for signal in [NodeCompletionSignal::Submit, NodeCompletionSignal::Stop] {
            after.record_node_completion_signal(node, signal, 2.0);
        }
        let outcome = after.complete_node_execution(node, None, None, 2.0);
        let facts = [PendingNodeFact {
            meta: meta.clone(),
            fact: NodeFact::ExecutionCompleted,
            timestamp: 2.0,
        }];
        // When
        let result = progress
            .commit_candidate_locked(CommitCandidate {
                execution_id: "00000000-0000-4000-8000-000000000001",
                revision: ExecutionTreeRevision::new(revision),
                snapshot_before: &before,
                candidate: &after,
                transition_outcome: outcome,
                facts: &facts,
            })
            .await;
        progress.wait_session_stop("agent").await;
        // Then
        assert!(before.node_execution(node).unwrap().status.is_active());
        if revision == 1 && failure.is_none() {
            result.unwrap();
            assert_eq!(repository.saved.lock().unwrap().as_slice(), facts);
            assert_eq!(
                sessions.stopped.lock().unwrap().as_slice(),
                [(node.to_string(), "agent".to_string())]
            );
        } else {
            assert_eq!(
                result.unwrap_err(),
                failure.unwrap_or_else(|| WorkflowError::Conflict("stale".into()))
            );
            assert!(repository.saved.lock().unwrap().is_empty());
            assert!(sessions.stopped.lock().unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn test_実行木の記録_適用済みの観測事実も集約を変えずに保存する() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        definition_fixture::{command, workflow},
        execution_from_definition, id_source, new_definition_id,
    };
    use crate::domain::workflow::NodeFact;
    let repository = Arc::new(RecordedFacts::default());
    let progress = crate::usecase::workflow::test_helpers::test_progress(
        repository.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
        Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
    );
    let mut tree = execution_from_definition(workflow("wf", vec![command("main", "true")]));
    let started = tree
        .start_root(&mut id_source(), &mut new_definition_id, 1.0)
        .unwrap();
    tree.complete();
    let before = tree.clone();
    let facts = [PendingNodeFact {
        meta: started.facts[0].meta.clone(),
        timestamp: 2.0,
        fact: NodeFact::ExecutionCompleted,
    }];
    let outcome = tree.complete();
    assert_eq!(outcome, TransitionOutcome::AlreadyApplied);
    progress
        .commit_candidate_locked(CommitCandidate {
            execution_id: "00000000-0000-4000-8000-000000000001",
            revision: ExecutionTreeRevision::new(1),
            snapshot_before: &before,
            candidate: &tree,
            transition_outcome: outcome,
            facts: &facts,
        })
        .await
        .unwrap();
    assert_eq!(tree, before);
    assert_eq!(repository.saved.lock().unwrap().as_slice(), facts);
}

#[tokio::test]
async fn test_会話の再利用_停止の成否にかかわらず停止処理が終わってから同じsessionの在否を観測する()
{
    use super::super::test_helpers::{progress, singleton_start, Case, TREE};

    for case in [Case::Recoverable, Case::Live] {
        // Given
        let (tree, starts) = singleton_start();
        let stop = NewlyTerminalSession {
            node_execution_id: tree.node_executions[1].id.clone(),
            agent_session_id: "agent".into(),
        };
        let next = tree.node_executions.last().unwrap().id.clone();
        let (progress, gateway) = progress(tree, case);
        // When
        progress.spawn_session_stops(vec![stop]).await;
        progress
            .start_nodes_once(TREE, "/repo", starts)
            .await
            .unwrap();
        // Then
        assert_eq!(*gateway.process_calls.lock().unwrap(), ["stop", "presence"]);
        assert_eq!(*gateway.targets.lock().unwrap(), [next]);
    }
}

#[tokio::test]
async fn test_会話の再開_停止処理が終わってから同じsessionのプロセスを起こす() {
    use super::super::test_helpers::{progress, singleton_start, Case, TREE};

    // Given
    let (tree, _) = singleton_start();
    let first = tree.node_executions[1].id.clone();
    let stop = NewlyTerminalSession {
        node_execution_id: first.clone(),
        agent_session_id: "agent".into(),
    };
    let (progress, gateway) = progress(tree, Case::Recoverable);
    // When
    progress.spawn_session_stops(vec![stop]).await;
    progress
        .resume_session_process(TREE, &first, "agent")
        .await
        .unwrap();
    // Then
    assert_eq!(*gateway.process_calls.lock().unwrap(), ["stop", "resume"]);
    assert_eq!(*gateway.targets.lock().unwrap(), [first]);
}

#[tokio::test(start_paused = true)]
async fn test_会話の停止_正常終了でも異常終了でも同じ会話を待つ両方の呼び出しが進む() {
    use std::sync::atomic::Ordering;
    for panic in [false, true] {
        // Given
        let (progress, gateway) = super::super::test_helpers::lost_session();
        gateway.block_stop.store(true, Ordering::SeqCst);
        gateway.panic_stop.store(panic, Ordering::SeqCst);
        progress
            .spawn_session_stops(vec![NewlyTerminalSession {
                agent_session_id: "agent".into(),
                node_execution_id: NodeExecutionId::new("node".into()).unwrap(),
            }])
            .await;
        gateway.blocked.notified().await;
        // When
        let first = progress.wait_session_stop("agent");
        let second = progress.wait_session_stop("agent");
        tokio::pin!(first, second);
        let a = futures_util::poll!(&mut first);
        let b = futures_util::poll!(&mut second);
        gateway.release.notify_one();
        let completed = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(first, second)
        })
        .await;
        // Then
        assert!(a.is_pending() && b.is_pending());
        assert!(completed.is_ok());
        assert_eq!(
            gateway.process_calls.lock().unwrap().contains(&"stop"),
            !panic
        );
    }
}

#[tokio::test]
async fn test_commit排他_同一実行木で共有し不要なlockを保持し続けない() {
    // Given
    use super::super::test_helpers::{progress, singleton_start, Case};
    let (progress, _) = progress(singleton_start().0, Case::Live);
    let lock = progress.commit_lock("tree-a").await;
    let guard = lock.lock().await;
    let waiter = progress.commit_lock("tree-a").await;

    // When / Then
    assert!(Arc::ptr_eq(&lock, &waiter));
    assert!(waiter.try_lock().is_err());
    let other = progress.commit_lock("tree-b").await;
    assert!(other.try_lock().is_ok());
    let weak = Arc::downgrade(&lock);
    drop(guard);
    drop(lock);
    assert!(weak.upgrade().is_some());
    drop(waiter);
    assert!(weak.upgrade().is_none());
    let _next = progress.commit_lock("tree-b").await;
    let locks = progress.commit_locks.lock().await;
    assert_eq!(locks.len(), 1);
    assert!(locks.contains_key("tree-b"));
}
