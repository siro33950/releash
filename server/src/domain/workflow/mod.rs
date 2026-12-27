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

pub use entities::workflow_execution::{
    ExecutionTreeStart, NodeSessionUse, ReceivedProviderStop, ReplayedFact, SessionConnectionError,
    SessionConnections, StartedFacets, StartedSession, StartedWorkplace,
};
pub use entities::{Facet, ParsedDefinition, WorkflowDefinition};
pub use error::{WorkflowError, WorkflowTechnicalFailure};
pub use gateway::{
    CommandProcessService, IsolatedWorktreeService, LuaEditorSupportService,
    ManagedWorktreeService, NodeDefinitionIdSource, NodeExecutionIdSource, NodeProcessReader,
    SecretValueSource, UserLayerMigrationService, WorkflowClock, WorkflowDirectoryService,
};
pub use repository::{
    ExecutionTreeArchiveCandidate, ExecutionTreeArchiveRecord, ExecutionTreeArchiveRepository,
    ExecutionTreeRepository, FacetRepository, NodeArtifactRepository, WorkflowDefinitionRepository,
};
pub use services::{contract, validation};
pub use value_objects::{
    is_reserved_node_name, isolated_worktree_owner, AgentActivityObservedFact, ApprovalGrantedFact,
    ApprovalTarget, ArchiveRequestedFact, Artifact, ArtifactProducedFact, ChildEntry, CommandExit,
    CommandExitHandling, CommandLaunch, CommandOutput, CommandSpawnedFact, CommandSpec,
    CompletionRequirement, ContractType, ContractValidationResult, EnvironmentVariableName,
    EnvironmentVariableNameError, ExecutionParentRef, ExecutionStatus, ExecutionStatusFilter,
    ExecutionTree, ExecutionTreeId, ExecutionTreeLaunch, ExecutionTreeRevision, FacetContents,
    FacetKind, FacetPath, FacetRefs, FailureDisposition, Fanout, FanoutArtifactKeys, FanoutSlot,
    FanoutSpec, FieldPath, FiniteNumber, InputParam, InputParameterRef, IsolatedWorktree,
    ItemDefinitionRecord, ItemsSource, NodeCompletion, NodeCompletionSignal,
    NodeCompletionSignalState, NodeDefinition, NodeDefinitionId, NodeDefinitionName, NodeExecution,
    NodeExecutionFailureKind, NodeExecutionId, NodeExecutionStatus, NodeFact, NodeFactMeta,
    NodeFactRecord, NodeKind, NodeKindName, NodeProcessPresence, NodeSessionLaunch,
    PendingNodeFact, Predicate, PreparedNodeSession, ProcessExitedFact,
    ProviderSessionTitleObservedFact, ResolvedChildEntry, ResolvedFanoutSpec, ResolvedInputSource,
    ResolvedItemsSource, ResolvedNodeCompletion, ResolvedNodeDefinition, ResolvedNodeKind,
    ResolvedRule, ResolvedSequenceSpec, ResolvedWorkflowDefinition, Rule, RuntimeExecutionState,
    RuntimeFailureObservedFact, SchemaDef, SequenceSpec, SessionAttachedFact,
    SessionContinuationAdmittedFact, SessionExecutionTreeRootFacts, SessionInheritedFact,
    SessionLifetime, SessionNodeRenamedFact, SessionPermission, SessionSpec, SpawnedCommand,
    StartedFact, StopReceivedFact, SubmitReceivedFact, TokenUsage, TreeRootFact, UnreadableReason,
    WorkflowDefinitionContent, WorkflowDefinitionName, WorkflowExecutionSummary, WorkflowInteger,
    WorkflowSourceFormat, WorkflowValue, WorkspaceWorktreePath, WorktreeInheritance,
    WorktreeInventoryEntry, WorktreeMode, NODE_STATUS_COMPLETED,
};

pub use value_objects::{
    CatalogEntry, DefinitionFile, DefinitionOrigin, DefinitionOrigins, DiagnosticsDirectory,
    InvalidFacetPath, InvalidLuaModuleName, LuaModuleName, LuarcState, ManagedWorktree,
    OriginDirectory, OriginFile, RepositoryLayer, RepositoryLayerUse, RepositoryTrust,
    UserLayerCandidates, UserLayerPlacement, WorkflowCatalog, WorkflowDiagnosticsTarget,
    WorkflowDirectory,
};
