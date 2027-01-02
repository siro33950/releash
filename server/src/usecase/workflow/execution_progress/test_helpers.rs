use super::ExecutionProgressUsecase;
use crate::domain::workflow as wf;
use crate::domain::workflow::{
    ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision, NodeFact, NodeSessionLaunch,
    PendingNodeFact,
};
use crate::domain::workflow::{NodeExecutionId, WorkflowError};
use crate::test_support::agent_session::conversation_after_stop;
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
    pub(crate) created: Mutex<Vec<String>>,
    pub(crate) presence_targets: Mutex<Vec<(NodeExecutionId, Option<String>)>>,
    pub(crate) stopped: Mutex<Vec<NodeExecutionId>>,
    pub(crate) missing: Mutex<Option<String>>,
    pub(crate) observed: Mutex<Vec<String>>,
    pub(crate) instructions: Mutex<Vec<String>>,
    pub(crate) competing_restart: AtomicBool,
    pub(crate) read_error: Mutex<Option<WorkflowError>>,
    pub(crate) reads: std::sync::atomic::AtomicUsize,
    pub(crate) prompt_busy: AtomicBool,
    pub(crate) retry_failure: AtomicBool,
    pub(crate) panic_stop: AtomicBool,
    pub(crate) block_stop: AtomicBool,
    pub(crate) blocked: tokio::sync::Notify,
    pub(crate) release: tokio::sync::Notify,
    pub(crate) fail_prepare: AtomicBool,
    execution: Mutex<ExecutionTree>,
    started_prompts: std::collections::BTreeMap<wf::PromptPath, String>,
    case: Case,
    pub(crate) facts: Mutex<Vec<PendingNodeFact>>,
    pub(crate) process_calls: Mutex<Vec<&'static str>>,
    pub(crate) calls: Mutex<Vec<&'static str>>,
    pub(crate) targets: Mutex<Vec<NodeExecutionId>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Case {
    Live,
    Displaced,
    StillLive,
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
        if self.retry_failure.load(Ordering::SeqCst) {
            if self.calls.lock().unwrap().len() == 1 {
                return Err(WorkflowError::Technical(
                    crate::domain::failure::TechnicalFailure {
                        nature: crate::domain::failure::TechnicalFailureNature::Transient,
                        message: "first failure".into(),
                    }
                    .into(),
                ));
            }
            self.blocked.notify_one();
            self.release.notified().await;
            return Err(WorkflowError::technical("last failure"));
        }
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
    async fn stop(&self, session: &str, source: &NodeExecutionId) -> Result<(), WorkflowError> {
        assert_eq!(session, "agent");
        if self.block_stop.load(Ordering::SeqCst) {
            self.blocked.notify_one();
            self.release.notified().await;
        }
        tokio::task::yield_now().await;
        assert!(!self.panic_stop.load(Ordering::SeqCst), "stop panic");
        self.stopped.lock().unwrap().push(source.clone());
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
    async fn find_started_prompts<'a>(
        &self,
        tree: &'a crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    ) -> Result<crate::domain::workflow::StartedPrompts<'a>, WorkflowError> {
        if self.prompt_busy.swap(false, Ordering::SeqCst) {
            return Err(WorkflowError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Transient,
                    message: "prompt read busy".into(),
                }
                .into(),
            ));
        }
        tree.started_prompts(self.started_prompts.clone())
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
        self.reads.fetch_add(1, Ordering::SeqCst);
        if let Some(error) = self.read_error.lock().unwrap().take() {
            return Err(error);
        }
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
        if self.competing_restart.swap(false, Ordering::SeqCst) {
            use wf::entities::workflow_execution::AttemptRestartGrounds;
            let node = tree.node_executions()[0].id.clone();
            tree.restart_attempt(
                &node,
                AttemptRestartGrounds::UnresumableSession {
                    presence: wf::NodeProcessPresence::ConfirmedAbsent,
                    continuity:
                        crate::domain::agent_session::ConversationContinuity::ConversationLost,
                },
                NodeExecutionId::new("manual".into()).unwrap(),
                2.,
            )?;
            return Err(WorkflowError::Conflict("head advanced".into()));
        }
        let mut saved = self.facts.lock().unwrap();
        for record in facts {
            if matches!(record.fact, NodeFact::RetryRequested) {
                tree.request_node_retry(&record.meta.node_execution_id, record.timestamp);
            }
            tree.record_replayed_fact(&wf::NodeFactRecord {
                meta: record.meta.clone(),
                fact: record.fact.clone(),
                seq: saved.len() as i64 + 1,
                timestamp_ms: (record.timestamp * 1000.) as i64,
            });
            saved.push(record.clone());
            if let NodeFact::Started(start) = &record.fact {
                tree.replay_started_fact(&record.meta, start, record.timestamp)
                    .unwrap();
            }
        }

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
        if self.case == Case::Displaced {
            return Ok(self
                .created
                .lock()
                .unwrap()
                .iter()
                .any(|created| created == path));
        }
        Ok(self.missing.lock().unwrap().as_deref() != Some(path))
    }
    async fn ensure_created(
        &self,
        _: &str,
        worktree: &wf::IsolatedWorktree,
    ) -> Result<(), WorkflowError> {
        self.created.lock().unwrap().push(worktree.path.clone());
        Ok(())
    }
}

impl wf::NodeProcessReader for Gateway {
    fn presence(
        &self,
        _: &str,
        node: &wf::NodeExecutionId,
        _: wf::NodeKindName,
        session: Option<&str>,
    ) -> Result<wf::NodeProcessPresence, WorkflowError> {
        self.presence_targets
            .lock()
            .unwrap()
            .push((node.clone(), session.map(str::to_owned)));
        let mut calls = self.process_calls.lock().unwrap();
        calls.push("presence");
        Ok(
            if matches!(self.case, Case::Live | Case::StillLive)
                || (self.case == Case::Displaced && !calls.contains(&"stop"))
            {
                wf::NodeProcessPresence::Live
            } else {
                wf::NodeProcessPresence::ConfirmedAbsent
            },
        )
    }
}

pub(crate) fn singleton_start() -> (ExecutionTree, Vec<NodeStart>) {
    session_loop(false)
}

pub(crate) fn session_loop(isolated: bool) -> (ExecutionTree, Vec<NodeStart>) {
    let mut agent = fixture::codex_session("agent");
    let wf::NodeKind::Session { spec, .. } = &mut agent.kind else {
        unreachable!()
    };
    spec.prompts.user = vec!["implement".into()];
    let mut child = wf::SequenceChild {
        approval: false,
        isolated,
        name: "agent".into(),
        inputs: vec![],
        lifetime: Some(wf::SessionLifetime::Singleton),
        loop_guard: None,
        next: crate::domain::workflow::Next::To(crate::domain::workflow::Target::Exit),
    };
    agent.input.push(wf::InputParam {
        name: "context".into(),
        contract: None,
    });
    child.inputs.push((
        "context".into(),
        wf::value_objects::ValueRef::new("request"),
    ));
    child.next = wf::Next::To(wf::Target::Node("agent".into()));
    let workflow = fixture::workflow("loop", vec![fixture::sequence("main", vec![child]), agent])
        .load(&mut new_definition_id)
        .unwrap();
    let mut restore = ExecutionTreeRestore::started(TREE.into(), workflow);
    restore.repository_root = Some("/repo".into());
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
        .record_provider_stop(
            &first,
            conversation_after_stop("agent"),
            &mut ids,
            &mut new_definition_id,
            2.,
        )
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
    progress_with_prompts(
        tree,
        case,
        [(
            wf::PromptPath::new("implement").unwrap(),
            "implement now".into(),
        )]
        .into(),
    )
}

pub(crate) fn progress_with_prompts(
    tree: ExecutionTree,
    case: Case,
    started_prompts: std::collections::BTreeMap<wf::PromptPath, String>,
) -> (ExecutionProgressUsecase, Arc<Gateway>) {
    let gateway = Arc::new(Gateway {
        execution: Mutex::new(tree),
        started_prompts,
        created: Mutex::default(),
        presence_targets: Mutex::default(),
        stopped: Mutex::default(),
        missing: Mutex::new((case == Case::Missing).then(|| "/repo".into())),
        observed: Mutex::default(),
        instructions: Mutex::default(),
        competing_restart: Default::default(),
        read_error: Default::default(),
        reads: Default::default(),
        prompt_busy: Default::default(),
        retry_failure: Default::default(),
        panic_stop: Default::default(),
        block_stop: Default::default(),
        blocked: Default::default(),
        release: Default::default(),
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

pub(crate) fn lost_session() -> (ExecutionProgressUsecase, Arc<Gateway>) {
    let mut agent = fixture::codex_session("main");
    let wf::NodeKind::Session { spec, .. } = &mut agent.kind else {
        unreachable!()
    };
    spec.prompts.user = vec!["implement".into()];
    let definition = fixture::workflow("wf", vec![agent])
        .load(&mut new_definition_id)
        .unwrap();
    let mut restore = ExecutionTreeRestore::started(TREE.into(), definition);
    restore.worktree_path = "/repo".into();
    let mut tree = ExecutionTree::restore_runtime(restore);
    tree.start_root(&mut id_source(), &mut new_definition_id, 1.)
        .unwrap();
    let node = tree.node_executions[0].id.clone();
    tree.attach_prepared_session(&prepared_for_node(&tree, &node, "agent".into()), 1.5)
        .unwrap();
    progress(tree, Case::Lost)
}

pub(crate) async fn stop_daemon(progress: &ExecutionProgressUsecase) {
    progress
        .daemon
        .stop(crate::domain::daemon::StopRequest::Exit { code: 0 })
        .await;
}

#[async_trait::async_trait]
impl wf::ExecutionTreeArchiveRepository for Gateway {
    async fn location(&self, id: &str) -> Result<wf::ExecutionTreeArchiveCandidate, WorkflowError> {
        Ok(wf::ExecutionTreeArchiveCandidate {
            execution_id: id.into(),
            worktree_path: "/repo".into(),
            workspace_identity: "/repo".into(),
            repository_root: None,
        })
    }
    fn worktree_identity(&self, path: &str) -> Result<String, WorkflowError> {
        Ok(crate::domain::git::normalize_repo_path(path))
    }
    async fn record_repository_root(&self, _: &str, _: &str, _: f64) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn candidate_page(
        &self,
        _: Option<&str>,
    ) -> Result<Vec<wf::ExecutionTreeArchiveCandidate>, WorkflowError> {
        unreachable!()
    }

    async fn worktree_target_page(
        &self,
        _: &str,
        _: Option<&str>,
    ) -> Result<Vec<wf::ExecutionTreeArchiveCandidate>, WorkflowError> {
        unreachable!()
    }
    async fn archive(
        &self,
        execution_id: &wf::ExecutionTreeId,
        archived_at: f64,
    ) -> Result<(), WorkflowError> {
        let mut tree = self.execution.lock().unwrap();
        assert_eq!(tree.id, execution_id.as_str());
        tree.archive(archived_at).unwrap();
        Ok(())
    }

    async fn restore(
        &self,
        execution_id: &wf::ExecutionTreeId,
        _restored_at: f64,
    ) -> Result<(), WorkflowError> {
        let mut tree = self.execution.lock().unwrap();
        assert_eq!(tree.id, execution_id.as_str());
        tree.restore_archive().unwrap();
        Ok(())
    }
}
