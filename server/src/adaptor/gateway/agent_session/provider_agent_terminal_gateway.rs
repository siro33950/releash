use crate::domain::agent_session::aggregates::ManagedPtyPresence;
use crate::domain::agent_session::{
    PreparedProviderLaunch, ProviderAgentTerminalGateway, ProviderAgentTerminalGatewayError,
    ProviderAgentTerminalInputGateway, ProviderAgentTerminalObservationGateway,
};
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::usecase::terminal_surface::application::{
    OwnedTerminalSummaryLookup, TerminalSurfaceApplication,
};
use crate::usecase::terminal_surface::error::UsecaseError;

fn map_terminal_error(error: UsecaseError) -> ProviderAgentTerminalGatewayError {
    match error {
        UsecaseError::AppConfig(crate::domain::app_config::AppConfigError::Technical(failure)) => {
            ProviderAgentTerminalGatewayError::Technical(failure)
        }
        UsecaseError::AppConfig(crate::domain::app_config::AppConfigError::InvalidInput(
            message,
        )) => {
            ProviderAgentTerminalGatewayError::Technical(crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::Other,
                message,
            })
        }
        UsecaseError::OwnerConflict => ProviderAgentTerminalGatewayError::OwnerConflict,
        UsecaseError::NotFound(message) => ProviderAgentTerminalGatewayError::NotFound(message),
        UsecaseError::InvalidOperation(message) => {
            ProviderAgentTerminalGatewayError::InvalidOperation(message)
        }
        UsecaseError::StaleAttachment => ProviderAgentTerminalGatewayError::StaleAttachment,
        UsecaseError::Technical(failure) => ProviderAgentTerminalGatewayError::Technical(failure),
    }
}

impl ProviderAgentTerminalGateway for TerminalSurfaceApplication {
    fn spawn(
        &self,
        owner: TerminalSurfaceOwner,
        worktree_path: &str,
        launch: PreparedProviderLaunch,
        rows: u16,
        cols: u16,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.get_or_spawn_process(
            rows,
            cols,
            Some(worktree_path.to_string()),
            owner,
            None,
            launch.into_process(),
        )
        .map(|_| ())
        .map_err(map_terminal_error)
    }

    fn presence(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<ManagedPtyPresence, ProviderAgentTerminalGatewayError> {
        Ok(match self.find_owned_summary(owner) {
            OwnedTerminalSummaryLookup::Absent => ManagedPtyPresence::ConfirmedAbsent,
            OwnedTerminalSummaryLookup::OwnerMismatch => ManagedPtyPresence::Unknown,
            OwnedTerminalSummaryLookup::Found(summary) => {
                if summary.process_state.is_exited() {
                    ManagedPtyPresence::ConfirmedAbsent
                } else {
                    ManagedPtyPresence::Live
                }
            }
        })
    }

    fn stop_preserving_checkpoint(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.stop_preserving_checkpoint(owner)
            .map_err(map_terminal_error)
    }

    fn delete(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.delete_surface(owner).map_err(map_terminal_error)
    }

    fn is_current_runtime_generation(
        &self,
        owner: &TerminalSurfaceOwner,
        runtime_generation: u64,
    ) -> Result<bool, ProviderAgentTerminalGatewayError> {
        Ok(matches!(
            self.find_owned_summary(owner),
            OwnedTerminalSummaryLookup::Found(summary)
                if summary.runtime_generation.value() == runtime_generation
        ))
    }
}

impl ProviderAgentTerminalInputGateway for TerminalSurfaceApplication {
    fn write_instruction(
        &self,
        owner: &crate::domain::terminal_surface::TerminalSurfaceOwner,
        instruction: &str,
    ) -> Result<(), crate::domain::agent_session::ProviderAgentTerminalGatewayError> {
        let instruction: String = instruction
            .trim_end_matches(['\r', '\n'])
            .chars()
            .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            .collect();
        self.submit_paste(owner, &instruction)
            .map_err(map_terminal_error)
    }
}

impl ProviderAgentTerminalObservationGateway for TerminalSurfaceApplication {
    fn owner_for_runtime_generation(
        &self,
        session_key: &str,
        runtime_generation: u64,
    ) -> Option<TerminalSurfaceOwner> {
        self.summaries()
            .into_iter()
            .find(|surface| {
                surface.session_key == session_key
                    && surface.runtime_generation.value() == runtime_generation
            })
            .map(|surface| surface.owner)
    }

    fn exited_session_owners(&self) -> Vec<(u64, TerminalSurfaceOwner, Option<i32>)> {
        self.summaries()
            .into_iter()
            .filter(|surface| surface.process_state.is_exited())
            .map(|surface| {
                (
                    surface.runtime_generation.value(),
                    surface.owner,
                    surface.process_state.exit_code(),
                )
            })
            .collect()
    }

    fn session_exit_code(&self, owner: &TerminalSurfaceOwner) -> Option<i32> {
        match self.find_owned_summary(owner) {
            OwnedTerminalSummaryLookup::Found(summary) => summary.process_state.exit_code(),
            OwnedTerminalSummaryLookup::Absent | OwnedTerminalSummaryLookup::OwnerMismatch => None,
        }
    }

    fn current_program_statuses(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::entities::TerminalProgramStatuses> {
        let OwnedTerminalSummaryLookup::Found(summary) = self.find_owned_summary(owner) else {
            return None;
        };
        self.program_statuses(summary.runtime_generation.value())
    }

    fn current_program_statuses_version(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        let OwnedTerminalSummaryLookup::Found(summary) = self.find_owned_summary(owner) else {
            return None;
        };
        self.program_statuses_version(summary.runtime_generation.value())
    }

    fn terminal_owners(&self) -> Vec<TerminalSurfaceOwner> {
        self.summaries()
            .into_iter()
            .map(|surface| surface.owner)
            .collect()
    }
}

#[cfg(test)]
#[path = "provider_agent_terminal_gateway_test.rs"]
mod provider_agent_terminal_gateway_tests;
