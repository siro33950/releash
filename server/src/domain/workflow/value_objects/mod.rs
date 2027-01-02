mod catalog;
mod contract;
pub(crate) mod definition;
pub mod diagnostic;
mod directory;
pub(crate) mod execution;
pub(crate) mod execution_metadata;
pub(crate) mod failure;
pub(crate) mod field_path;
pub(crate) mod ids;
mod lua_module;
pub(crate) mod node_execution;
pub(crate) mod node_fact;
pub(crate) mod node_launch;
pub(crate) mod prompt;
mod repository_layer;
pub(crate) mod resolved_definition;
pub(crate) mod runtime_projection;
mod source;
pub(crate) mod state;
mod unreadable_reason;
pub(crate) mod workflow_value;
pub(crate) mod worktree_origin;

pub use contract::{ContractType, ContractValidationResult, ContractViolation};
pub use definition::{
    CommandSpec, EnvironmentVariableName, EnvironmentVariableNameError, FanoutArtifactKeys,
    FanoutChild, FanoutSpec, InputParam, InputParameterRef, LoopGuard, NameSite, NameViolation,
    Next, NodeDefinition, NodeKind, NodeKindName, NodeNamespace, SchemaDef, SequenceChild,
    SequenceSpec, SessionLifetime, SessionPermission, SessionPrompts, SessionSpec, Target,
    ValueRef, WorkflowDefinitionContent, WorkflowSourceFormat, MAIN_ENTRY_NODE_NAME,
    MAX_FANOUT_CHILDREN, MAX_NODES_PER_WORKFLOW,
};
pub use execution::{ApprovalTarget, Artifact, ExecutionStatus, ExecutionTree, Fanout};
pub use execution_metadata::{ExecutionStatusFilter, WorkflowExecutionSummary};
pub use failure::{FailureDisposition, NodeExecutionFailureKind};
pub use field_path::FieldPath;
pub use ids::{
    ExecutionTreeId, ExecutionTreeRevision, NodeDefinitionId, NodeDefinitionName, NodeExecutionId,
    WorkflowDefinitionName, WorkspaceWorktreePath,
};
pub use node_execution::{
    ExecutionParentRef, FanoutExpansion, FanoutSlot, NodeCompletionSignal,
    NodeCompletionSignalState, NodeExecution, NodeExecutionStatus, NodeProcessPresence,
    StopBeforeSubmit,
};
pub use node_fact::{
    AbnormalExitRestartCount, AgentActivityObservedFact, ApprovalGrantedFact, ArchiveRequestedFact,
    ArtifactProducedFact, CommandSpawnedFact, ConversationInheritance,
    ConversationInheritanceRequest, ExecutionTreeLaunch, NodeFact, NodeFactMeta, NodeFactRecord,
    PendingNodeFact, ProcessExitedFact, ProviderSessionTitleObservedFact,
    RuntimeFailureObservedFact, SessionAttachedFact, SessionContinuationAdmittedFact,
    SessionExecutionTreeRootFacts, SessionInheritedFact, SessionNodeRenamedFact, StartedFact,
    StopReceivedFact, SubmitReceivedFact, TreeRootFact,
};
pub use node_launch::{
    CommandExit, CommandExitHandling, CommandLaunch, CommandOutput, NodeSessionLaunch,
    PreparedNodeSession, SpawnedCommand,
};
pub use prompt::{InvalidPromptPath, PromptContents, PromptKind, PromptPath};
pub use resolved_definition::{
    CallPlacement, ItemDefinitionRecord, PlacementOptions, ResolvedFanoutChild, ResolvedFanoutSpec,
    ResolvedInputSource, ResolvedLoopGuard, ResolvedNext, ResolvedNodeDefinition, ResolvedNodeKind,
    ResolvedSequenceChild, ResolvedSequenceSpec, ResolvedTarget, ResolvedWorkflowDefinition,
    RouteDecision,
};
#[cfg(test)]
pub use runtime_projection::FanoutChildSnapshot;
pub use runtime_projection::{
    NodeHistoryEntry, RuntimeArtifact, TokenUsage, NODE_STATUS_COMPLETED,
};
pub use state::RuntimeExecutionState;
pub use unreadable_reason::UnreadableReason;
pub use workflow_value::{FiniteNumber, WorkflowInteger, WorkflowValue};
pub use worktree_origin::{
    isolated_worktree_owner, IsolatedWorktree, WorktreeInheritance, WorktreeInventoryEntry,
};

pub use catalog::{CatalogEntry, DefinitionFile, WorkflowCatalog};
pub use diagnostic::{
    DefinitionErrorKind, DiagnosticKind, DiagnosticsDirectory, WorkflowDiagnosticsTarget,
};
pub use directory::{LuarcState, UserLayerCandidates, UserLayerPlacement, WorkflowDirectory};
pub use lua_module::{InvalidLuaModuleName, LuaModuleName};
pub use repository_layer::{ManagedWorktree, RepositoryLayer, RepositoryLayerUse, RepositoryTrust};
pub use source::{DefinitionOrigin, DefinitionOrigins, OriginDirectory, OriginFile};
