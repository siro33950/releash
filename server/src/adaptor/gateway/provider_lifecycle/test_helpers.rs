use crate::adaptor::gateway::provider_lifecycle::ProviderLaunchContext;
use crate::domain::provider_lifecycle::{ProviderLifecycleScope, ProviderLifecycleSlotId};
pub fn scope() -> ProviderLifecycleScope {
    ProviderLifecycleScope::new("agent-1").unwrap()
}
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

pub fn prepared_process(
    spec: &super::ProviderLaunchSpec,
    executable: &str,
    launch: crate::domain::agent_session::ProviderSessionLaunch,
) -> crate::domain::terminal_surface::TerminalProcessLaunch {
    use crate::domain::agent_session::PreparedProviderLaunch;
    use crate::domain::child_process_environment::CliSearchPath;
    use std::path::Path;

    let directory = Path::new("/hooks");
    let hooks = spec.clone().into_hook_variables(directory).unwrap();
    PreparedProviderLaunch::new(
        executable,
        spec.launch_arguments(launch),
        &hooks,
        &CliSearchPath::new(Path::new("/data/bin"), Some("/usr/bin")),
        "agent-1",
        Some("main"),
        Some(directory.into()),
        None,
    )
    .unwrap()
    .into_process()
}
