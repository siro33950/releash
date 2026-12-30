use std::sync::Arc;

use crate::common::retry::{RetryBackoff, RetryLimiter};
use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
use crate::domain::terminal_surface::TerminalSurfaceOwner;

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
            .filter(TerminalSurfaceOwner::accepts_program_status)
    }

    pub(crate) fn reconciliation_targets(&self) -> impl Iterator<Item = TerminalSurfaceOwner> {
        self.terminal
            .terminal_owners()
            .into_iter()
            .filter(TerminalSurfaceOwner::accepts_program_status)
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

    /// `owner` の Terminal の記録を活動に反映する（[`Self::reflect`]）。再試行できる失敗
    /// （`ProviderLifecycleIngressUsecaseError::retryable`）なら、`RetryBackoff::RECOVERY` の間隔で
    /// 待ってから、やり直す。再試行できない失敗は、そのまま返す。
    ///
    /// 待ちを止めるのは、この操作を包む実行の文脈（`crate::common::operation_context`）の期限と
    /// 取り消しだけである。止まったら、最後の失敗を返す。この操作は、プロセスの終了の知らせを引数に
    /// 取らない。呼び出し側は、同じ Terminal のプロセスの終了の知らせが届くと取り消される文脈で、
    /// この操作を包む。終了の処理を、再試行の待ちで遅らせないためである。
    ///
    /// 呼び出し側は、プロセスの終了を処理する直前に、その取り消しを掛けずに、[`Self::reflect`] を
    /// 1 回だけ呼ぶ。失敗しても、やり直さずに、終了を処理する。取り消しで反映できなかった記録を、
    /// 終了の処理の前に反映するためである。Terminal は、プロセスが終わった後も、そのプロセスが最後に
    /// 知らせた記録を返す（`ProviderAgentTerminalObservationGateway::current_program_statuses`）。
    /// プロセスが状態を知らせた直後に終わり、その反映が 1 度失敗しても、知らせた状態で活動が決まる。
    /// 反映し終えた記録なら、[`Self::reflect`] は記録を読まずに終える。
    ///
    /// 終了を処理した後は、終わったプロセスの記録を読んでも、活動に反映されない。会話の進み具合が、
    /// 居なくなったプロセスの記録を反映しないからである（`ConversationProgress::process_exited`）。
    /// 呼び出し側は、終了を処理した後に届いた知らせと、購読の取りこぼしの後の読み直しを、選り分けずに
    /// この操作と [`Self::reflect`] に渡してよい。
    pub(crate) async fn reflect_with_retry(
        &self,
        owner: &TerminalSurfaceOwner,
        request: &str,
    ) -> Result<(), ProviderLifecycleIngressUsecaseError> {
        crate::common::retry::attempts(
            RetryBackoff::RECOVERY,
            &self.limiter,
            |error: &ProviderLifecycleIngressUsecaseError| {
                error
                    .retryable()
                    .then_some(crate::common::retry::AttemptProgress::Continue)
            },
            |_| self.reflect(owner, request),
        )
        .await
    }
}
#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
