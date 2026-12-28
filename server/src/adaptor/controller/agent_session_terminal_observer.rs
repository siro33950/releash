use std::sync::Arc;

use crate::domain::terminal_surface::gateway::{
    TerminalSurfaceEvent, TerminalSurfaceEventReceiveError, TerminalSurfaceEventStream,
};
use crate::usecase::agent_session::AgentSessionExitUsecase;
use crate::usecase::provider_lifecycle::ProviderProgramStatusUsecase;

pub(crate) async fn run_agent_session_terminal_observer(
    stream: TerminalSurfaceEventStream,
    usecase: Arc<AgentSessionExitUsecase>,
    program_status: Arc<ProviderProgramStatusUsecase>,
) {
    tokio::select! {
        _ = receive_events(stream, &usecase, &program_status) => {}
        _ = retry_program_statuses(&program_status) => {}
    }
}

async fn retry_program_statuses(program_status: &ProviderProgramStatusUsecase) {
    let mut failures = 1u64;
    while program_status.wait_for_retry(failures).await.is_ok() {
        match program_status
            .retry_pending(&format!("program-status-retry-{}", uuid::Uuid::new_v4()))
            .await
        {
            Ok(()) => failures = 1,
            Err(error) => {
                failures = failures.saturating_add(1);
                log::warn!("failed to retry AgentSession program statuses: {error:?}");
            }
        }
    }
}

async fn receive_events(
    mut stream: TerminalSurfaceEventStream,
    usecase: &AgentSessionExitUsecase,
    program_status: &ProviderProgramStatusUsecase,
) {
    loop {
        match stream.subscription.recv().await {
            Ok(TerminalSurfaceEvent::Exit {
                session_key,
                runtime_generation,
                sequence,
                ..
            }) => {
                if let Err(error) = usecase
                    .observe_exit(
                        &session_key,
                        runtime_generation,
                        &format!("terminal-exit-{sequence}-{}", uuid::Uuid::new_v4()),
                    )
                    .await
                {
                    log::warn!("failed to observe AgentSession terminal exit: {error:?}");
                }
            }
            Ok(TerminalSurfaceEvent::ProgramStatusChanged {
                session_key,
                runtime_generation,
            }) => {
                if let Err(error) = program_status
                    .observe_change(
                        &session_key,
                        runtime_generation,
                        &format!("program-status-{}", uuid::Uuid::new_v4()),
                    )
                    .await
                {
                    log::warn!("failed to observe AgentSession program status: {error:?}");
                }
            }
            Err(TerminalSurfaceEventReceiveError::Lagged(_)) => {
                if let Err(error) = usecase
                    .reconcile_exited(&format!("terminal-exit-reconcile-{}", uuid::Uuid::new_v4()))
                    .await
                {
                    log::warn!("failed to reconcile AgentSession terminal exits: {error:?}");
                }
                if let Err(error) = program_status
                    .reconcile(&format!(
                        "program-status-reconcile-{}",
                        uuid::Uuid::new_v4()
                    ))
                    .await
                {
                    log::warn!("failed to reconcile AgentSession program statuses: {error:?}");
                }
            }
            Err(TerminalSurfaceEventReceiveError::Closed) => break,
        }
    }
}

#[cfg(test)]
#[path = "agent_session_terminal_observer_test.rs"]
mod agent_session_terminal_observer_tests;
