use std::collections::HashMap;
use std::sync::Arc;

use futures_util::{stream::FuturesUnordered, StreamExt};
use parking_lot::Mutex;
use tokio::sync::Notify;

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
    changed: Notify,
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
            } else {
                pending.status = true;
            }
            events.changed.notify_waiters();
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
    let mut failures = 0u64;
    loop {
        let mut pending = std::mem::take(&mut *events.pending.lock());
        if !pending.status && pending.exit.is_none() {
            if failures == 0 {
                break;
            }
            tokio::select! {
                _ = events.changed.notified() => continue,
                result = statuses.wait_for_retry(failures) => {
                    if result.is_err() {
                        break;
                    }
                    pending.status = true;
                }
            }
        }
        if pending.status {
            let request = format!("program-status-{}", uuid::Uuid::new_v4());
            failures = match statuses.reflect(&owner, &request).await {
                Ok(()) => 0,
                Err(error) => {
                    log::warn!("failed to observe AgentSession program status: {error:?}");
                    if error.retryable() {
                        failures.saturating_add(1)
                    } else {
                        0
                    }
                }
            };
        }
        if let Some((generation, code)) = pending.exit {
            let request = format!("terminal-exit-{}", uuid::Uuid::new_v4());
            if let Err(error) = exits.observe_exit(&owner, generation, code, &request).await {
                log::warn!("failed to observe AgentSession terminal exit: {error:?}");
            }
        }
    }
    owner
}

#[cfg(test)]
#[path = "agent_session_terminal_observer_test.rs"]
mod agent_session_terminal_observer_tests;
