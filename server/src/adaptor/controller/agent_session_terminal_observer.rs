use std::collections::HashMap;
use std::sync::Arc;

use futures_util::{stream::FuturesUnordered, StreamExt};
use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::common::operation_context::{self, Cancellation};
use crate::domain::terminal_surface::gateway::{
    TerminalSurfaceEvent, TerminalSurfaceEventReceiveError, TerminalSurfaceEventStream,
};
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::usecase::agent_session::AgentSessionExitUsecase;
use crate::usecase::provider_lifecycle::ProviderProgramStatusUsecase;

#[derive(Default)]
struct Pending {
    status: bool,
    exit: Option<(u64, Option<i32>)>,
}

#[derive(Default)]
struct SessionEvents {
    pending: Mutex<Pending>,
    exited: Notify,
}

impl Cancellation for SessionEvents {
    fn is_cancelled(&self) -> bool {
        self.pending.lock().exit.is_some()
    }
}

pub(crate) async fn run_agent_session_terminal_observer(
    mut stream: TerminalSurfaceEventStream,
    exits: Arc<AgentSessionExitUsecase>,
    statuses: Arc<ProviderProgramStatusUsecase>,
) {
    let mut active = HashMap::new();
    let mut workers = FuturesUnordered::new();
    loop {
        let event = tokio::select! {
            Some(owner) = workers.next(), if !workers.is_empty() => {
                active.remove(&owner);
                continue;
            }
            event = stream.subscription.recv() => event,
        };
        let mut schedule = |owner: TerminalSurfaceOwner, exit| {
            let events = active.entry(owner.clone()).or_insert_with(|| {
                let events = Arc::new(SessionEvents::default());
                workers.push(process_session(owner, events.clone(), &exits, &statuses));
                events
            });
            let mut pending = events.pending.lock();
            if let Some(exit) = exit {
                pending.exit = Some(exit);
                events.exited.notify_waiters();
            } else {
                pending.status = true;
            }
        };
        match event {
            Ok(TerminalSurfaceEvent::Exit {
                session_key,
                runtime_generation,
                ..
            }) => {
                if let Some(owner) = exits.exit_owner(&session_key, runtime_generation) {
                    let code = exits.exit_code(&owner);
                    schedule(owner, Some((runtime_generation, code)));
                }
            }
            Ok(TerminalSurfaceEvent::ProgramStatusChanged {
                session_key,
                runtime_generation,
            }) => {
                if let Some(owner) = statuses.owner_for_change(&session_key, runtime_generation) {
                    schedule(owner, None);
                }
            }
            Err(TerminalSurfaceEventReceiveError::Lagged(_)) => {
                for owner in statuses.reconciliation_targets() {
                    schedule(owner, None);
                }
                for (generation, owner, code) in exits.exited_sessions() {
                    schedule(owner, Some((generation, code)));
                }
            }
            Err(TerminalSurfaceEventReceiveError::Closed) => break,
        }
    }
}

// 受信と完了の取り出しは同じループで行う。処理中に届いた状態通知は最新の記録を一度読み直せばよい。
async fn process_session(
    owner: TerminalSurfaceOwner,
    events: Arc<SessionEvents>,
    exits: &AgentSessionExitUsecase,
    statuses: &ProviderProgramStatusUsecase,
) -> TerminalSurfaceOwner {
    let mut limiter =
        crate::common::concurrency::BurstLimiter::new(2, std::time::Duration::from_millis(100));
    loop {
        let status = std::mem::take(&mut events.pending.lock().status);
        if status {
            let context = operation_context::current().with_cancellation(events.clone());
            limiter
                .run(
                    operation_context::scope(context, reflect_status(statuses, &owner)),
                    || events.pending.lock().status,
                    || events.is_cancelled(),
                    &events.exited,
                )
                .await;
        }
        let exit = {
            let mut pending = events.pending.lock();
            if pending.exit.is_some() {
                pending.status = false;
            }
            pending.exit.take()
        };
        if let Some((generation, code)) = exit {
            let request = program_status_request_id();
            if let Err(error) = statuses.reflect(&owner, &request).await {
                log::warn!("failed to observe AgentSession program status before exit: {error:?}");
            }
            let request = format!("terminal-exit-{}", uuid::Uuid::new_v4());
            if let Err(error) = exits.observe_exit(&owner, generation, code, &request).await {
                log::warn!("failed to observe AgentSession terminal exit: {error:?}");
            }
        } else if !status {
            break;
        }
    }
    owner
}

fn program_status_request_id() -> String {
    format!("program-status-{}", uuid::Uuid::new_v4())
}

async fn reflect_status(statuses: &ProviderProgramStatusUsecase, owner: &TerminalSurfaceOwner) {
    let request = program_status_request_id();
    if let Err(error) = statuses.reflect_with_retry(owner, &request).await {
        log::warn!("failed to observe AgentSession program status: {error:?}");
    }
}

#[cfg(test)]
#[path = "agent_session_terminal_observer_test.rs"]
mod agent_session_terminal_observer_tests;
