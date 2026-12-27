#[cfg(any(test, feature = "test-support"))]
use std::path::Path;

use crate::domain::child_process_environment::{ChildProcessEnvironment, CliSearchPath};
use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderLifecycleUnavailableReason,
};
use crate::domain::terminal_surface::{TerminalProcessLaunch, TerminalProcessLaunchError};

use super::aggregates::{AgentSession, ResolvedProviderExecutable};
use super::ProviderSessionLaunch;

/// provider TUI を起動する AgentSession と、その起動のために登録した provider の lifecycle の組。
///
/// 作る関数は `new` だけで、`new` は lifecycle が AgentSession のために登録したものであることを確かめる。
/// 別の AgentSession のために登録した lifecycle と組み合わせた値は作れない。
/// 起動する内容を用意する処理（`ProviderAgentLaunchGateway::prepare`）と、起動する内容
/// （`PreparedProviderLaunch`）は、AgentSession と lifecycle を、この組でだけ受け取る。
#[derive(Debug, Clone, Copy)]
pub struct ProviderLaunchTarget<'a> {
    armed: &'a ArmedProviderLifecycle,
    session: &'a AgentSession,
}

/// `ProviderLaunchTarget` を作れなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLaunchTargetError {
    /// provider の lifecycle が、起動する AgentSession とは別の AgentSession のために登録したものである。
    LifecycleOfAnotherSession,
}

impl<'a> ProviderLaunchTarget<'a> {
    /// AgentSession `session` と、その起動のために登録した provider の lifecycle `armed` の組を作る。
    ///
    /// `armed` の scope が持つ AgentSession の ID（`ProviderLifecycleScope::agent_session_id`）が、
    /// `session` の ID と同じであれば、組を返す。違えば、
    /// `ProviderLaunchTargetError::LifecycleOfAnotherSession` で失敗する。
    pub fn new(
        armed: &'a ArmedProviderLifecycle,
        session: &'a AgentSession,
    ) -> Result<Self, ProviderLaunchTargetError> {
        if armed.scope().agent_session_id() != session.id() {
            return Err(super::ProviderLaunchTargetError::LifecycleOfAnotherSession);
        }
        Ok(Self { armed, session })
    }

    /// 起動のために登録した provider の lifecycle。
    pub fn armed(&self) -> &'a ArmedProviderLifecycle {
        self.armed
    }

    /// 起動する AgentSession。
    pub fn session(&self) -> &'a AgentSession {
        self.session
    }
}

/// Session の provider TUI を起動する内容。
///
/// 起動するプロセスの環境変数は、`ChildProcessEnvironment::for_session` が決めたものである。
/// 作る関数は `new` だけで、`new` は `for_session` を呼ぶ。`for_session` を経ていない環境変数を持つ値は作れない。
/// `new` は、起動する AgentSession と lifecycle を `ProviderLaunchTarget` で受け取る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedProviderLaunch {
    process: TerminalProcessLaunch,
    resource_directory: Option<std::path::PathBuf>,
    initial_hook_warning: Option<ProviderLifecycleUnavailableReason>,
}

impl PreparedProviderLaunch {
    /// `target` の AgentSession の provider TUI を起動する内容を作る。
    ///
    /// 起動するプロセスの実行ファイルは `executable`、引数は `arguments` である。
    /// 環境変数は、`ChildProcessEnvironment::for_session` が決める。`for_session` には、次を渡す。
    ///
    /// - `search_path`。
    /// - AgentSession の ID。`target` の AgentSession の ID である。
    /// - worktree のパス。その AgentSession が作業する worktree のパス（`AgentSession::worktree_path`）である。
    ///   隔離 worktree で動く Session では、その隔離 worktree のパスになる。
    /// - base branch `base_branch`。その worktree の base branch である。
    /// - WorkflowExecution の ID。その AgentSession が属する実行木の位置が決める
    ///   （`AgentSessionTreeLocation::workflow_execution_id`）。
    /// - `hook_variables`。provider の hook が CLI を呼ぶときに使う変数である。
    ///
    /// ID、worktree のパス、WorkflowExecution の ID は、どれも `target` の AgentSession から読む。
    /// `hook_variables` の中身は確かめない。`hook_variables` の名前と値は、hook の設定を作る実装が
    /// 決めるためである（`child_process_environment` のモジュールの説明）。`hook_variables` を `target` の
    /// lifecycle から作ることは、`ProviderAgentLaunchGateway::prepare` の実装が守る。
    ///
    /// `executable` が空か空白だけであれば、`TerminalProcessLaunchError::ExecutableMissing` で失敗する。
    #[expect(
        clippy::too_many_arguments,
        reason = "起動内容を決める値を、起動できる型にまとめずに受け取る"
    )]
    pub fn new(
        executable: impl Into<std::ffi::OsString>,
        arguments: Vec<String>,
        hook_variables: &ChildProcessEnvironment,
        search_path: &CliSearchPath,
        target: &ProviderLaunchTarget<'_>,
        base_branch: Option<&str>,
        resource_directory: Option<std::path::PathBuf>,
        initial_hook_warning: Option<ProviderLifecycleUnavailableReason>,
    ) -> Result<Self, TerminalProcessLaunchError> {
        let session = target.session();
        let environment = ChildProcessEnvironment::for_session(
            search_path,
            session.id(),
            session.worktree_path(),
            base_branch,
            session.tree_location().workflow_execution_id(),
            hook_variables,
        );
        let process = TerminalProcessLaunch::new(executable, arguments, environment)?;
        Ok(Self {
            process,
            resource_directory,
            initial_hook_warning,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn process(&self) -> &TerminalProcessLaunch {
        &self.process
    }

    pub(crate) fn into_process(self) -> TerminalProcessLaunch {
        self.process
    }

    pub fn initial_hook_warning(&self) -> Option<ProviderLifecycleUnavailableReason> {
        self.initial_hook_warning
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resource_directory(&self) -> Option<&Path> {
        self.resource_directory.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderAgentLaunchGatewayError {
    Technical(crate::domain::failure::TechnicalFailure),
    InvalidInput,
}

pub trait ProviderAgentLaunchGateway: Send + Sync {
    /// `target` の AgentSession の provider TUI を起動する内容を用意する。
    ///
    /// `target` は、起動する AgentSession と、その起動のために登録した provider の lifecycle の組である。
    /// 別の AgentSession の lifecycle と組み合わせた `target` は作れないので、この実装は、2 つの照合を
    /// 自分では行わない。
    ///
    /// 起動する内容は `PreparedProviderLaunch::new` で作る。環境変数は、その中で
    /// `ChildProcessEnvironment::for_session` が決める。この実装は、どの変数を渡すかを決めず、
    /// `RELEASH_DATA_DIR` も足さない。`PreparedProviderLaunch::new` には、次を渡す。
    ///
    /// - 実行ファイル `executable` と、provider ごとの引数。
    /// - provider の hook が CLI を呼ぶときに使う変数。名前と値は、この実装が、hook の設定と合わせて決め、
    ///   `ChildProcessEnvironment::new` で作る。lifecycle を指す値は、`target` の lifecycle から作る。
    /// - `CliSearchPath`。その型の説明のとおりに作る。
    /// - `target`。
    /// - base branch。`target` の AgentSession が作業する worktree（`AgentSession::worktree_path`）の
    ///   base branch である。`child_process_environment` のモジュールの説明のとおりに求める。
    ///   base branch が決まらなければ渡さない。
    ///
    /// この実装は、Session の provider TUI の `TerminalProcessLaunch` を、自分では作らない。
    ///
    /// CLI の wrapper を用意できなかったときと、base branch を求める Git の読み取りが技術的な理由で
    /// 失敗したときは、`ProviderAgentLaunchGatewayError::Technical` で失敗する。
    /// `PreparedProviderLaunch::new` が失敗したときは、`ProviderAgentLaunchGatewayError::InvalidInput` で失敗する。
    fn prepare(
        &self,
        target: &ProviderLaunchTarget<'_>,
        executable: ResolvedProviderExecutable,
        launch: ProviderSessionLaunch,
    ) -> Result<PreparedProviderLaunch, ProviderAgentLaunchGatewayError>;

    fn cleanup(&self, agent_session_id: &str) -> Result<(), ProviderAgentLaunchGatewayError>;
}

#[cfg(test)]
#[path = "provider_launch_gateway_test.rs"]
mod provider_launch_gateway_tests;
