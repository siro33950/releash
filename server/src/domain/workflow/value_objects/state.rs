#[cfg(any(test, feature = "test-support"))]
use std::collections::HashMap;

#[cfg(any(test, feature = "test-support"))]
use super::definition::WorkflowDefinitionContent;
#[cfg(any(test, feature = "test-support"))]
#[cfg(any(test, feature = "test-support"))]
use super::node_execution::NodeExecution;
use super::runtime_projection::{NODE_STATUS_ABORTED, NODE_STATUS_COMPLETED, NODE_STATUS_RUNNING};

#[cfg(any(test, feature = "test-support"))]
use super::runtime_projection::{NodeHistoryEntry, RuntimeArtifact, TokenUsage};

/// Private runtime transition state. Public lifecycle state is `ExecutionStatus`.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeExecutionState {
    Running,
    Completed,
    Aborted,
    /// 保存された内容が原因で、今の版が読み込めない。事実としては記録しない。
    /// 保存された事実を読む側が、読み込みに失敗したときにこの状態の実行木を作る。
    Unreadable(super::UnreadableReason),
}

impl RuntimeExecutionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => NODE_STATUS_RUNNING,
            Self::Completed => NODE_STATUS_COMPLETED,
            Self::Aborted => NODE_STATUS_ABORTED,
            Self::Unreadable(_) => "unreadable",
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// Internal transition snapshot used by the runtime and restore path.
///
/// This is deliberately separate from the public `ExecutionTree` read model.
#[derive(Debug, Clone, PartialEq)]
#[cfg(any(test, feature = "test-support"))]
pub struct WorkflowRuntimeSnapshot {
    pub execution_id: String,
    pub workflow_name: String,
    pub worktree_path: String,
    pub request: String,
    pub error_reason: Option<String>,
    pub state: RuntimeExecutionState,
    pub current_node_name: Option<String>,
    pub current_session_id: Option<String>,
    pub node_history: Vec<NodeHistoryEntry>,
    pub workflow_definition: WorkflowDefinitionContent,
    pub total_token_usage: TokenUsage,
    pub artifacts: HashMap<String, RuntimeArtifact>,
    pub node_executions: Vec<NodeExecution>,
    pub started_at: f64,
    pub updated_at: f64,
}

#[cfg(test)]
#[path = "state_test.rs"]
pub(crate) mod state_tests;
