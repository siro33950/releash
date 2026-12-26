use std::ffi::{OsStr, OsString};

use crate::domain::child_process_environment::ChildProcessEnvironment;

/// terminal で起動するプロセスの内容。実行ファイル、引数、環境変数を持つ。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalProcessLaunch {
    executable: OsString,
    arguments: Vec<String>,
    environment: ChildProcessEnvironment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalProcessLaunchError {
    ExecutableMissing,
}

impl TerminalProcessLaunch {
    /// 実行ファイル `executable`、引数 `arguments`、環境変数 `environment` から作る。
    ///
    /// `executable` が空か空白だけであれば、`TerminalProcessLaunchError::ExecutableMissing` で失敗する。
    /// 環境変数の名前は検査しない。`ChildProcessEnvironment` が、名前が空でなく重複しないことを保証する。
    pub fn new(
        executable: impl Into<OsString>,
        arguments: Vec<String>,
        environment: ChildProcessEnvironment,
    ) -> Result<Self, TerminalProcessLaunchError> {
        let executable = executable.into();
        if executable.is_empty()
            || executable
                .to_str()
                .is_some_and(|value| value.trim().is_empty())
        {
            return Err(TerminalProcessLaunchError::ExecutableMissing);
        }
        Ok(Self {
            executable,
            arguments,
            environment,
        })
    }

    pub fn executable(&self) -> &OsStr {
        &self.executable
    }

    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    pub fn environment(&self) -> &ChildProcessEnvironment {
        &self.environment
    }
}

#[cfg(test)]
#[path = "terminal_process_launch_test.rs"]
mod terminal_process_launch_tests;
