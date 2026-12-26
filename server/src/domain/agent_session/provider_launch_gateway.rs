#[cfg(any(test, feature = "test-support"))]
use std::path::Path;

use crate::domain::child_process_environment::{ChildProcessEnvironment, CliSearchPath};
use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderLifecycleUnavailableReason,
};
use crate::domain::terminal_surface::{TerminalProcessLaunch, TerminalProcessLaunchError};

use super::aggregates::ResolvedProviderExecutable;
use super::ProviderSessionLaunch;

/// Session の provider TUI を起動する内容。
///
/// 起動するプロセスの環境変数は、`ChildProcessEnvironment::for_session` が決めたものである。
/// 作る関数は `new` だけで、`new` は `for_session` を呼ぶ。`for_session` を経ていない環境変数を持つ値は作れない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedProviderLaunch {
    process: TerminalProcessLaunch,
    resource_directory: Option<std::path::PathBuf>,
    initial_hook_warning: Option<ProviderLifecycleUnavailableReason>,
}

impl PreparedProviderLaunch {
    /// AgentSession `agent_session_id` の provider TUI を起動する内容を作る。
    ///
    /// 起動するプロセスの実行ファイルは `executable`、引数は `arguments` である。
    /// 環境変数は、`ChildProcessEnvironment::for_session` が決める。`hook_variables` は、provider の hook が
    /// CLI を呼ぶときに使う変数で、`for_session` に渡す。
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
        agent_session_id: &str,
        base_branch: Option<&str>,
        resource_directory: Option<std::path::PathBuf>,
        initial_hook_warning: Option<ProviderLifecycleUnavailableReason>,
    ) -> Result<Self, TerminalProcessLaunchError> {
        let environment = ChildProcessEnvironment::for_session(
            search_path,
            agent_session_id,
            base_branch,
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
    /// Session `armed` の provider TUI を、worktree `worktree_path` で起動する内容を用意する。
    ///
    /// 起動する内容は `PreparedProviderLaunch::new` で作る。環境変数は、その中で
    /// `ChildProcessEnvironment::for_session` が決める。この実装は、どの変数を渡すかを決めず、
    /// `RELEASH_DATA_DIR` も足さない。`PreparedProviderLaunch::new` には、次を渡す。
    ///
    /// - 実行ファイル `executable` と、provider ごとの引数。
    /// - provider の hook が CLI を呼ぶときに使う変数。名前と値は、この実装が、hook の設定と合わせて決め、
    ///   `ChildProcessEnvironment::new` で作る。
    /// - `CliSearchPath`。その型の説明のとおりに作る。
    /// - AgentSession の ID。`armed` の scope が持つ。
    /// - base branch。`worktree_path` の今のブランチの実効 base である。base が決まらなければ渡さない。
    ///
    /// この実装は、Session の provider TUI の `TerminalProcessLaunch` を、自分では作らない。
    ///
    /// CLI の wrapper を用意できなかったときと、base の解決で Git の読み取りが技術的な理由で失敗したときは、
    /// `ProviderAgentLaunchGatewayError::Technical` で失敗する。`PreparedProviderLaunch::new` が失敗したときは、
    /// `ProviderAgentLaunchGatewayError::InvalidInput` で失敗する。
    fn prepare(
        &self,
        armed: &ArmedProviderLifecycle,
        executable: ResolvedProviderExecutable,
        launch: ProviderSessionLaunch,
        worktree_path: &str,
    ) -> Result<PreparedProviderLaunch, ProviderAgentLaunchGatewayError>;

    fn cleanup(&self, agent_session_id: &str) -> Result<(), ProviderAgentLaunchGatewayError>;
}
