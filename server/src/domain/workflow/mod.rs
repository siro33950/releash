//! workflow domain.
//!
//! This module owns workflow meaning: definitions, execution state, approvals,
//! contracts, facets, and execution lifecycle vocabulary. External resources such as
//! git2, file I/O, and agent runtime handles
//! are represented only by traits in `repository` / `gateway`.

pub mod entities;
pub mod error;
pub mod gateway;
#[allow(clippy::module_inception)]
pub mod repository;
pub mod services;
pub mod value_objects;

pub use entities::{Facet, WorkflowDefinition};
pub use error::{WorkflowError, WorkflowTechnicalFailure};
pub use gateway::{
    CommandProcessService, IsolatedWorktreeService, ManagedWorktreeService, NodeDefinitionIdSource,
    NodeExecutionIdSource, NodeProcessReader, NodeSessionService, SecretValueSource, WorkflowClock,
    WorkflowDirectoryService,
};
pub use repository::{
    ExecutionTreeArchiveCandidate, ExecutionTreeArchiveRecord, ExecutionTreeArchiveRepository,
    ExecutionTreeRepository, FacetRepository, NodeArtifactRepository, WorkflowDefinitionRepository,
};
pub use services::{contract, validation};
pub use value_objects::{
    is_reserved_node_name, isolated_worktree_owner, AgentActivityObservedFact,
    AgentSessionActivity, ApprovalGrantedFact, ApprovalTarget, ArchiveRequestedFact, Artifact,
    ArtifactProducedFact, ChildEntry, CommandExit, CommandExitHandling, CommandLaunch,
    CommandOutput, CommandSpawnedFact, CommandSpec, CompletionRequirement, ContractType,
    ContractValidationResult, EnvironmentVariableName, EnvironmentVariableNameError,
    ExecutionParentRef, ExecutionStatus, ExecutionStatusFilter, ExecutionTree, ExecutionTreeId,
    ExecutionTreeLaunch, ExecutionTreeRevision, FacetContents, FacetKey, FacetKind, FacetRefs,
    FailureDisposition, Fanout, FanoutArtifactKeys, FanoutSlot, FanoutSpec, FieldPath,
    FiniteNumber, InputParam, InputParameterRef, IsolatedWorktree, ItemDefinitionRecord,
    ItemsSource, NodeCompletion, NodeCompletionSignal, NodeCompletionSignalState, NodeDefinition,
    NodeDefinitionId, NodeDefinitionName, NodeExecution, NodeExecutionFailureKind, NodeExecutionId,
    NodeExecutionStatus, NodeFact, NodeFactMeta, NodeFactRecord, NodeKind, NodeKindName,
    NodeProcessPresence, NodeSessionLaunch, PendingNodeFact, Predicate, ProcessExitedFact,
    ProviderSessionTitleObservedFact, ResolvedChildEntry, ResolvedFanoutSpec, ResolvedInputSource,
    ResolvedItemsSource, ResolvedNodeCompletion, ResolvedNodeDefinition, ResolvedNodeKind,
    ResolvedRule, ResolvedSequenceSpec, ResolvedSessionDelegate, ResolvedWorkflowDefinition, Rule,
    RuntimeExecutionState, RuntimeFailureObservedFact, SchemaDef, SequenceSpec,
    SessionAttachedFact, SessionContinuationAdmittedFact, SessionDelegate,
    SessionExecutionTreeRootFacts, SessionNodeRenamedFact, SessionPermission, SessionSpec,
    SpawnedCommand, StartedFact, StopReceivedFact, SubmitReceivedFact, TokenUsage, TreeRootFact,
    UnreadableReason, WorkflowDefinitionContent, WorkflowDefinitionName, WorkflowExecutionSummary,
    WorkflowFacetContents, WorkflowInteger, WorkflowSourceFormat, WorkflowValue,
    WorkspaceWorktreePath, WorktreeInheritance, WorktreeInventoryEntry, WorktreeMode,
    NODE_STATUS_COMPLETED,
};

#[cfg(any(test, feature = "test-support"))]
pub use value_objects::WorkflowRuntimeSnapshot;

#[cfg(any(test, feature = "test-support"))]
pub use value_objects::{NodeHistoryEntry, RuntimeArtifact};

pub use value_objects::{DiagnosticsDirectory, WorkflowDirectory, WorkflowSource};
