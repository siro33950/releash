use super::*;
use crate::domain::workflow::entities::workflow_execution::{
    test_helpers::{id_source, new_definition_id},
    ExecutionTree, ExecutionTreeRestore,
};
use crate::domain::workflow::services::test_helpers::execution_id as id;
use crate::domain::workflow::{
    CommandSpec, NodeCompletion, NodeDefinition, NodeKind, Predicate, SchemaDef, SessionDelegate,
    SessionSpec, WorkflowDefinitionContent, WorkflowValue,
};
use crate::domain::workflow::{
    ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision, NodeCompletionSignal,
    NodeExecutionId, NodeFact, NodeSessionLaunch, PendingNodeFact,
};
use crate::usecase::workflow::NodeSessionService;
use std::sync::{Arc, Mutex};
const TREE: &str = "00000000-0000-4000-8000-000000000001";
struct Gateway {
    execution: Mutex<ExecutionTree>,
    calls: Mutex<Vec<&'static str>>,
    on_send: Mutex<Option<fn(&mut ExecutionTree)>>,
    conflicts: std::sync::atomic::AtomicUsize,
    fail: Option<&'static str>,
}

#[async_trait::async_trait]
impl NodeSessionService for Gateway {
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
    async fn stop(&self, _: &str, _: &NodeExecutionId) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn rollback(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn has_recoverable_conversation(&self, _: &str) -> Result<bool, WorkflowError> {
        unreachable!()
    }
    async fn resume(&self, session: &str, _: &NodeExecutionId) -> Result<(), WorkflowError> {
        assert_eq!(session, "agent");
        self.calls.lock().unwrap().push("restore");
        if self.fail == Some("restore") {
            return Err(WorkflowError::AgentSessionRejected("restore failed".into()));
        }
        Ok(())
    }
    async fn dispatch_continuation(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<(), WorkflowError> {
        let session = continuation.session_id();
        self.resume(session, continuation.origin().target()).await?;
        let child_execution_id = continuation.origin();
        let instruction = continuation.instruction();
        assert_eq!(session, "agent");
        assert_eq!(
            match child_execution_id {
                crate::domain::workflow::SessionContinuationOrigin::DelegateChild {
                    child, ..
                } => child.as_str(),
                _ => panic!("expected delegate continuation"),
            },
            "node-2"
        );
        let value: serde_json::Value =
            serde_json::from_str(instruction.split_once("\n\n").unwrap().1).unwrap();
        assert_eq!(value["child"]["ok"], false);
        self.calls.lock().unwrap().push("send");
        if self.fail == Some("send") {
            return Err(WorkflowError::AgentSessionRejected("send failed".into()));
        }
        if let Some(change) = self.on_send.lock().unwrap().take() {
            change(&mut self.execution.lock().unwrap());
        }
        Ok(())
    }
}
#[async_trait::async_trait]
impl ExecutionTreeRepository for Gateway {
    fn next_id(&self) -> ExecutionTreeId {
        unreachable!()
    }
    async fn append_start(&self, _: &[PendingNodeFact]) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn find(
        &self,
        _: &ExecutionTreeId,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        Ok(Some((
            self.execution.lock().unwrap().clone(),
            ExecutionTreeRevision::new(1),
        )))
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
        _: ExecutionTreeRevision,
        facts: &[PendingNodeFact],
    ) -> Result<ExecutionTreeRevision, WorkflowError> {
        self.calls.lock().unwrap().push("commit");
        if self.fail == Some("commit") {
            return Err(WorkflowError::technical("commit failed"));
        }
        let mut execution = self.execution.lock().unwrap();
        if self
            .conflicts
            .try_update(
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
                |count| count.checked_sub(1),
            )
            .is_ok()
        {
            execution
                .record_node_display_command(&id("node-1"), "codex".into(), None, None, 8.0)
                .unwrap();
            return Err(WorkflowError::Conflict("changed before commit".into()));
        }
        assert_eq!(facts.len(), 1);
        let injection = execution
            .pending_delegate_injection(&facts[0].meta.node_execution_id)
            .unwrap();
        assert_eq!(
            facts[0].fact,
            NodeFact::DelegateResultInjected(injection.child_execution_id.clone())
        );
        execution
            .record_delegate_injected(&injection, facts[0].timestamp)
            .unwrap()
            .unwrap();
        Ok(ExecutionTreeRevision::new(2))
    }
}

fn fixture(fail: Option<&'static str>) -> (std::sync::Arc<Gateway>, DelegateInjection) {
    let workflow = WorkflowDefinitionContent {
        name: "test".into(),
        description: "test".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Session(SessionSpec {
                    provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                    ..Default::default()
                }),
                artifact: Some("result".into()),
                completion: NodeCompletion {
                    require: None,
                    delegate: Some(SessionDelegate {
                        child: "check".into(),
                        inputs: vec![],
                        when: Predicate::Ref("child.ok".into()),
                        max_iterations: 2,
                    }),
                },
                ..Default::default()
            },
            NodeDefinition {
                name: "check".into(),
                kind: NodeKind::Command(CommandSpec {
                    command: "check".into(),
                    env: Default::default(),
                }),
                ..Default::default()
            },
        ],
        schemas: [(
            "result".into(),
            SchemaDef::Object {
                properties: Default::default(),
                required: Default::default(),
            },
        )]
        .into(),
        ..Default::default()
    }
    .load(&mut new_definition_id)
    .unwrap();
    let mut execution =
        ExecutionTree::restore_runtime(ExecutionTreeRestore::started(TREE.into(), workflow));
    let mut ids = id_source();
    execution
        .start_root(&mut ids, &mut new_definition_id, 1.0)
        .unwrap();
    let parent = execution.node_executions[0].id.clone();
    execution
        .attach_prepared_session(
            &crate::domain::workflow::entities::workflow_execution::test_helpers::prepared_for_node(
                &execution,
                &parent,
                "agent".into(),
            ),
            1.0,
        )
        .unwrap();
    submit(&mut execution, &mut ids, 2.0);
    execution.record_node_completion_signal(&parent, NodeCompletionSignal::Stop, 3.0);
    let child = execution.node_executions.last().unwrap().id.clone();
    execution.record_pending_result(
        &child,
        None,
        Some(WorkflowValue::Object(
            [("ok".into(), WorkflowValue::Boolean(false))].into(),
        )),
        None,
        None,
        4.0,
    );
    execution.complete_test_leaf(&child, &mut ids, 4.0).unwrap();
    let injection = execution.pending_delegate_injection(&parent).unwrap();
    (
        std::sync::Arc::new(Gateway {
            execution: Mutex::new(execution),
            calls: Mutex::new(Vec::new()),
            fail,
            on_send: Mutex::new(None),
            conflicts: Default::default(),
        }),
        injection,
    )
}

#[tokio::test]
async fn test_delegate_復元と注入が成功した後に事実化し注入済みなら何もしない() {
    // Given
    let (gateway, injection) = fixture(None);
    let usecase = continuation(gateway.clone());
    // When
    assert!(usecase
        .continue_delegate(TREE, &injection)
        .await
        .unwrap()
        .is_some());
    assert!(usecase
        .continue_delegate(TREE, &injection)
        .await
        .unwrap()
        .is_none());
    // Then
    assert_eq!(
        *gateway.calls.lock().unwrap(),
        ["restore", "send", "commit"]
    );
    assert!(gateway
        .execution
        .lock()
        .unwrap()
        .pending_delegate_injections()
        .is_empty());
}

#[tokio::test]
async fn test_delegate_復元と注入と保存の失敗を呼び出し元へ返す() {
    for (fail, expected) in [
        ("restore", vec!["restore"]),
        ("send", vec!["restore", "send"]),
        ("commit", vec!["restore", "send", "commit"]),
    ] {
        // Given
        let (gateway, injection) = fixture(Some(fail));
        // When
        let result = continuation(gateway.clone())
            .continue_delegate(TREE, &injection)
            .await;
        // Then
        assert!(result.is_err());
        assert_eq!(*gateway.calls.lock().unwrap(), expected);
        assert_eq!(
            gateway
                .execution
                .lock()
                .unwrap()
                .pending_delegate_injections(),
            [injection]
        );
    }
}

fn continuation(gateway: Arc<Gateway>) -> ExecutionProgressUsecase {
    let mut progress = crate::usecase::workflow::test_helpers::test_progress(
        gateway.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
        Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
    );
    progress.sessions = gateway;
    progress
}

fn submit(execution: &mut ExecutionTree, ids: &mut dyn FnMut() -> NodeExecutionId, timestamp: f64) {
    let parent = &id("node-1");
    let output = crate::domain::workflow::entities::workflow_execution::SubmittedOutput::validate(
        execution.workflow_definition().unwrap(),
        &execution.node_execution(parent).unwrap().definition_id,
        "result".into(),
        WorkflowValue::Object(Default::default()),
        &[],
    )
    .unwrap();
    execution
        .accept_submission(
            parent,
            "main".into(),
            1,
            Some("agent".into()),
            Some(output),
            ids,
            &mut new_definition_id,
            timestamp,
        )
        .unwrap()
        .unwrap();
}

fn submit_again(execution: &mut ExecutionTree) {
    submit(execution, &mut || id("node-3"), 10.0);
}

#[tokio::test]
async fn test_delegate_送付中の変更と末尾競合を保持し再送せず次の提出を受理する() {
    for during_send in [true, false] {
        // Given
        let (gateway, injection) = fixture(None);
        if during_send {
            *gateway.on_send.lock().unwrap() = Some(|execution| {
                execution
                    .record_node_display_command(&id("node-1"), "codex".into(), None, None, 8.0)
                    .unwrap();
            });
        } else {
            gateway
                .conflicts
                .store(2, std::sync::atomic::Ordering::SeqCst);
        }
        let usecase = continuation(gateway.clone());
        // When
        usecase.continue_delegate(TREE, &injection).await.unwrap();
        // Then
        let mut execution = gateway.execution.lock().unwrap();
        assert_eq!(
            execution
                .node_execution(&id("node-1"))
                .unwrap()
                .display_command
                .as_deref(),
            Some("codex")
        );
        submit_again(&mut execution);
        let calls = gateway.calls.lock().unwrap();
        assert_eq!(calls.iter().filter(|call| **call == "send").count(), 1);
        assert_eq!(
            calls.iter().filter(|call| **call == "commit").count(),
            if during_send { 1 } else { 3 }
        );
    }
}

#[tokio::test]
async fn test_delegate_送付後に注入済みまたは対象変更または中止なら保存しない() {
    for change in [0, 1, 2] {
        // Given
        let (gateway, injection) = fixture(None);
        *gateway.on_send.lock().unwrap() = Some(match change {
            0 => |execution| {
                let injection = execution.pending_delegate_injection(&id("node-1")).unwrap();
                execution
                    .record_delegate_injected(&injection, 8.0)
                    .unwrap()
                    .unwrap();
            },
            1 => |execution| {
                let injection = execution.pending_delegate_injection(&id("node-1")).unwrap();
                execution
                    .record_delegate_injected(&injection, 8.0)
                    .unwrap()
                    .unwrap();
                submit_again(execution);
                execution.record_node_completion_signal(
                    &id("node-1"),
                    NodeCompletionSignal::Stop,
                    10.0,
                );
                execution.record_pending_result(
                    &id("node-3"),
                    None,
                    Some(WorkflowValue::Object(
                        [("ok".into(), WorkflowValue::Boolean(false))].into(),
                    )),
                    None,
                    None,
                    11.0,
                );
                execution
                    .complete_test_leaf(&id("node-3"), &mut || id("unused"), 11.0)
                    .unwrap();
                assert_eq!(
                    execution
                        .pending_delegate_injection(&id("node-1"))
                        .unwrap()
                        .child_execution_id,
                    "node-3"
                );
            },
            _ => |execution| {
                execution.archive(8.0);
            },
        });
        let usecase = continuation(gateway.clone());
        // When
        assert!(usecase
            .continue_delegate(TREE, &injection)
            .await
            .unwrap()
            .is_none());
        // Then
        assert_eq!(*gateway.calls.lock().unwrap(), ["restore", "send"]);
    }
}

#[tokio::test]
async fn test_委任_競合中の失敗を委任操作とnodeに記録する() {
    // Given
    let (gateway, injection) = fixture(None);
    gateway
        .conflicts
        .store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    let mut usecase = continuation(gateway.clone());
    usecase.retrying = retrying;
    // When
    let operation = usecase.continue_delegate(TREE, &injection);
    tokio::pin!(operation);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            tokio::select! {
                result = &mut operation => panic!("unexpected completion: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
            let records = store.records("node-1");
            if let Some(record) = records.first() {
                // Then
                assert_eq!(record.record.operation, "workflow_delegate_injection");
                assert_eq!(record.record.target, "node-1");
                break;
            }
        }
    })
    .await
    .unwrap();
}
