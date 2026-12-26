mod catalog;
mod contract;
pub(crate) mod definition;
pub mod diagnostic;
mod directory;
pub(crate) mod execution;
pub(crate) mod execution_metadata;
pub(crate) mod facet;
pub(crate) mod failure;
pub(crate) mod field_path;
pub(crate) mod ids;
mod lua_module;
pub(crate) mod node_execution;
pub(crate) mod node_fact;
pub(crate) mod node_launch;
pub(crate) mod predicate;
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
    is_reserved_node_name, ChildEntry, CommandSpec, CompletionRequirement, EffectiveRules,
    EnvironmentVariableName, EnvironmentVariableNameError, FacetRefs, FanoutArtifactKeys,
    FanoutSpec, InputParam, InputParameterRef, InputSourceRef, ItemsSource, NodeCompletion,
    NodeDefinition, NodeKind, NodeKindName, NodeNamespace, NodeNamespaceError, Rule, SchemaDef,
    SequenceSpec, SessionLifetime, SessionPermission, SessionSpec, WorkflowDefinitionContent,
    WorkflowSourceFormat, WorktreeMode, MAIN_ENTRY_NODE_NAME, MAX_FANOUT_CHILDREN,
    MAX_NODES_PER_WORKFLOW,
};
pub use execution::{ApprovalTarget, Artifact, ExecutionStatus, ExecutionTree, Fanout};
pub use execution_metadata::{ExecutionStatusFilter, WorkflowExecutionSummary};
pub use facet::{FacetContents, FacetKind, FacetPath, InvalidFacetPath};
pub use failure::{FailureDisposition, NodeExecutionFailureKind};
pub use field_path::FieldPath;
pub use ids::{
    ExecutionTreeId, ExecutionTreeRevision, NodeDefinitionId, NodeDefinitionName, NodeExecutionId,
    WorkflowDefinitionName, WorkspaceWorktreePath,
};
pub use node_execution::{
    ExecutionParentRef, FanoutSlot, NodeCompletionSignal, NodeCompletionSignalState, NodeExecution,
    NodeExecutionStatus, NodeProcessPresence, StopBeforeSubmit,
};
pub use node_fact::{
    AbnormalExitRestartCount, AgentActivityObservedFact, ApprovalGrantedFact, ArchiveRequestedFact,
    ArtifactProducedFact, CommandSpawnedFact, ConversationInheritance,
    ConversationInheritanceRequest, ExecutionTreeLaunch, InheritedWorktree, NodeFact, NodeFactMeta,
    NodeFactRecord, PendingNodeFact, ProcessExitedFact, ProviderSessionTitleObservedFact,
    RuntimeFailureObservedFact, SessionAttachedFact, SessionContinuationAdmittedFact,
    SessionExecutionTreeRootFacts, SessionInheritedFact, SessionNodeRenamedFact, StartedFact,
    StopReceivedFact, SubmitReceivedFact, TreeRootFact,
};
pub use node_launch::{
    CommandExit, CommandExitHandling, CommandLaunch, CommandOutput, NodeSessionLaunch,
    PreparedNodeSession, SpawnedCommand,
};
pub use predicate::{Predicate, PredicateError};
pub use resolved_definition::{
    ItemDefinitionRecord, ResolvedChildEntry, ResolvedFanoutSpec, ResolvedInputSource,
    ResolvedItemsSource, ResolvedNodeCompletion, ResolvedNodeDefinition, ResolvedNodeKind,
    ResolvedRule, ResolvedSequenceSpec, ResolvedWorkflowDefinition,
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
pub use diagnostic::{DiagnosticsDirectory, WorkflowDiagnosticsTarget};
pub use directory::{LuarcState, UserLayerCandidates, UserLayerPlacement, WorkflowDirectory};
pub use lua_module::{InvalidLuaModuleName, LuaModuleName};
pub use repository_layer::{ManagedWorktree, RepositoryLayer, RepositoryLayerUse, RepositoryTrust};
pub use source::{DefinitionOrigin, DefinitionOrigins, OriginDirectory, OriginFile};
