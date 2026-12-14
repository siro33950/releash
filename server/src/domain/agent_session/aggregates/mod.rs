pub(crate) mod agent_session;

pub(crate) mod provider_registry;

pub(crate) use agent_session::{
    derive_agent_session_operations, AgentSession, AgentSessionAvailability,
    AgentSessionInitialInstructionOutcome, AgentSessionInstructionError, AgentSessionLifecycle,
    AgentSessionLifecycleEvent, AgentSessionMutationOutcome, AgentSessionOpenAction,
    AgentSessionOperations, AgentSessionProcessAction, AgentSessionProcessExitOutcome,
    AgentSessionRecoveryResult, AgentSessionRemovalAuthorization, AgentSessionTreeLocation,
    AgentSessionTreeLocationError, AuthorizedResume, ContinuationDelivery, ManagedPtyPresence,
};
#[allow(
    unused_imports,
    reason = "The process decision exposes both rejection types to callers"
)]
pub(crate) use agent_session::{AgentSessionProcessRejection, AgentSessionProcessUnavailable};
pub(crate) use provider_registry::{
    ProviderAvailability, ProviderExecutable, ProviderRegistry, ProviderRegistryEntry,
    ProviderUnavailableReason, ResolvedProviderExecutable,
};
