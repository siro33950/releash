mod agent_session_exit;
pub(crate) mod agent_session_history;
pub(crate) mod agent_session_initial_instruction;
pub(crate) mod agent_session_launch;
pub(crate) mod agent_session_lifecycle;
pub(crate) mod agent_session_lifecycle_error;
mod agent_session_opening;
pub(crate) mod agent_session_query;
pub(crate) mod agent_session_read;
mod agent_session_rename;
mod authorized_resume;
pub(crate) mod provider_availability;
pub(crate) mod provider_session_title_ingestion;
pub(crate) mod usecase;
mod workflow_node_session;

#[cfg(test)]
pub(crate) use agent_session_exit::AgentSessionExitPort;
pub(crate) use agent_session_exit::AgentSessionExitUsecase;
pub(crate) use agent_session_history::{
    AgentSessionHistoryCandidateDto, AgentSessionHistoryPageDto, AgentSessionHistoryQueryError,
    AgentSessionHistoryQueryService, AgentSessionHistoryReadUsecase, AgentSessionHistoryRequest,
};
pub(crate) use agent_session_initial_instruction::AgentSessionInitialInstructionUsecase;
pub(crate) use agent_session_launch::{
    AgentSessionExecutionTreeLifecycle, AgentSessionHistoryResumeRequest,
    AgentSessionLaunchRequest, AgentSessionLaunchUsecase, ProviderAgentRuntime,
    SessionResumeOutcome, StartedExecutionTreeRegistrar, StartedExecutionTreeRegistrationError,
    WorktreeMutationAdmission,
};
pub(crate) use agent_session_launch::{AgentSessionLaunchUsecaseError, LaunchRetention};
pub(crate) use agent_session_lifecycle::{
    AgentSessionGarbageCollectionOutcome, AgentSessionLifecycleUsecase, AgentSessionOpenOutcome,
};
pub(crate) use agent_session_lifecycle_error::AgentSessionLifecycleUsecaseError;
pub(crate) use agent_session_opening::{AgentSessionOpeningUsecase, BegunAgentSessionOpening};
pub(crate) use agent_session_query::{
    AgentSessionItemDto, AgentSessionLifecycleDto, AgentSessionOperationsDto,
    AgentSessionQueryError, AgentSessionQueryService, AgentSessionTreeLocationDto,
};
pub(crate) use agent_session_read::AgentSessionReadUsecase;
pub(crate) use agent_session_rename::{
    AgentSessionRenameError, AgentSessionRenameExecutor, AgentSessionRenameUsecase,
};
pub(crate) use authorized_resume::{RESUMED_TERMINAL_COLS, RESUMED_TERMINAL_ROWS};
#[cfg(test)]
pub(crate) use provider_availability::ProviderAvailabilityItemDto;
pub(crate) use provider_availability::{
    ProviderAvailabilitySnapshotDto, ProviderAvailabilityUsecase, ProviderAvailabilityUsecaseError,
    ProviderUnavailableReasonDto,
};
pub(crate) use provider_session_title_ingestion::ProviderSessionTitleIngestionUsecase;
pub(crate) use usecase::{
    AgentSessionCreateRequest, AgentSessionUsecase, AgentSessionUsecaseError,
};

pub(crate) use agent_session_read::AgentSessionReadUsecaseError;
#[cfg(not(feature = "test-support"))]
pub(crate) use workflow_node_session::WorkflowNodeSessions;
#[cfg(feature = "test-support")]
pub use workflow_node_session::WorkflowNodeSessions;

pub(crate) use agent_session_initial_instruction::AgentSessionInitialInstructionError;

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_helpers;
