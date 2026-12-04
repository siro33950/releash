//! Cancellation-safe activation boundary for external runtime commands.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, Notify};

use crate::usecase::workflow::runtime_error::WorkflowRuntimeError;

#[derive(Default)]
pub struct RuntimeActivationGate {
    pub(super) lock: Mutex<()>,
    cancel_requested: AtomicBool,
    cancel_notify: Notify,
}

impl RuntimeActivationGate {
    pub fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            cancel_requested: AtomicBool::new(false),
            cancel_notify: Notify::new(),
        }
    }

    pub(super) fn request_cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        self.cancel_notify.notify_one();
    }

    async fn cancelled(&self) {
        loop {
            if self.cancel_requested.load(Ordering::Acquire) {
                return;
            }
            let notified = self.cancel_notify.notified();
            if self.cancel_requested.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    pub(super) fn reset_cancel(&self) {
        self.cancel_requested.store(false, Ordering::Release);
    }
}

pub(super) async fn run_runtime_activation<F, T>(
    gate: &RuntimeActivationGate,
    execution_id: &str,
    activation_kind: &str,
    future: F,
) -> Result<T, WorkflowRuntimeError>
where
    F: Future<Output = Result<T, WorkflowRuntimeError>>,
{
    tokio::select! {
        biased;
        _ = gate.cancelled() => {
            Err(WorkflowRuntimeError::InvalidState(format!("execution {execution_id} {activation_kind} activation was cancelled")))
        }
        result = future => result,
    }
}

#[cfg(feature = "test-support")]
impl RuntimeActivationGate {
    pub fn test_lock(&self) -> &Mutex<()> {
        &self.lock
    }
}
