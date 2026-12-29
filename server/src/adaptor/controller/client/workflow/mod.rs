pub(crate) mod shared;
pub(crate) use shared::register_shared;

pub(crate) mod definition;
pub(crate) mod diagnostics;
pub(crate) mod output;
pub(crate) mod prompt;
pub(crate) mod runtime;

// ---- [05] read-only execution 観測 API ----
//
// `execution_id` 主語で workflow execution を観測する read-only API。

// ---- 新規コマンド ----
