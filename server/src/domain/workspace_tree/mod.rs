//! Bounded Workspace/Session query domain.
//!
//! WorkspaceTree is restored from canonical execution/node/session records and
//! has no dedicated persistence or CAS lifecycle.

mod archived_history;
pub(crate) mod entities;
mod execution_fold;
mod projection;
pub(crate) mod repository;
pub(crate) mod services;
pub(crate) mod value_objects;
pub(crate) mod visible;

pub use archived_history::ArchivedExecution;
pub use entities::{WorkspaceTree, WorkspaceTreeProjector};
pub use execution_fold::{ExecutionTreeFold, FoldedExecutionTree};
pub use projection::{runtime_snapshot_nodes, RuntimeSnapshotNodeProjection};
pub use repository::WorkspaceTreeRepository;
pub use services::{WorkspacePublicRoot, WorkspaceTreeVisibilityPolicy};
pub use value_objects::{
    WorkspaceCommandResult, WorkspaceIdentity, WorkspaceNodeKind, WorkspaceNodeSessionProjection,
    WorkspaceNodeStatus, WorkspaceNodeStatusClassification, WorkspaceStructureFact,
    WorkspaceTreeNode,
};
pub(crate) use value_objects::{WorkspaceExecution, WorkspaceNodeClassification};
pub(crate) use visible::WorkspaceVisibleNode;

pub(crate) mod card;

#[cfg(test)]
mod test_helpers;
