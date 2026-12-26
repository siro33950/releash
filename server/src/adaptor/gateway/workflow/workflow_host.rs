//! Workflow の実行に使う外部世界の依存。

use crate::adaptor::gateway::shared::cli_search_path::prepare_cli_search_path;
use crate::domain::child_process_environment::ChildProcessEnvironment;
use crate::domain::workflow::CommandLaunch;
use std::sync::Arc;

pub(crate) mod output_limit;

#[derive(Clone)]
pub struct WorkflowRuntimeDependencies {
    pub store: Option<Arc<crate::adaptor::gateway::local_event_store::LocalEventStore>>,
    pub secrets: Option<Arc<dyn crate::domain::app_config::ConfigSecretRepository>>,
    pub state_changes: crate::usecase::state_subscription::StateSubscriptionUsecase,
}

pub(super) fn command_env(
    data_dir: &std::path::Path,
    launch: &CommandLaunch,
) -> std::io::Result<ChildProcessEnvironment> {
    let path = prepare_cli_search_path(data_dir)?;
    Ok(ChildProcessEnvironment::for_command(&path, launch))
}

pub fn current_timestamp() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |duration| duration.as_secs_f64())
}
