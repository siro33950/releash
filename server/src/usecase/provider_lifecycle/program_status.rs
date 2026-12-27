use std::sync::Arc;

use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;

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
}

impl ProviderProgramStatusUsecase {
    pub(crate) fn new(
        terminal: Arc<dyn ProviderAgentTerminalObservationGateway>,
        ingress: Arc<ProviderLifecycleIngressUsecase>,
    ) -> Self {
        Self { terminal, ingress }
    }

    /// `session_key` の Terminal で、世代 `runtime_generation` のプロセスが知らせている状態の記録が
    /// 変わったことを受けて、Terminal のいまのプロセスの記録を AgentSession の活動に反映する。
    ///
    /// Terminal のいまの世代が `runtime_generation` でないとき
    /// （`ProviderAgentTerminalObservationGateway::owner_for_runtime_generation` が None）と、
    /// Terminal の owner が AgentSession でないときは、何もしない。
    pub(crate) async fn observe_change(
        &self,
        session_key: &str,
        runtime_generation: u64,
        caller_request_id: &str,
    ) -> Result<(), ProviderLifecycleIngressUsecaseError> {
        let Some(owner) = self
            .terminal
            .owner_for_runtime_generation(session_key, runtime_generation)
        else {
            return Ok(());
        };
        self.ingress
            .receive_program_statuses(&owner, caller_request_id)
            .await
    }

    /// Terminal すべてについて、いまの世代のプロセスの記録を AgentSession の活動に反映する。
    /// プロセスが終わっている Terminal も含む。
    ///
    /// 記録が変わった知らせを取りこぼしたときに呼ぶ。反映済みの記録を読み直しても、活動は変わらない。
    /// 反映に失敗した AgentSession があっても、残りの Terminal の反映を続ける。失敗が 1 つでもあれば、
    /// すべての Terminal を回った後で、最初の失敗を返す。
    pub(crate) async fn reconcile(
        &self,
        caller_request_id: &str,
    ) -> Result<(), ProviderLifecycleIngressUsecaseError> {
        let mut first_failure = None;
        for owner in self.terminal.terminal_owners() {
            if let Err(error) = self
                .ingress
                .receive_program_statuses(
                    &owner,
                    &format!("{caller_request_id}.{}", owner.stable_key()),
                )
                .await
            {
                first_failure.get_or_insert(error);
            }
        }
        first_failure.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
