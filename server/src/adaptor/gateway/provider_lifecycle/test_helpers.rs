#[cfg(test)]
use crate::adaptor::gateway::provider_lifecycle::ProviderLaunchContext;
#[cfg(test)]
use crate::domain::provider_lifecycle::ProviderLifecycleScope;
use crate::domain::provider_lifecycle::ProviderLifecycleSlotId;

#[cfg(test)]
pub fn scope() -> ProviderLifecycleScope {
    ProviderLifecycleScope::new("agent-1").unwrap()
}

#[cfg(test)]
pub fn context() -> ProviderLaunchContext {
    ProviderLaunchContext::new(
        slot_id(),
        "binding-1",
        "capability-1",
        scope(),
        "hook-token",
    )
    .unwrap()
}
pub fn slot_id() -> ProviderLifecycleSlotId {
    ProviderLifecycleSlotId::new("slot-1").unwrap()
}
