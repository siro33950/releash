use crate::adaptor::gateway::workflow::node_session_boundary::WorkflowAgentSessionPort;
use crate::adaptor::gateway::workflow::node_session_boundary::WorkflowSessionLaunchConfig;
use crate::domain::workflow::WorkflowError;
use crate::domain::workflow::{
    ChildEntry, ExecutionParentRef, ExecutionTreeLaunch, NodeDefinition, NodeDefinitionId,
    NodeExecutionId, NodeFact, NodeFactMeta, NodeKind, NodeKindName, PendingNodeFact, SequenceSpec,
    StartedFact, TreeRootFact, WorkflowDefinitionContent,
};
use std::sync::Arc;
pub const TREE: &str = "00000000-0000-4000-8000-00000000e001";
pub fn definition() -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "wf".to_string(),
        description: String::new(),
        schemas: Default::default(),
        nodes: vec![
            NodeDefinition {
                name: "a".to_string(),
                ..NodeDefinition::default()
            },
            NodeDefinition {
                name: "run".to_string(),
                kind: NodeKind::Command(crate::domain::workflow::CommandSpec {
                    command: "true".to_string(),
                    env: [(
                        crate::domain::workflow::EnvironmentVariableName::new("DOC").unwrap(),
                        crate::domain::workflow::InputParameterRef::new("document").unwrap(),
                    )]
                    .into_iter()
                    .collect(),
                }),
                input: vec![crate::domain::workflow::InputParam {
                    name: "document".to_string(),
                    contract: None,
                }],
                ..NodeDefinition::default()
            },
            NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Sequence(SequenceSpec {
                    entry: None,
                    children: vec![ChildEntry::reference("a"), ChildEntry::reference("run")],
                }),
                ..NodeDefinition::default()
            },
        ],
        entry: "main".to_string(),
    }
}
pub fn node_started(
    node_execution_id: &str,
    node_name: &str,
    kind: NodeKindName,
    parent: Option<ExecutionParentRef>,
    timestamp: f64,
) -> PendingNodeFact {
    let mut index = 0;
    let workflow = definition()
        .load(&mut || {
            index += 1;
            NodeDefinitionId::new(format!("00000000-0000-4000-8000-{index:012x}")).unwrap()
        })
        .unwrap();
    let definition_id = workflow.ids_by_display_name(node_name).pop().unwrap();
    let root = parent.is_none().then(|| {
        Box::new(TreeRootFact {
            repository_root: None,
            workspace_identity: "/repo".into(),
            worktree_path: "/repo".into(),
            request: "please".into(),
            workflow_name: workflow.name().into(),
            definition: Some(workflow),
            launched_as: ExecutionTreeLaunch::Workflow,
        })
    });
    PendingNodeFact {
        meta: NodeFactMeta {
            tree_id: TREE.into(),
            node_execution_id: NodeExecutionId::new(node_execution_id.into()).unwrap(),
            node_name: node_name.into(),
            kind,
            attempt: 1,
            parent_id: parent.as_ref().map(|parent| parent.parent_id.clone()),
        },
        timestamp,
        fact: NodeFact::Started(StartedFact {
            definition_id,
            worktree: None,
            parent,
            root,
        }),
    }
}

pub const PREDICATE_ROUTING: &str = include_str!("fixtures/valid/predicate-routing.yml");
pub const NESTED_PREDICATE: &str = "{and: [passed, {or: [clean, skipped]}]}";
pub fn predicate_yaml(on: &str) -> String {
    PREDICATE_ROUTING.replace(NESTED_PREDICATE, on)
}

use crate::adaptor::gateway::workflow::node_session_boundary::NodeSessionInfo;
pub const EFFECT_AGENT_SESSION_ID: &str = "agent-session-effect-test";

pub struct RecordingWorkflowAgentSessions {
    pub stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub prepare_calls: Arc<std::sync::Mutex<Vec<(String, String, WorkflowSessionLaunchConfig)>>>,
    pub provider_running_checks: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub recovery_fails: Arc<std::sync::atomic::AtomicBool>,
    pub failing_agent_session_id: String,
}

#[async_trait::async_trait]
impl WorkflowAgentSessionPort for RecordingWorkflowAgentSessions {
    async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
        Ok(true)
    }

    async fn prepare_workflow_agent_session(
        &self,
        _workspace_worktree_path: &str,
        _worktree_path: &str,
        config: WorkflowSessionLaunchConfig,
        workflow_execution_id: &str,
        node_execution_id: &str,
        _initial_instruction: &str,
    ) -> Result<NodeSessionInfo, WorkflowError> {
        self.prepare_calls.lock().unwrap().push((
            workflow_execution_id.to_string(),
            node_execution_id.to_string(),
            config,
        ));
        Ok(NodeSessionInfo {
            id: EFFECT_AGENT_SESSION_ID.to_string(),
        })
    }

    async fn activate_workflow_agent_session(
        &self,
        _node_session_id: &str,
        _node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }

    async fn confirm_workflow_agent_session_attachment(
        &self,
        _node_session_id: &str,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }

    async fn dispatch_continuation(
        &self,
        _node_session_id: &str,
        _child_execution_id: &str,
        _instruction: &str,
    ) -> Result<(), WorkflowError> {
        panic!("unexpected delegate continuation")
    }

    async fn recover_workflow_agent_session_provider(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.provider_running_checks
            .lock()
            .unwrap()
            .push((node_execution_id.to_string(), node_session_id.to_string()));
        if self
            .recovery_fails
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(WorkflowError::AgentSessionRejected(
                "intentional provider recovery failure".to_string(),
            ));
        }
        Ok(())
    }

    async fn stop_agent_session_for_terminal_node_preserving_checkpoint(
        &self,
        node_session_id: &str,
        node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        self.stop_calls
            .lock()
            .unwrap()
            .push((node_execution_id.to_string(), node_session_id.to_string()));
        if node_session_id == self.failing_agent_session_id {
            return Err(WorkflowError::AgentSessionRejected(
                "intentional stop failure".to_string(),
            ));
        }
        Ok(())
    }

    async fn rollback_workflow_agent_session(
        &self,
        _node_session_id: &str,
        _node_execution_id: &str,
    ) -> Result<(), WorkflowError> {
        Ok(())
    }
}

#[derive(Clone)]
pub struct ConfiguredWorktreeGateway {
    repository: std::sync::Arc<crate::usecase::git_usecase::GitUsecase>,
    repo_paths: Vec<String>,
}

impl ConfiguredWorktreeGateway {
    pub fn new(
        repository: std::sync::Arc<crate::usecase::git_usecase::GitUsecase>,
        repo_paths: Vec<String>,
    ) -> Self {
        Self {
            repository,
            repo_paths,
        }
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::ManagedWorktreeService for ConfiguredWorktreeGateway {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<String, crate::domain::workflow::WorkflowError> {
        super::worktree_gateway::canonicalize_managed_worktree_path_inner(
            &self.repository,
            self.repo_paths.clone(),
            worktree_path.to_string(),
        )
    }
}

pub fn parse_workflow_yaml(source: &str) -> Result<WorkflowDefinitionContent, serde_saphyr::Error> {
    serde_saphyr::from_str::<super::schema::WorkflowDefinitionYaml>(source)
        .map(super::schema::WorkflowDefinitionYaml::into_content)
}
