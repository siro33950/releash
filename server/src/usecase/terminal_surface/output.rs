use std::sync::Arc;

use crate::usecase::terminal_surface::error::UsecaseError;

pub struct TerminalRegistration {
    pub session_key: String,
    pub owner: crate::domain::terminal_surface::TerminalSurfaceOwner,
    pub runtime_generation: u64,
    pub latest_sequence: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceOutputEvent {
    Status {
        session_key: String,
        state: crate::domain::terminal_surface::TerminalShellState,
        sequence: u64,
    },
    Output {
        session_key: String,
        data: Arc<str>,
        sequence: u64,
    },
    Resize {
        session_key: String,
        cols: u16,
        rows: u16,
        sequence: u64,
    },
    Exit {
        state: crate::domain::terminal_surface::TerminalShellState,
        session_key: String,
        runtime_generation: u64,
        exit_code: Option<i32>,
        sequence: u64,
    },
}

impl TerminalSurfaceOutputEvent {
    pub fn session_key(&self) -> &str {
        match self {
            Self::Status { session_key, .. }
            | Self::Output { session_key, .. }
            | Self::Resize { session_key, .. }
            | Self::Exit { session_key, .. } => session_key,
        }
    }
}

pub trait TerminalSurfaceStateSink: Send + Sync {
    fn initialize(&self, registration: &TerminalRegistration) -> Result<(), UsecaseError>;
    /// Returns whether a subscription still owns the input attachment.
    fn remove(&self, registration: &TerminalRegistration) -> bool;
    fn publish(&self, registration: &TerminalRegistration, event: TerminalSurfaceOutputEvent);
}

pub trait TerminalSurfaceEventSink: Send + Sync {
    /// Returns whether a subscription still owns the input attachment.
    fn remove(&self, _runtime_generation: u64) -> bool {
        false
    }
    fn wait_output(&self, _session_key: &str) {}
    fn release_output(&self, _session_key: &str) {}

    fn publish(&self, event: TerminalSurfaceOutputEvent);

    /// `session_key` の Terminal で、世代 `runtime_generation` のプロセスが知らせている状態の記録が
    /// 変わったことを知らせる。
    ///
    /// 受け取った側は、`TerminalSurfaceEventSource` の購読へ
    /// `TerminalSurfaceEvent::ProgramStatusChanged` を流す。client へは配らない。
    fn program_status_changed(&self, session_key: &str, runtime_generation: u64);
}

pub trait TerminalSurfaceOutputControl: Send + Sync {
    fn set_state_sink(&self, sink: Arc<dyn TerminalSurfaceStateSink>) -> Result<(), UsecaseError>;
    fn initialize(&self, registration: TerminalRegistration) -> Result<(), UsecaseError>;
    fn subscribe_output(&self, session_key: &str, client: &str, units: usize);
    fn unsubscribe_output(&self, session_key: &str, client: &str);
    fn processed_output(&self, session_key: &str, client: &str, units: usize);
}
