//! Public workflow execution wire model.

use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub struct WorkflowSubmitArtifactInput {
    pub contract: String,
    pub value: crate::domain::workflow::WorkflowValue,
}

pub use crate::domain::workflow::services::facet_loading::FacetUsageEntry;
pub use crate::domain::workflow::value_objects::diagnostic::{
    DiagnosticItem, DiagnosticReport, DiagnosticSpan, DiagnosticStage, DiagnosticSummary, Severity,
};

#[derive(Debug, Clone)]
pub enum WorkflowGetOutputResponse {
    Submitted {
        contract: Option<String>,
        structured_output: crate::domain::workflow::WorkflowValue,
        submitted_at: Option<f64>,
        request_id: Option<String>,
        timestamp: f64,
    },
    NotSubmitted,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatusView {
    Unreadable,
    Running,
    Completed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeKindView {
    Command,
    Session,
    Fanout,
    Sequence,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeExecutionStatusView {
    Running,
    WaitingApproval,
    Completed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NodeCompletionSignalView {
    Submit,
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsageView {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactView {
    pub node_name: String,
    pub contract: Option<String>,
    pub value: crate::domain::workflow::WorkflowValue,
    pub produced_at: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionParentRefView {
    pub parent_id: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub item_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub child_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeExecutionView {
    pub process_presence: String,
    pub worktree: Option<crate::usecase::workflow::NodeWorktreeDto>,
    pub id: String,
    pub execution_id: String,
    pub node_name: String,
    pub kind: NodeKindView,
    pub attempt: u32,
    pub status: NodeExecutionStatusView,
    pub submit_received: bool,
    pub stop_received: bool,
    pub waiting_for: Option<NodeCompletionSignalView>,
    pub can_approve: bool,
    pub can_retry: bool,
    pub has_artifact: bool,
    pub session_id: Option<String>,
    pub display_command: Option<String>,
    pub result_summary: Option<String>,
    pub artifact: Option<ArtifactView>,
    pub token_usage: Option<TokenUsageView>,
    pub parent: Option<ExecutionParentRefView>,
    pub started_at: f64,
    pub completed_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FanoutView {
    pub parent: NodeExecutionView,
    pub children: Vec<NodeExecutionView>,
    pub artifact: Option<ArtifactView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalTargetView {
    pub node_execution_id: String,
    pub node_name: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowExecutionView {
    pub id: String,
    pub workflow_name: String,
    pub status: ExecutionStatusView,
    pub current_node: Option<String>,
    pub worktree_path: String,
    pub started_at: f64,
    pub updated_at: f64,
    pub completed_at: Option<f64>,
    pub total_token_usage: TokenUsageView,
    pub node_executions: Vec<NodeExecutionView>,
    pub artifacts: Vec<ArtifactView>,
    pub fanouts: Vec<FanoutView>,
    pub approval_target: Option<ApprovalTargetView>,
}

#[cfg(test)]
#[path = "workflow_wire_test.rs"]
mod workflow_wire_tests;

impl From<Option<crate::domain::workflow::Artifact>> for WorkflowGetOutputResponse {
    fn from(artifact: Option<crate::domain::workflow::Artifact>) -> Self {
        match artifact {
            Some(artifact) => Self::Submitted {
                contract: artifact.contract,
                structured_output: artifact.value,
                submitted_at: artifact.submitted_at,
                request_id: artifact.request_id,
                timestamp: artifact.produced_at,
            },
            None => Self::NotSubmitted,
        }
    }
}
