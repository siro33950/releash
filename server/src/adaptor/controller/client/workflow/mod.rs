pub(crate) mod shared;
pub(crate) use shared::register_shared;

pub(crate) mod definition;
pub(crate) mod diagnostics;
pub(crate) mod facet;
pub(crate) mod output;
pub(crate) mod runtime;
#[cfg(test)]
pub(crate) mod session_errors;

#[cfg(test)]
use self::session_errors::redacted_workflow_tab_error;

#[cfg(test)]
fn validation_error_string(
    e: crate::domain::workflow::services::validation::ValidationError,
) -> String {
    format!("validation_error: {e}")
}

// ---- [05] read-only execution 観測 API ----
//
// `execution_id` 主語で workflow execution を観測する read-only API。

// ---- 新規コマンド ----

#[cfg(test)]
#[path = "mod_test.rs"]
mod mod_tests;
