use super::AgentSessionUsecaseError;
use crate::usecase::provider_lifecycle::ProviderLifecycleUsecaseError;

/// 画面を伴わずに AgentSession のプロセスを起こすときの、Terminal の行数と桁数。
/// workflow が Session を起こすときと、実行木に頼らずに起こすときが使う。値を書くのは、ここだけである。
pub(crate) const RESUMED_TERMINAL_ROWS: u16 = 24;
pub(crate) const RESUMED_TERMINAL_COLS: u16 = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionLifecycleUsecaseError {
    Workflow(crate::domain::workflow::WorkflowError),
    Store(crate::domain::failure::StorageFailure),
    NotFound,
    InvalidOperation,
    ProviderUnavailable,
    Conflict(crate::domain::failure::StorageFailure),
    StorageUnavailable,
    Launch(crate::domain::agent_session::ProviderAgentLaunchGatewayError),
    Terminal(crate::domain::agent_session::ProviderAgentTerminalGatewayError),
    Corrupt,
}

impl AgentSessionLifecycleUsecaseError {
    pub(crate) fn technical_failure(&self) -> Option<&crate::domain::failure::TechnicalFailure> {
        match self {
            Self::Workflow(crate::domain::workflow::WorkflowError::Technical(
                crate::domain::workflow::WorkflowTechnicalFailure::Failure(failure),
            ))
            | Self::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::Technical(failure),
            )
            | Self::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::Technical(failure),
            ) => Some(failure),
            Self::Workflow(_)
            | Self::Store(_)
            | Self::NotFound
            | Self::InvalidOperation
            | Self::ProviderUnavailable
            | Self::Conflict(_)
            | Self::StorageUnavailable
            | Self::Corrupt
            | Self::Launch(
                crate::domain::agent_session::ProviderAgentLaunchGatewayError::InvalidInput,
            )
            | Self::Terminal(
                crate::domain::agent_session::ProviderAgentTerminalGatewayError::NotFound(_)
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::InvalidOperation(
                    _,
                )
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::StaleAttachment
                | crate::domain::agent_session::ProviderAgentTerminalGatewayError::OwnerConflict,
            ) => None,
        }
    }
}

pub(super) fn map_session_error(
    error: AgentSessionUsecaseError,
) -> AgentSessionLifecycleUsecaseError {
    match error {
        AgentSessionUsecaseError::NotFound => AgentSessionLifecycleUsecaseError::NotFound,
        AgentSessionUsecaseError::InvalidOperation => {
            AgentSessionLifecycleUsecaseError::InvalidOperation
        }
        AgentSessionUsecaseError::Conflict => AgentSessionLifecycleUsecaseError::Conflict(
            crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict.into(),
        ),
        AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id } => {
            AgentSessionLifecycleUsecaseError::Conflict(
                crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id }.into(),
            )
        }
        AgentSessionUsecaseError::Unavailable => {
            AgentSessionLifecycleUsecaseError::StorageUnavailable
        }
        AgentSessionUsecaseError::Store(kind) => AgentSessionLifecycleUsecaseError::Store(kind),
        AgentSessionUsecaseError::Corrupt => AgentSessionLifecycleUsecaseError::Corrupt,
    }
}

pub(super) fn map_lifecycle_error(
    error: ProviderLifecycleUsecaseError,
) -> AgentSessionLifecycleUsecaseError {
    match error {
        ProviderLifecycleUsecaseError::InvalidInput => {
            AgentSessionLifecycleUsecaseError::InvalidOperation
        }
        ProviderLifecycleUsecaseError::StorageUnavailable => {
            AgentSessionLifecycleUsecaseError::StorageUnavailable
        }
        ProviderLifecycleUsecaseError::Conflict => AgentSessionLifecycleUsecaseError::Conflict(
            crate::domain::workflow::WorkflowError::Conflict(
                "provider lifecycle version conflict".into(),
            )
            .into(),
        ),
        ProviderLifecycleUsecaseError::Store(kind) => {
            AgentSessionLifecycleUsecaseError::Store(kind)
        }
        ProviderLifecycleUsecaseError::Corrupt => AgentSessionLifecycleUsecaseError::Corrupt,
    }
}

#[cfg(test)]
#[path = "resume_test.rs"]
mod resume_tests;
