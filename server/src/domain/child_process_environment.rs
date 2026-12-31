//! サーバが起動する子プロセスに渡す環境変数。
//!
//! 子プロセスは、Session の provider TUI、Terminal パネルの shell、workflow の Command の 3 種である。
//! サーバが、自分と実行の文脈を子プロセスに伝える変数について、どの種類に、どの変数を、どの値で渡すかは、
//! このモジュールの型が決める。種類と、決める関数の対応は次のとおりである。
//!
//! | 種類 | 決める関数 |
//! |---|---|
//! | Session の provider TUI | `ChildProcessEnvironment::for_session` が決めた変数を起動内容が持ち、terminal で起動するときに `ChildProcessEnvironment::for_terminal_process` が terminal の変数を足す |
//! | Terminal パネルの shell | `ChildProcessEnvironment::for_terminal_shell` |
//! | Command | `ChildProcessEnvironment::for_command` |
//!
//! 実行の文脈を伝える変数は、値が何を表すかで、渡す種類が決まる。
//!
//! | 値が表すもの | 変数 | 渡す種類 |
//! |---|---|---|
//! | サーバが子プロセスを起動した worktree のパス | `RELEASH_WORKTREE_PATH` | 3 種すべて |
//! | その worktree の base branch | `RELEASH_BASE_BRANCH` | Session の provider TUI と Command。base branch が決まる場合だけ渡す |
//! | 子プロセスが属する WorkflowExecution の ID | `RELEASH_WORKFLOW_EXECUTION_ID` | workflow の Session の provider TUI と Command。単独 Session には渡さない |
//! | 子プロセスを起動した NodeExecution の ID | `RELEASH_NODE_EXECUTION_ID` | Command |
//!
//! 環境変数は、プロセスを起動した後に変えられない。このため、次の 2 つは渡す種類を絞っている。
//!
//! - `RELEASH_NODE_EXECUTION_ID` は、Session の provider TUI に渡さない。会話を引き継ぐ Session
//!   （要素の `lifetime` が `scoped` か `singleton`）は、起きているプロセスを次の呼び出しでも使うことが
//!   あるので、前の呼び出しの ID が残るためである。Session は、
//!   今回の NodeExecution の ID を、呼び出しごとに届く指示文で受け取る。
//! - `RELEASH_BASE_BRANCH` は、Terminal パネルの shell に渡さない。shell を開いたままブランチを切り替えると、
//!   値が古くなるためである。
//!
//! worktree の base branch は、子プロセスを起動するサービスの実装が求めて、種類ごとの関数に渡す。
//! base branch が決まるのは、サーバが worktree の今のブランチの base の名前を選べて
//! （`RepositoryConfig::resolve_base_branch`）、その base の参照があり、base と今のブランチに共通の祖先が
//! ある場合である。決まらない場合は、関数に base branch を渡さない。base branch を求める Git の読み取りが
//! 技術的な理由で失敗したときは、子プロセスを起動せず、起動の失敗にする。技術的でない理由で失敗したときは、
//! 決まらない場合と同じに扱う。base branch を求めることと、この失敗の扱いは、1 つの処理にまとめ、
//! Session の provider TUI を起動する実装と、Command を起動する実装が、その同じ処理を使う。
//!
//! 次の変数は、このモジュールの型が決めない。
//!
//! - `RELEASH_DATA_DIR`。子プロセスは、サーバのプロセスの環境変数から継承する。
//! - provider の hook が CLI を呼ぶときに使う変数の、名前と値。hook の設定と対になるので、hook の設定を作る実装が
//!   決める。Session に渡すことは `ChildProcessEnvironment::for_session` が決める。
//! - terminal の表示と shell の初期化の仕組みが使う変数（`TERM` など）。terminal を起動する仕組みが持つ。

use std::path::Path;

use crate::domain::workflow::CommandLaunch;

/// 子プロセスが、サーバの CLI を最初に見つける検索 path。子プロセスの `PATH` の値になる。
///
/// CLI の wrapper を置いたディレクトリ（`{data_dir}/bin`）を、サーバのプロセスの `PATH` の先頭に足した値である。
/// この値を `PATH` に受け取った子プロセスは、サーバのプロセスの `PATH` に別の `releash` があっても、
/// `releash` と、開発ビルドの `releash-dev` を、wrapper に解決する。
///
/// 作るのは、子プロセスを起動するサービスの実装である。作る前に、`{data_dir}/bin` に CLI の wrapper を用意する。
/// 用意する wrapper は、サーバが起動時に置くものと同じである。wrapper の用意、サーバのプロセスの `PATH` の読み取り、
/// この値を作ることは、1 つの処理にまとめ、3 種の子プロセスを起動する実装が、その同じ処理を使う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliSearchPath(String);

impl CliSearchPath {
    /// wrapper を置いたディレクトリ `wrapper_directory` と、サーバのプロセスの `PATH` の値 `server_path` から作る。
    ///
    /// `server_path` が空でなければ、`wrapper_directory`、`:`、`server_path` の順に並べた値にする。
    /// `server_path` が無いか空であれば、`wrapper_directory` だけにする。失敗しない。
    pub fn new(wrapper_directory: &Path, server_path: Option<&str>) -> Self {
        Self(match server_path {
            Some(path) if !path.is_empty() => format!("{}:{path}", wrapper_directory.display()),
            _ => wrapper_directory.display().to_string(),
        })
    }
}

/// サーバが、起動する子プロセスに渡す環境変数。名前と値の組を、渡す順に持つ。
/// 名前が空の変数と、同じ名前の変数 2 つを持たない。
///
/// 環境変数の列を持つ domain の型は、この型だけである。terminal で起動するプロセスの内容
/// （`TerminalProcessLaunch`）も、環境変数をこの型で持つ。
///
/// 子プロセスの種類ごとの関数が、その種類に渡す変数を決める。関数が外から受け取る変数（定義の `env` から
/// 解決した変数、hook の変数、起動内容が持つ変数）のうち、その関数が名前を決める変数と同じ名前のものは持たない。
///
/// 子プロセスは、ここに無い名前の変数を、サーバのプロセスの環境変数から継承する。
/// ここにある名前の変数は、サーバのプロセスの値ではなく、ここにある値を受け取る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildProcessEnvironment {
    variables: Vec<(String, String)>,
}

/// 名前と値の組から `ChildProcessEnvironment` を作れなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildProcessEnvironmentError {
    /// 名前が空か、空白だけの変数がある。
    NameMissing,
    /// 同じ名前の変数が 2 つある。
    NameDuplicate,
}

impl ChildProcessEnvironment {
    /// このモジュールの外で名前と値が決まった変数 `variables` から作る。順は `variables` のままにする。
    ///
    /// 使うのは、provider の hook が CLI を呼ぶときに使う変数を作る実装と、テスト用の入口が受け取った
    /// 起動内容を変換する実装である。子プロセスの種類ごとの変数は、種類ごとの関数が決める。
    /// この関数で作った値は、Session の provider TUI を起動する内容の環境変数にならない。その環境変数を
    /// 決めるのは [`Self::for_session`] だけで、起動する内容（`PreparedProviderLaunch`）が `for_session` を呼ぶ。
    ///
    /// 名前が空か空白だけの変数があれば `ChildProcessEnvironmentError::NameMissing` で、同じ名前の変数が
    /// 2 つあれば `ChildProcessEnvironmentError::NameDuplicate` で失敗する。
    pub fn new(variables: Vec<(String, String)>) -> Result<Self, ChildProcessEnvironmentError> {
        let mut names = std::collections::HashSet::with_capacity(variables.len());
        for (name, _) in &variables {
            if name.trim().is_empty() {
                return Err(ChildProcessEnvironmentError::NameMissing);
            }
            if !names.insert(name) {
                return Err(ChildProcessEnvironmentError::NameDuplicate);
            }
        }
        Ok(Self { variables })
    }

    /// AgentSession `agent_session_id` の provider TUI を起動する内容に持たせる変数を決める。失敗しない。
    ///
    /// 次の順に渡す。
    ///
    /// 1. provider の hook が CLI を呼ぶときに使う変数 `hook_variables`。`hook_variables` が持つ順である。
    /// 2. `PATH`。値は `search_path` である。
    /// 3. `RELEASH_WORKTREE_PATH`。値は、AgentSession が作業する worktree のパス `worktree_path` である。
    /// 4. `RELEASH_BASE_BRANCH`。値は、その worktree の base branch `base_branch` である。`base_branch` が
    ///    無ければ渡さない。
    /// 5. `RELEASH_WORKFLOW_EXECUTION_ID`。値は、AgentSession が属する WorkflowExecution の ID
    ///    `workflow_execution_id` である。`workflow_execution_id` が無ければ渡さない。
    /// 6. `RELEASH_SESSION_ID`。値は `agent_session_id` である。
    ///
    /// `RELEASH_NODE_EXECUTION_ID` は渡さない。
    /// `hook_variables` のうち、2 から 6 と同じ名前のものと、`RELEASH_NODE_EXECUTION_ID` は渡さない。
    /// 4 と 5 を、値が無くて渡さないときも同じである。
    /// terminal の変数は、ここでは決めない。terminal で起動するときに、[`Self::for_terminal_process`] が足す。
    ///
    /// 呼ぶのは `PreparedProviderLaunch::new` だけである。
    pub(in crate::domain) fn for_session(
        search_path: &CliSearchPath,
        agent_session_id: &str,
        worktree_path: &str,
        base_branch: Option<&str>,
        workflow_execution_id: Option<&str>,
        hook_variables: &ChildProcessEnvironment,
    ) -> Self {
        let mut variables = Vec::with_capacity(hook_variables.variables.len() + 5);
        variables.extend(
            hook_variables
                .variables
                .iter()
                .filter(|(name, _)| {
                    !matches!(
                        name.as_str(),
                        "PATH"
                            | "RELEASH_WORKTREE_PATH"
                            | "RELEASH_BASE_BRANCH"
                            | "RELEASH_WORKFLOW_EXECUTION_ID"
                            | "RELEASH_NODE_EXECUTION_ID"
                            | "RELEASH_SESSION_ID"
                    )
                })
                .cloned(),
        );
        Self::append_context(
            &mut variables,
            search_path,
            worktree_path,
            base_branch,
            workflow_execution_id,
        );
        variables.push(("RELEASH_SESSION_ID".into(), agent_session_id.into()));
        Self { variables }
    }

    /// 世代 `runtime_generation` の terminal で起動する、Terminal パネルの shell に渡す変数を決める。失敗しない。
    ///
    /// 次の順に渡す。
    ///
    /// 1. `PATH`。値は `search_path` である。
    /// 2. `RELEASH_WORKTREE_PATH`。値は、shell を開いた worktree のパス `worktree_path` である。
    /// 3. `RELEASH_PTY_ID`。値は `runtime_generation` である。
    ///
    /// `RELEASH_BASE_BRANCH`、`RELEASH_WORKFLOW_EXECUTION_ID`、`RELEASH_NODE_EXECUTION_ID` は渡さない。
    pub fn for_terminal_shell(
        search_path: &CliSearchPath,
        worktree_path: &str,
        runtime_generation: u64,
    ) -> Self {
        let mut variables = Vec::with_capacity(3);
        Self::append_context(&mut variables, search_path, worktree_path, None, None);
        variables.push(Self::pty_id(runtime_generation));
        Self { variables }
    }

    /// 世代 `runtime_generation` の terminal で、起動内容を指定して起動するプロセスに渡す変数を決める。失敗しない。
    ///
    /// 起動内容を指定して起動するプロセスは、Session の provider TUI と、テスト用の入口が指定したプロセスである。
    /// 起動内容が持つ変数 `launch_environment` を、持つ順に渡し、その後に `RELEASH_PTY_ID` に
    /// `runtime_generation` を渡す。`launch_environment` のうち、`RELEASH_PTY_ID` は渡さない。
    pub fn for_terminal_process(
        launch_environment: &ChildProcessEnvironment,
        runtime_generation: u64,
    ) -> Self {
        let mut variables = Vec::with_capacity(launch_environment.variables.len() + 1);
        let pty_id = Self::pty_id(runtime_generation);
        variables.extend(
            launch_environment
                .variables
                .iter()
                .filter(|(name, _)| *name != pty_id.0)
                .cloned(),
        );
        variables.push(pty_id);
        Self { variables }
    }

    fn pty_id(runtime_generation: u64) -> (String, String) {
        ("RELEASH_PTY_ID".into(), runtime_generation.to_string())
    }

    /// `launch` の Command に渡す変数を決める。失敗しない。
    ///
    /// 次の順に渡す。
    ///
    /// 1. 定義の `env` から解決した変数（`launch.definition_env`）。名前の順である。
    /// 2. `PATH`。値は `search_path` である。
    /// 3. `RELEASH_WORKTREE_PATH`。値は `launch.worktree_path` である。
    /// 4. `RELEASH_BASE_BRANCH`。値は、`launch.worktree_path` の worktree の base branch `base_branch` である。
    ///    `base_branch` が無ければ渡さない。
    /// 5. `RELEASH_WORKFLOW_EXECUTION_ID`。値は `launch.execution_tree_id` である。
    /// 6. `RELEASH_NODE_EXECUTION_ID`。値は `launch.node_execution_id` である。
    ///
    /// 定義の `env` から解決した変数のうち、`PATH` は渡さない。定義の `env` に `PATH` を宣言した Command も、
    /// `PATH` に `search_path` を受け取り、定義から解決した値は受け取らない。3 から 6 の名前は、定義の `env` に
    /// 宣言できない。
    pub fn for_command(
        search_path: &CliSearchPath,
        launch: &CommandLaunch,
        base_branch: Option<&str>,
    ) -> Self {
        let mut variables = Vec::with_capacity(launch.definition_env.len() + 5);
        variables.extend(
            launch
                .definition_env
                .iter()
                .filter(|(name, _)| name.as_str() != "PATH")
                .map(|(name, value)| (name.as_str().to_owned(), value.clone())),
        );
        Self::append_context(
            &mut variables,
            search_path,
            &launch.worktree_path,
            base_branch,
            Some(launch.execution_tree_id.as_str()),
        );
        variables.push((
            "RELEASH_NODE_EXECUTION_ID".into(),
            launch.node_execution_id.to_string(),
        ));
        Self { variables }
    }

    fn append_context(
        variables: &mut Vec<(String, String)>,
        search_path: &CliSearchPath,
        worktree_path: &str,
        base_branch: Option<&str>,
        workflow_execution_id: Option<&str>,
    ) {
        variables.push(("PATH".into(), search_path.0.clone()));
        variables.push(("RELEASH_WORKTREE_PATH".into(), worktree_path.into()));
        if let Some(branch) = base_branch {
            variables.push(("RELEASH_BASE_BRANCH".into(), branch.into()));
        }
        if let Some(id) = workflow_execution_id {
            variables.push(("RELEASH_WORKFLOW_EXECUTION_ID".into(), id.into()));
        }
    }

    /// 渡す変数を、名前と値の組にして、渡す順に返す。
    pub fn variables(&self) -> &[(String, String)] {
        &self.variables
    }
}

#[cfg(test)]
#[path = "child_process_environment_test.rs"]
mod child_process_environment_tests;
