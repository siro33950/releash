mod terminal_program_statuses;
pub(crate) mod terminal_surface;
mod terminal_surface_input_ingress;
mod terminal_surface_registry;
mod terminal_surface_runtime_lifecycle;

pub use terminal_program_statuses::TerminalProgramStatuses;
pub use terminal_surface::{TerminalSurface, TerminalSurfaceSummary};
pub use terminal_surface_input_ingress::{
    TerminalSurfaceInputIngressError, TerminalSurfaceInputIngressRegistry,
};
pub use terminal_surface_registry::{
    TerminalSurfacePaste, TerminalSurfacePasteError, TerminalSurfaceRegistry,
    TerminalSurfaceSpawnReservation, TerminalSurfaceSpawnReservationError,
    TerminalSurfaceWriteTargetError,
};
pub use terminal_surface_runtime_lifecycle::{
    TerminalSurfaceMutationRejected, TerminalSurfaceRuntimeLifecycle,
};

mod terminal_shell_status;
pub use terminal_shell_status::TerminalShellStatus;
