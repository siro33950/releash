use std::sync::Arc;

use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
use crate::domain::terminal_surface::TerminalSurfaceOwner;

use super::{AgentSessionLifecycleUsecase, AgentSessionLifecycleUsecaseError};

#[async_trait::async_trait]
pub(crate) trait AgentSessionExitPort: Send + Sync {
    async fn observe_process_exit(
        &self,
        agent_session_id: &str,
        runtime_generation: u64,
        exit_code: Option<i32>,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError>;
}

pub(crate) struct AgentSessionExitUsecase {
    terminal: Arc<dyn ProviderAgentTerminalObservationGateway>,
    sessions: Arc<dyn AgentSessionExitPort>,
}

impl AgentSessionExitUsecase {
    pub(crate) fn new(
        terminal: Arc<dyn ProviderAgentTerminalObservationGateway>,
        sessions: Arc<dyn AgentSessionExitPort>,
    ) -> Self {
        Self { terminal, sessions }
    }

    pub(crate) fn exit_owner(
        &self,
        session_key: &str,
        runtime_generation: u64,
    ) -> Option<TerminalSurfaceOwner> {
        self.terminal
            .owner_for_runtime_generation(session_key, runtime_generation)
            .filter(|owner| matches!(owner, TerminalSurfaceOwner::Session { .. }))
    }

    pub(crate) fn exited_sessions(
        &self,
    ) -> impl Iterator<Item = (u64, TerminalSurfaceOwner, Option<i32>)> {
        self.terminal
            .exited_session_owners()
            .into_iter()
            .filter(|(_, owner, _)| matches!(owner, TerminalSurfaceOwner::Session { .. }))
    }

    pub(crate) fn exit_code(&self, owner: &TerminalSurfaceOwner) -> Option<i32> {
        self.terminal.session_exit_code(owner)
    }

    pub(crate) async fn observe_exit(
        &self,
        owner: &TerminalSurfaceOwner,
        runtime_generation: u64,
        exit_code: Option<i32>,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        let TerminalSurfaceOwner::Session { session_id, .. } = owner else {
            return Ok(());
        };
        self.sessions
            .observe_process_exit(session_id, runtime_generation, exit_code, caller_request_id)
            .await
    }
}

#[async_trait::async_trait]
impl AgentSessionExitPort for AgentSessionLifecycleUsecase {
    async fn observe_process_exit(
        &self,
        agent_session_id: &str,
        runtime_generation: u64,
        exit_code: Option<i32>,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        AgentSessionLifecycleUsecase::observe_process_exit(
            self,
            agent_session_id,
            runtime_generation,
            exit_code,
            caller_request_id,
        )
        .await
    }
}

#[cfg(test)]
#[path = "agent_session_exit_test.rs"]
mod agent_session_exit_tests;
