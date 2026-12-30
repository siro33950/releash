use crate::domain::agent_session::aggregates::ManagedPtyPresence;
use crate::domain::agent_session::PreparedProviderLaunch;
use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::terminal_surface::TerminalSurfaceOwner;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderAgentTerminalGatewayError {
    Technical(crate::domain::failure::TechnicalFailure),
    NotFound(String),
    InvalidOperation(String),
    StaleAttachment,
    OwnerConflict,
}

impl std::fmt::Display for ProviderAgentTerminalGatewayError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OwnerConflict => formatter.write_str("kind=owner_conflict"),
            Self::NotFound(message) | Self::InvalidOperation(message) => {
                formatter.write_str(message)
            }
            Self::StaleAttachment => {
                formatter.write_str("Terminal input attachment is no longer active")
            }
            Self::Technical(failure) => failure.fmt(formatter),
        }
    }
}

impl std::error::Error for ProviderAgentTerminalGatewayError {}

pub trait ProviderAgentTerminalGateway: Send + Sync {
    /// Session の provider TUI を、`owner` の terminal で、worktree `worktree_path` を作業ディレクトリにして起動する。
    ///
    /// 起動するプロセスは、起動する内容 `launch` が持つものである。この実装は、`launch` が持つ
    /// 実行ファイル、引数、環境変数を変えない。
    fn spawn(
        &self,
        owner: TerminalSurfaceOwner,
        worktree_path: &str,
        launch: PreparedProviderLaunch,
        rows: u16,
        cols: u16,
    ) -> Result<(), ProviderAgentTerminalGatewayError>;

    fn presence(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<ManagedPtyPresence, ProviderAgentTerminalGatewayError>;

    fn stop_preserving_checkpoint(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), ProviderAgentTerminalGatewayError>;

    fn delete(&self, owner: &TerminalSurfaceOwner)
        -> Result<(), ProviderAgentTerminalGatewayError>;

    fn is_current_runtime_generation(
        &self,
        owner: &TerminalSurfaceOwner,
        runtime_generation: u64,
    ) -> Result<bool, ProviderAgentTerminalGatewayError>;
}

pub trait ProviderAgentTerminalInputGateway: Send + Sync {
    /// 指示 `instruction` の全体を、`owner` の Terminal の provider へ一つの入力として渡し、確定する。
    ///
    /// provider の画面が入力を受け付けていれば、すぐに渡す。まだなら、受け付けた時点で渡す。
    /// プロセスを起こした直後でも、指示は入力欄に下書きとして残らず、会話に入力される。
    /// 成功は、渡したか、受け付けた時点で渡すように預けたことを表す。呼び出しは、渡すまで待たない。
    /// 渡すのは 1 回である。渡す前にプロセスが終わったら、指示は渡らない。
    /// Terminal が無いとき、プロセスが終わっているとき、預かっている指示の量が上限を超えるときは
    /// 失敗する。
    /// 制御文字だけの指示のように、渡す中身が無い指示は、何も渡さず、成功を返す。Terminal が無いときと、
    /// プロセスが終わっているときは、その指示でも失敗する。
    fn write_instruction(
        &self,
        owner: &TerminalSurfaceOwner,
        instruction: &str,
    ) -> Result<(), ProviderAgentTerminalGatewayError>;
}

/// AgentSession の Terminal と、そのプロセスが知らせた状態を観測する。
///
/// Terminal は、プロセスが Program Status Protocol（OSC 7501）の対応を問い合わせたら、自分で応答する。
/// 利用者が Session のタブを開いているかによらない。画面を表示している client の応答を待たない。
/// Claude は、起動時に 1 回だけ問い合わせ、端末が応答したときにだけ状態を知らせる。応答が無いと、
/// Claude が起動時の確認画面で利用者を待っていることは、どこにも現れない。Codex は、問い合わせずに
/// 状態を知らせる。
pub(crate) trait ProviderAgentTerminalObservationGateway: Send + Sync {
    fn owner_for_runtime_generation(
        &self,
        session_key: &str,
        runtime_generation: u64,
    ) -> Option<TerminalSurfaceOwner>;

    fn exited_session_owners(&self) -> Vec<(u64, TerminalSurfaceOwner, Option<i32>)>;

    /// owner の surface summary が保持する exit_code。surface 不在・実行中は None。
    fn session_exit_code(&self, owner: &TerminalSurfaceOwner) -> Option<i32>;

    /// `owner` の Terminal で、いまの世代のプロセスが知らせた状態の記録を返す。
    ///
    /// 読んでも、記録は変わらない。記録が変わらない間は、何度読んでも同じ版
    /// （`TerminalProgramStatuses::version`）の記録を返す。
    /// 返す記録は、呼んだ時点の Terminal のいまの世代のプロセスのものである。前の世代のプロセスの記録は
    /// 返さない。プロセスが 1 件も知らせていないときは、1 回も変わっていない空の記録を返す。
    /// プロセスが終わっていても、Terminal が在る間は、そのプロセスが最後に知らせた記録を返す。
    /// プロセスが状態を知らせた直後に終わっても、その状態を読めるようにするためである。
    /// Terminal が無いときは、None を返す。
    fn current_program_statuses(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<TerminalProgramStatuses>;

    /// `owner` の Terminal で、いまの世代のプロセスが知らせた状態の記録の版を返す。
    ///
    /// [`Self::current_program_statuses`] が同じ時点で返す記録の版（`TerminalProgramStatuses::version`）と
    /// 同じ値を返す。None を返す条件も同じである。
    /// 実装は、記録の本体を複製しない。記録を活動に反映するかを、記録を読む前に確かめるために使う。
    fn current_program_statuses_version(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion>;

    /// Terminal すべての owner を返す。プロセスが終わっている Terminal も含める。
    fn terminal_owners(&self) -> Vec<TerminalSurfaceOwner>;
}

#[cfg(test)]
#[path = "provider_terminal_gateway_test.rs"]
mod provider_terminal_gateway_tests;
