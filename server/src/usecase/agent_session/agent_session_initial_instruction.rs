use std::sync::Arc;

use crate::domain::agent_session::aggregates::AgentSessionInitialInstructionOutcome;
use crate::domain::agent_session::{
    ProviderAgentTerminalGatewayError, ProviderAgentTerminalInputGateway,
};

use super::{AgentSessionUsecase, AgentSessionUsecaseError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionInitialInstructionDeliveryOutcome {
    Delivered,
    DeliveryUnknown,
    AlreadyDispatched,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionInitialInstructionError {
    Store(crate::domain::failure::StorageFailure),
    InvalidInput,
    NotFound,
    Conflict(crate::domain::failure::StorageFailure),
    StorageUnavailable,
    Corrupt,
}

pub struct AgentSessionInitialInstructionUsecase {
    sessions: Arc<AgentSessionUsecase>,
    terminal: Arc<dyn ProviderAgentTerminalInputGateway>,
}

impl AgentSessionInitialInstructionUsecase {
    pub fn new(
        sessions: Arc<AgentSessionUsecase>,
        terminal: Arc<dyn ProviderAgentTerminalInputGateway>,
    ) -> Self {
        Self { sessions, terminal }
    }

    /// 続きの指示 `continuation` を、その宛先の AgentSession に送る。
    /// 続きの指示は、会話を引き継いだ Session への今回の呼び出しの指示である。
    /// session 側が続きの指示ごとに受理を永続化してから terminal に書くため、
    /// 同じ続きの指示の再送は書かずに `AlreadyDispatched` を返す。
    /// 指示は、provider の画面が入力を受け付けていればすぐに、まだなら受け付けた時点で、会話に入力される
    /// （`ProviderAgentTerminalInputGateway::write_instruction`）。プロセスを起こした直後でも同じである。
    /// `Delivered` は、渡したか、受け付けた時点で渡すように預けたことを表す。
    /// `write_instruction` の失敗は、理由を問わず `DeliveryUnknown` にし、受理は取り消さず、
    /// 指示を渡し直さない。Terminal が無いとき、プロセスが終わっているとき、預かりの上限を超えるときの、
    /// 書いていないことが確かな失敗も同じである。受理を永続化した後の失敗を渡し直さないのは、
    /// #2189 より前からの扱いで、#2189 は変えない。
    /// 受理してよいかは `AgentSession::admit_continuation` が決める。本文が空のとき、
    /// workflow の AgentSession でないとき、`Open` でないとき、AgentSession をいま使っている NodeExecution が
    /// 指示の対象（`continuation.node_execution_id()`）でないときは、受理せず、terminal にも書かずに
    /// `InvalidInput` で失敗する。
    pub async fn dispatch_continuation(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<AgentSessionInitialInstructionDeliveryOutcome, AgentSessionInitialInstructionError>
    {
        let agent_session_id = continuation.session_id();
        let _operation = self
            .sessions
            .lock_operation(agent_session_id)
            .await
            .map_err(map_session_error)?;
        let session = self
            .sessions
            .find(agent_session_id)
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionInitialInstructionError::NotFound)?;
        let admission = self
            .sessions
            .admit_continuation(continuation)
            .await
            .map_err(map_session_error)?;
        if admission == AgentSessionInitialInstructionOutcome::AlreadyAdmitted {
            return Ok(AgentSessionInitialInstructionDeliveryOutcome::AlreadyDispatched);
        }
        match self.write_instruction(
            &session.session().terminal_surface_owner(),
            continuation.instruction(),
        ) {
            Ok(()) => Ok(AgentSessionInitialInstructionDeliveryOutcome::Delivered),
            Err(_) => Ok(AgentSessionInitialInstructionDeliveryOutcome::DeliveryUnknown),
        }
    }

    /// 続きの指示 `continuation` を、宛先の AgentSession に配送するかを読む
    /// （`AgentSession::continuation_delivery`）。
    ///
    /// AgentSession が見つからないときは `NotFound`、AgentSession への指示として成り立たないときは
    /// `InvalidInput` で失敗する。
    pub async fn continuation_delivery(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<
        crate::domain::agent_session::aggregates::ContinuationDelivery,
        AgentSessionInitialInstructionError,
    > {
        let session = self
            .sessions
            .find(continuation.session_id())
            .await
            .map_err(map_session_error)?
            .ok_or(AgentSessionInitialInstructionError::NotFound)?;
        session
            .session()
            .continuation_delivery(continuation)
            .map_err(|_| AgentSessionInitialInstructionError::InvalidInput)
    }

    /// 続行指示を Session の一つの入力として渡す。
    fn write_instruction(
        &self,
        owner: &crate::domain::terminal_surface::TerminalSurfaceOwner,
        instruction: &str,
    ) -> Result<(), ProviderAgentTerminalGatewayError> {
        self.terminal.write_instruction(owner, instruction)
    }
}

fn map_session_error(error: AgentSessionUsecaseError) -> AgentSessionInitialInstructionError {
    match error {
        AgentSessionUsecaseError::NotFound => AgentSessionInitialInstructionError::NotFound,
        AgentSessionUsecaseError::InvalidOperation => {
            AgentSessionInitialInstructionError::InvalidInput
        }
        AgentSessionUsecaseError::Conflict => AgentSessionInitialInstructionError::Conflict(
            crate::domain::agent_session::repository::AgentSessionRepositoryError::Conflict.into(),
        ),
        AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id } => {
            AgentSessionInitialInstructionError::Conflict(
                crate::domain::agent_session::repository::AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id }.into(),
            )
        }
        AgentSessionUsecaseError::Unavailable => {
            AgentSessionInitialInstructionError::StorageUnavailable
        }
        AgentSessionUsecaseError::Store(kind) => AgentSessionInitialInstructionError::Store(kind),
        AgentSessionUsecaseError::Corrupt => AgentSessionInitialInstructionError::Corrupt,
    }
}

#[cfg(test)]
#[path = "agent_session_initial_instruction_test.rs"]
mod agent_session_initial_instruction_tests;
