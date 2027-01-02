//! workflow domain.
//!
//! This module owns workflow meaning: definitions, execution state, approvals,
//! contracts, prompts, and execution lifecycle vocabulary. External resources such as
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
    SessionConnections, StartedPrompts, StartedSession, StartedWorkplace,
};
pub use entities::{ParsedDefinition, PromptFile, WorkflowDefinition};
pub use error::{WorkflowError, WorkflowTechnicalFailure};
pub use gateway::{
    CommandProcessService, IsolatedWorktreeService, LuaEditorSupportService,
    ManagedWorktreeService, NodeDefinitionIdSource, NodeExecutionIdSource, NodeProcessReader,
    SecretValueSource, UserLayerMigrationService, WorkflowClock, WorkflowDirectoryService,
};
pub use repository::{
    ExecutionTreeArchiveCandidate, ExecutionTreeArchiveRecord, ExecutionTreeArchiveRepository,
    ExecutionTreeRepository, NodeArtifactRepository, PromptFileRepository,
    WorkflowDefinitionRepository,
};
pub use services::{contract, validation};
pub use value_objects::{
    isolated_worktree_owner, AgentActivityObservedFact, ApprovalGrantedFact, ApprovalTarget,
    ArchiveRequestedFact, Artifact, ArtifactProducedFact, CommandExit, CommandExitHandling,
    CommandLaunch, CommandOutput, CommandSpawnedFact, CommandSpec, ContractType,
    ContractValidationResult, EnvironmentVariableName, EnvironmentVariableNameError,
    ExecutionParentRef, ExecutionStatus, ExecutionStatusFilter, ExecutionTree, ExecutionTreeId,
    ExecutionTreeLaunch, ExecutionTreeRevision, FailureDisposition, Fanout, FanoutArtifactKeys,
    FanoutSlot, FanoutSpec, FieldPath, FiniteNumber, InputParam, InputParameterRef,
    IsolatedWorktree, NodeCompletionSignal, NodeCompletionSignalState, NodeDefinition,
    NodeDefinitionId, NodeDefinitionName, NodeExecution, NodeExecutionFailureKind, NodeExecutionId,
    NodeExecutionStatus, NodeFact, NodeFactMeta, NodeFactRecord, NodeKind, NodeKindName,
    NodeProcessPresence, NodeSessionLaunch, PendingNodeFact, PreparedNodeSession,
    ProcessExitedFact, PromptContents, PromptKind, PromptPath, ProviderSessionTitleObservedFact,
    ResolvedFanoutSpec, ResolvedInputSource, ResolvedNodeDefinition, ResolvedNodeKind,
    ResolvedSequenceSpec, ResolvedWorkflowDefinition, RuntimeExecutionState,
    RuntimeFailureObservedFact, SchemaDef, SequenceSpec, SessionAttachedFact,
    SessionContinuationAdmittedFact, SessionExecutionTreeRootFacts, SessionInheritedFact,
    SessionLifetime, SessionNodeRenamedFact, SessionPermission, SessionPrompts, SessionSpec,
    SpawnedCommand, StartedFact, StopReceivedFact, SubmitReceivedFact, TokenUsage, TreeRootFact,
    UnreadableReason, WorkflowDefinitionContent, WorkflowDefinitionName, WorkflowExecutionSummary,
    WorkflowInteger, WorkflowSourceFormat, WorkflowValue, WorkspaceWorktreePath,
    WorktreeInheritance, WorktreeInventoryEntry, NODE_STATUS_COMPLETED,
};
pub use value_objects::{
    CallPlacement, DefinitionErrorKind, DiagnosticKind, FanoutChild, FanoutExpansion,
    ItemDefinitionRecord, LoopGuard, NameSite, NameViolation, Next, PlacementOptions,
    ResolvedFanoutChild, ResolvedLoopGuard, ResolvedNext, ResolvedSequenceChild, ResolvedTarget,
    RouteDecision, SequenceChild, Target, ValueRef,
};

pub use value_objects::{
    CatalogEntry, DefinitionFile, DefinitionOrigin, DefinitionOrigins, DiagnosticsDirectory,
    InvalidLuaModuleName, InvalidPromptPath, LuaModuleName, LuarcState, ManagedWorktree,
    OriginDirectory, OriginFile, RepositoryLayer, RepositoryLayerUse, RepositoryTrust,
    UserLayerCandidates, UserLayerPlacement, WorkflowCatalog, WorkflowDiagnosticsTarget,
    WorkflowDirectory,
};
