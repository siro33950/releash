use crate::domain::workflow::entities::workflow_execution::{
    test_helpers::prepared_session, SessionContinuation,
};
use crate::domain::workflow::{NodeSessionLaunch, PreparedNodeSession};
use crate::domain::workflow::{WorkflowDefinitionContent, WorkflowError};
use crate::usecase::workflow::NodeSessionService;
use std::sync::Arc;
pub const PREDICATE_ROUTING: &str = include_str!("fixtures/valid/predicate-routing.yml");
pub const NESTED_PREDICATE: &str = "{and: [passed, {or: [clean, skipped]}]}";
pub fn predicate_yaml(on: &str) -> String {
    PREDICATE_ROUTING.replace(NESTED_PREDICATE, on)
}

pub const EFFECT_AGENT_SESSION_ID: &str = "agent-session-effect-test";

pub struct RecordingWorkflowAgentSessions {
    pub stop_calls: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub prepare_calls: Arc<std::sync::Mutex<Vec<NodeSessionLaunch>>>,
    pub provider_running_checks: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    pub recovery_fails: Arc<std::sync::atomic::AtomicBool>,
    pub failing_agent_session_id: String,
}

#[async_trait::async_trait]
impl NodeSessionService for RecordingWorkflowAgentSessions {
    async fn has_recoverable_conversation(&self, _id: &str) -> Result<bool, WorkflowError> {
        Ok(true)
    }

    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<PreparedNodeSession, WorkflowError> {
        self.prepare_calls.lock().unwrap().push(launch.clone());
        Ok(prepared_session(launch, EFFECT_AGENT_SESSION_ID.to_owned()))
    }

    async fn activate(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
        Ok(())
    }

    async fn dispatch_continuation(&self, _: &SessionContinuation) -> Result<(), WorkflowError> {
        panic!("unexpected delegate continuation")
    }

    async fn resume(
        &self,
        node_session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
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

    async fn stop(
        &self,
        node_session_id: &str,
        node_execution_id: &crate::domain::workflow::NodeExecutionId,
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

    async fn rollback(&self, _: &PreparedNodeSession) -> Result<(), WorkflowError> {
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
