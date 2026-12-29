mod activity;
pub mod aggregates;
mod conversation_continuity;
mod display_name;
pub(crate) mod launch_identity;
pub(crate) mod provider_availability_gateway;
pub(crate) mod provider_history_gateway;
mod provider_history_label;
pub(crate) mod provider_launch;
pub(crate) mod provider_launch_gateway;
mod provider_session_ownership;
mod provider_session_title_cadence;
pub(crate) mod provider_session_title_gateway;
pub(crate) mod provider_terminal_gateway;
pub mod repository;
pub(crate) mod services;
mod subagent;

pub use activity::{
    AcceptedActivityObservation, AgentSessionActivity, ObservedConversationAdvance,
    RecordedConversationAdvance, SessionActivity, SessionActivityRecording,
    UnrecordedConversationAdvance,
};
pub use conversation_continuity::ConversationContinuity;
pub(crate) use display_name::{AgentSessionDisplayName, AgentSessionDisplayNameError};
pub(crate) use launch_identity::launch_resource_id;

pub(crate) use provider_availability_gateway::{
    ProviderAvailabilityReader, ProviderExecutableProbeGateway, ProviderExecutableProbeGatewayError,
};
pub(crate) use provider_history_gateway::{
    AgentSessionHistoryGateway, AgentSessionHistoryGatewayError, AgentSessionHistoryMetadata,
    AgentSessionOwnershipQuery, ProviderSessionTitleEntry,
};
pub(crate) use provider_history_label::provider_history_label;
pub(crate) use provider_launch::{
    InitialSessionLaunch, ProviderLaunchOptions, ProviderSessionLaunch,
};
pub(crate) use provider_launch_gateway::{
    PreparedProviderLaunch, ProviderAgentLaunchGateway, ProviderAgentLaunchGatewayError,
    ProviderLaunchTarget, ProviderLaunchTargetError,
};
pub(crate) use provider_session_ownership::{
    ProviderSessionOwnership, ProviderSessionOwnershipClaimOutcome, ProviderSessionOwnershipEvent,
};
pub(crate) use provider_session_title_cadence::{
    should_read_provider_session_title, PROVIDER_SESSION_TITLE_TICK_INTERVAL,
};
pub(crate) use provider_session_title_gateway::{
    ProviderSessionTitleGateway, ProviderSessionTitleGatewayError, ProviderSessionTitleRequest,
};
pub(crate) use provider_terminal_gateway::{
    ProviderAgentTerminalGateway, ProviderAgentTerminalGatewayError,
    ProviderAgentTerminalInputGateway, ProviderAgentTerminalObservationGateway,
};
pub(crate) use subagent::ProviderSubagentTranscriptReader;
pub use subagent::{
    BackgroundTaskKind, BackgroundWorkAtStop, InvalidSubagentId, SubagentId, SubagentNotice,
    SubagentTurn,
};

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_helpers;
