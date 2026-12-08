use crate::domain::workflow::WorkflowError;
use crate::usecase::failure::Failure;

#[derive(Debug, Clone)]
pub struct FailedNodeStart {
    pub id: crate::domain::workflow::NodeExecutionId,
    pub kind: Failure,
}

/// 起動の再試行が失敗で終わったこと。
///
/// `error` は再試行を終えた失敗である。`node_execution_id` は、起動し直す前に失敗した
/// NodeExecution であり、起動し直した後の起動で失敗したときは None になる。
#[derive(Debug)]
pub(crate) struct FailedStartupRetry {
    pub node_execution_id: Option<crate::domain::workflow::NodeExecutionId>,
    pub error: WorkflowError,
}

#[cfg(test)]
#[path = "node_startup_test.rs"]
mod node_startup_tests;
