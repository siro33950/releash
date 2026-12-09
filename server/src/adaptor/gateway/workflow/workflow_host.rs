//! Workflow の実行に使う外部世界の依存。

use std::sync::Arc;

pub(crate) mod output_limit;
pub(crate) mod prompt_rendering;

#[derive(Clone)]
pub struct WorkflowRuntimeDependencies {
    pub store: Option<Arc<crate::adaptor::gateway::local_event_store::LocalEventStore>>,
    pub secrets: Option<Arc<dyn crate::domain::app_config::ConfigSecretRepository>>,
    pub state_changes: crate::usecase::state_subscription::StateSubscriptionUsecase,
}

/// Command に渡す環境変数。
///
/// 定義の `env` を解決した値の後に、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID`、
/// `RELEASH_WORKTREE_PATH` をこの順に足す。Session に属する Command では、最後に `RELEASH_SESSION_ID` を足す。
pub fn command_env(launch: &crate::domain::workflow::CommandLaunch) -> Vec<(String, String)> {
    let mut env = launch.definition_env.clone();
    env.extend([
        (
            "RELEASH_WORKFLOW_EXECUTION_ID".to_string(),
            launch.execution_tree_id.to_string(),
        ),
        (
            "RELEASH_NODE_EXECUTION_ID".to_string(),
            launch.node_execution_id.to_string(),
        ),
        (
            "RELEASH_WORKTREE_PATH".to_string(),
            launch.worktree_path.clone(),
        ),
    ]);
    if let Some(session_id) = &launch.session_id {
        env.push(("RELEASH_SESSION_ID".to_string(), session_id.clone()));
    }
    env
}

pub fn current_timestamp() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |duration| duration.as_secs_f64())
}

#[cfg(test)]
#[path = "workflow_host_test.rs"]
mod workflow_host_tests;
