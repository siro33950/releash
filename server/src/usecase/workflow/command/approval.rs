#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCommand {
    pub execution_id: String,
    pub node_name: String,
    pub node_execution_id: Option<crate::domain::workflow::NodeExecutionId>,
    pub comment: Option<String>,
}
