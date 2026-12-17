use super::ExecutionProgressUsecase;
use crate::domain::workflow as wf;
use crate::domain::workflow::{
    ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision, NodeFact, NodeSessionLaunch,
    PendingNodeFact,
};
use crate::domain::workflow::{NodeExecutionId, WorkflowError};
use crate::usecase::workflow::NodeSessionService;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wf::entities::workflow_execution::{
    test_helpers::{
        definition_fixture as fixture, id_source, new_definition_id, prepared_for_node,
        prepared_session,
    },
    ExecutionAdvanceDecision, ExecutionTree, ExecutionTreeRestore, NodeStart, SessionContinuation,
};

pub(crate) const TREE: &str = "00000000-0000-4000-8000-000000000001";

pub(crate) struct Gateway {
    pub(crate) missing: Mutex<Option<String>>,
    pub(crate) observed: Mutex<Vec<String>>,
    pub(crate) instructions: Mutex<Vec<String>>,
    fail_prepare: AtomicBool,
    execution: Mutex<ExecutionTree>,
    case: Case,
    pub(crate) facts: Mutex<Vec<PendingNodeFact>>,
    pub(crate) process_calls: Mutex<Vec<&'static str>>,
    pub(crate) calls: Mutex<Vec<&'static str>>,
    pub(crate) targets: Mutex<Vec<NodeExecutionId>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Case {
    Live,
    Recoverable,
    Lost,
    Missing,
    Error,
}
#[async_trait::async_trait]
impl NodeSessionService for Gateway {
    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<crate::domain::workflow::PreparedNodeSession, WorkflowError> {
        self.calls.lock().unwrap().push("prepare");
        self.instructions
            .lock()
            .unwrap()
            .push(launch.initial_instruction().to_owned());
        if self.fail_prepare.load(Ordering::SeqCst) {
            return Err(WorkflowError::technical("preparation failed"));
        }
        Ok(prepared_session(launch, "fresh".into()))
    }
    async fn activate(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        self.calls.lock().unwrap().push("activate");
        Ok(())
    }
    async fn stop(&self, session: &str, _: &NodeExecutionId) -> Result<(), WorkflowError> {
        assert_eq!(session, "agent");
        tokio::task::yield_now().await;
        self.process_calls.lock().unwrap().push("stop");
        if self.case == Case::Live {
            return Err(WorkflowError::technical("stop failed"));
        }
        Ok(())
    }
    async fn rollback(
        &self,
        _: &crate::domain::workflow::PreparedNodeSession,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn has_recoverable_conversation(&self, _: &str) -> Result<bool, WorkflowError> {
        if self.case == Case::Error {
            return Err(WorkflowError::technical("observation failed"));
        }
        Ok(self.case != Case::Lost)
    }

    async fn resume(&self, session: &str, node: &NodeExecutionId) -> Result<(), WorkflowError> {
        assert_eq!(session, "agent");
        self.process_calls.lock().unwrap().push("resume");
        self.targets.lock().unwrap().push(node.clone());
        Ok(())
    }
    async fn dispatch_continuation(&self, c: &SessionContinuation) -> Result<(), WorkflowError> {
        assert_eq!(c.session_id(), "agent");
        assert!(self.facts.lock().unwrap().iter().any(|f| matches!(
            f.fact,
            NodeFact::SessionInherited(_)
        ) && &f.meta.node_execution_id
            == c.node_execution_id()));
        self.targets
            .lock()
            .unwrap()
            .push(c.node_execution_id().clone());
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
        let mut tree = self.execution.lock().unwrap();
        for record in facts {
            if let NodeFact::Started(start) = &record.fact {
                tree.replay_started_fact(&record.meta, start, record.timestamp)
                    .unwrap();
            }
        }
        self.facts.lock().unwrap().extend_from_slice(facts);
        Ok(ExecutionTreeRevision::new(2))
    }
}
#[async_trait::async_trait]
impl wf::IsolatedWorktreeService for Gateway {
    async fn repository_root(&self, path: &str) -> Result<String, WorkflowError> {
        Ok(path.into())
    }
    async fn exists(&self, path: &str) -> Result<bool, crate::domain::failure::TechnicalFailure> {
        self.observed.lock().unwrap().push(path.into());
        Ok(self.missing.lock().unwrap().as_deref() != Some(path))
    }
    async fn ensure_created(&self, _: &str, _: &wf::IsolatedWorktree) -> Result<(), WorkflowError> {
        Ok(())
    }
}

impl wf::NodeProcessReader for Gateway {
    fn presence(
        &self,
        _: &str,
        _: &wf::NodeExecutionId,
        _: wf::NodeKindName,
        _: Option<&str>,
    ) -> Result<wf::NodeProcessPresence, WorkflowError> {
        self.process_calls.lock().unwrap().push("presence");
        Ok(if self.case == Case::Live {
            wf::NodeProcessPresence::Live
        } else {
            wf::NodeProcessPresence::ConfirmedAbsent
        })
    }
}

pub(crate) fn singleton_start() -> (ExecutionTree, Vec<NodeStart>) {
    let mut agent = fixture::codex_session("agent");
    let wf::NodeKind::Session(spec) = &mut agent.kind else {
        unreachable!()
    };
    spec.facets.instruction = Some("implement".into());
    spec.lifetime = wf::value_objects::SessionLifetime::Singleton;
    let mut child = wf::ChildEntry::reference("agent");
    agent.input.push(wf::InputParam {
        name: "context".into(),
        contract: None,
    });
    child.inputs.push((
        "context".into(),
        wf::value_objects::InputSourceRef::new("request"),
    ));
    child.rules = Some(vec![wf::Rule::Next("agent".into())]);
    let workflow = fixture::workflow("loop", vec![fixture::sequence("main", vec![child]), agent])
        .load(&mut new_definition_id)
        .unwrap();
    let mut restore = ExecutionTreeRestore::started(TREE.into(), workflow);
    restore.request = Some("current request".into());
    restore.worktree_path = "/repo".into();
    let mut tree = ExecutionTree::restore_runtime(restore);
    let mut ids = id_source();
    tree.start_root(&mut ids, &mut new_definition_id, 1.0)
        .unwrap();
    let first = tree.node_executions.last().unwrap().id.clone();
    tree.attach_prepared_session(&prepared_for_node(&tree, &first, "agent".into()), 1.5)
        .unwrap();
    tree.record_pending_result(&first, Some("done".into()), None, None, None, 1.6);
    tree.record_node_completion_signal(&first, wf::NodeCompletionSignal::Submit, 1.7);
    let ExecutionAdvanceDecision::StartNodes(starts) = tree
        .record_provider_stop(&first, "agent", &mut ids, &mut new_definition_id, 2.)
        .unwrap()
        .advance
        .unwrap()
    else {
        panic!("expected singleton")
    };
    (tree, starts)
}

pub(crate) fn progress(
    tree: ExecutionTree,
    case: Case,
) -> (ExecutionProgressUsecase, Arc<Gateway>) {
    let gateway = Arc::new(Gateway {
        execution: Mutex::new(tree),
        missing: Mutex::new((case == Case::Missing).then(|| "/repo".into())),
        observed: Mutex::default(),
        instructions: Mutex::default(),
        fail_prepare: AtomicBool::new(false),
        case,
        facts: Mutex::default(),
        process_calls: Mutex::default(),
        calls: Mutex::default(),
        targets: Mutex::default(),
    });
    let mut progress = crate::usecase::workflow::test_helpers::test_progress(
        gateway.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
        gateway.clone(),
    );
    let facets = Arc::new(crate::usecase::workflow::test_helpers::FakeFacetRepository::default());
    facets.facets.lock().unwrap().insert(
        (wf::FacetKind::Instruction, "implement".into()),
        "implement now".into(),
    );
    progress.facets = facets;
    progress.sessions = gateway.clone();
    progress.processes = gateway.clone();
    (progress, gateway)
}

pub(crate) async fn fail_preparation(
    progress: &ExecutionProgressUsecase,
    gateway: &Gateway,
    starts: Vec<NodeStart>,
) {
    gateway.fail_prepare.store(true, Ordering::SeqCst);
    progress
        .start_nodes_once(TREE, "/repo", starts)
        .await
        .unwrap();
    gateway.fail_prepare.store(false, Ordering::SeqCst);
    let facts = gateway.facts.lock().unwrap();
    assert!(facts.iter().any(|record| {
        matches!(&record.fact, NodeFact::RuntimeFailureObserved(f) if f.reason.contains("preparation failed"))
    }));
}
