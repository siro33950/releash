pub(crate) mod entities;
pub(crate) mod gateway;
pub(crate) mod value_objects;

pub use value_objects::terminal_process_launch::TerminalProcessLaunchError;
pub use value_objects::{
    InvalidProgramStatusRecordId, ProgramStatus, ProgramStatusRecordId, ProgramStatusReport,
    RootWork, RootWorkState, TerminalProcessLaunch, TerminalProcessState,
    TerminalProgramStatusesVersion, TerminalRuntimeGeneration, TerminalSurfaceCheckpoint,
    TerminalSurfaceOwner, TerminalSurfaceStartupCommand, TERMINAL_SURFACE_SCROLLBACK_ROWS,
};

pub use value_objects::TerminalShellState;
