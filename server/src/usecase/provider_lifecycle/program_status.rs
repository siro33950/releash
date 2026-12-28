use std::sync::Arc;

use crate::common::retry::{RetryBackoff, RetryLimiter};
use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::usecase::failure::next_attempt;

use super::{ProviderLifecycleIngressUsecase, ProviderLifecycleIngressUsecaseError};

/// provider が Terminal に知らせている状態の記録を読み、AgentSession の活動に反映する。
///
/// 記録は Terminal が持つ。この usecase は、記録が変わった知らせを、その Terminal の AgentSession へ
/// 渡す。記録を読んで活動を決めるのは、`ProviderLifecycleIngressUsecase::receive_program_statuses` である。
/// 活動は、読んだ時点の記録から決まる。知らせを取りこぼしても、次に読んだ記録から決めた活動は、
/// 知らせを 1 件ずつ反映したときと同じになる。
pub(crate) struct ProviderProgramStatusUsecase {
    terminal: Arc<dyn ProviderAgentTerminalObservationGateway>,
    ingress: Arc<ProviderLifecycleIngressUsecase>,
    limiter: Arc<RetryLimiter>,
}

impl ProviderProgramStatusUsecase {
    pub(crate) fn new(
        terminal: Arc<dyn ProviderAgentTerminalObservationGateway>,
        ingress: Arc<ProviderLifecycleIngressUsecase>,
        limiter: Arc<RetryLimiter>,
    ) -> Self {
        Self {
            terminal,
            ingress,
            limiter,
        }
    }

    pub(crate) fn owner_for_change(
        &self,
        session_key: &str,
        runtime_generation: u64,
    ) -> Option<TerminalSurfaceOwner> {
        self.terminal
            .owner_for_runtime_generation(session_key, runtime_generation)
            .filter(|owner| matches!(owner, TerminalSurfaceOwner::Session { .. }))
    }

    pub(crate) fn reconciliation_targets(&self) -> impl Iterator<Item = TerminalSurfaceOwner> {
        self.terminal
            .terminal_owners()
            .into_iter()
            .filter(|owner| matches!(owner, TerminalSurfaceOwner::Session { .. }))
    }

    pub(crate) async fn reflect(
        &self,
        owner: &TerminalSurfaceOwner,
        caller_request_id: &str,
    ) -> Result<(), ProviderLifecycleIngressUsecaseError> {
        self.ingress
            .receive_program_statuses(owner, caller_request_id)
            .await
    }

    pub(crate) async fn wait_for_retry(
        &self,
        failures: u64,
    ) -> Result<(), crate::common::operation_context::OperationStopped> {
        self.limiter.wait(RetryBackoff::RECOVERY, failures).await
    }
}

impl ProviderLifecycleIngressUsecaseError {
    pub(crate) fn retryable(&self) -> bool {
        use ProviderLifecycleIngressUsecaseError::*;
        match self {
            StorageUnavailable | Conflict => true,
            Store(error) => next_attempt(error.into()).is_some(),
            Technical(error) => next_attempt(error.into()).is_some(),
            InvalidInput | Payload(_) | Corrupt => false,
        }
    }
}

#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
