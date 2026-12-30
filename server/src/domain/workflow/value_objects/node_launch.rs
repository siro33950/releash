use std::collections::BTreeMap;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::{
    EnvironmentVariableName, ExecutionTreeId, NodeExecutionId, SessionPermission, SessionSpec,
    WorkflowError, WorkflowValue,
};

/// NodeExecution の Session として用意した AgentSession と、その宛先（実行木と NodeExecution）。
///
/// 作れるのは、用意した AgentSession だけである（`AgentSession::prepared_node_session`）。AgentSession が、
/// 自分の ID と、自分を用意したときの宛先から作る。項目は読むことしかできない。
/// 接続（`ExecutionTree::attach_prepared_session`）、起動、取り消しは、この値を受け取る。
/// ある NodeExecution のために用意した Session を、別の NodeExecution と組み合わせられない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedNodeSession {
    execution_tree_id: ExecutionTreeId,
    node_execution_id: NodeExecutionId,
    session_id: String,
}

impl PreparedNodeSession {
    /// AgentSession `session_id` と、その AgentSession を用意したときの宛先で作る。
    pub(in crate::domain) fn new(
        execution_tree_id: ExecutionTreeId,
        node_execution_id: NodeExecutionId,
        session_id: String,
    ) -> Self {
        Self {
            execution_tree_id,
            node_execution_id,
            session_id,
        }
    }

    /// Session を接続する NodeExecution を持つ実行木。
    pub fn execution_tree_id(&self) -> &ExecutionTreeId {
        &self.execution_tree_id
    }

    /// Session を接続する NodeExecution。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        &self.node_execution_id
    }

    /// 用意した AgentSession の ID。
    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// Session の Node を起動する内容。
///
/// 宛先（実行木と NodeExecution）と、起動する内容（Session の定義、作業場所、provider の system prompt に
/// 足す文言、最初に渡す指示）を、1 つの値に結び付ける。最初に渡す指示は、宛先の NodeExecution への
/// 提出先を書き込んである。
/// 作れるのは実行木だけである（`StartedPrompts::session_leaf_launch`）。項目は読むことしかできないので、
/// 呼び出し元は、宛先と内容を別の組み合わせに差し替えられない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSessionLaunch {
    workspace_worktree_path: String,
    worktree_path: String,
    provider: ProviderKind,
    model: Option<String>,
    permission: Option<SessionPermission>,
    execution_tree_id: ExecutionTreeId,
    node_execution_id: NodeExecutionId,
    system_prompt: Option<String>,
    initial_instruction: String,
    succeeded_sessions: Vec<String>,
}

impl NodeSessionLaunch {
    /// Session の定義 `spec` から、NodeExecution `node_execution_id` の Session を起動する内容を作る。
    ///
    /// provider、model、permission は `spec` の値をそのまま使う。
    /// `system_prompt` は、`prompts` の `system` のファイルの本文から決めた文言
    /// （`PromptContents::system_prompt`）である。`system` を書かない Session では無い。
    pub(in crate::domain::workflow) fn new(
        spec: &SessionSpec,
        workspace_worktree_path: &str,
        worktree_path: &str,
        execution_tree_id: ExecutionTreeId,
        node_execution_id: &NodeExecutionId,
        system_prompt: Option<String>,
        initial_instruction: String,
    ) -> Self {
        Self {
            workspace_worktree_path: workspace_worktree_path.to_string(),
            worktree_path: worktree_path.to_string(),
            provider: spec.provider,
            model: spec.model.clone(),
            permission: spec.permission,
            execution_tree_id,
            node_execution_id: node_execution_id.clone(),
            system_prompt,
            initial_instruction,
            succeeded_sessions: Vec::new(),
        }
    }

    /// 宛先の NodeExecution が後を継いだ attempt の Session `sessions` を持たせる。
    /// 渡すのは実行木である（`ExecutionTree::superseded_sessions`）。
    pub(in crate::domain::workflow) fn succeeding(mut self, sessions: Vec<String>) -> Self {
        self.succeeded_sessions = sessions;
        self
    }

    /// 実行木が属する worktree の path。Session の所属を決める。
    pub fn workspace_worktree_path(&self) -> &str {
        &self.workspace_worktree_path
    }

    /// Session が作業する worktree の path。
    pub fn worktree_path(&self) -> &str {
        &self.worktree_path
    }

    pub fn provider(&self) -> ProviderKind {
        self.provider
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn permission(&self) -> Option<SessionPermission> {
        self.permission
    }

    /// 起動する Session を持つ実行木。
    pub fn execution_tree_id(&self) -> &ExecutionTreeId {
        &self.execution_tree_id
    }

    /// 起動する Session を接続する NodeExecution。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        &self.node_execution_id
    }

    /// 宛先の NodeExecution が後を継いだ attempt が接続した Session の ID。新しい順である
    /// （`ExecutionTree::superseded_sessions`）。起動する Session が、どの Session の後を継ぐかを表す。
    pub fn succeeded_sessions(&self) -> &[String] {
        &self.succeeded_sessions
    }

    /// provider の system prompt に足す文言。`system` を書かない Session では無い。
    /// 最初に渡す指示には入っていない。
    pub fn system_prompt(&self) -> Option<&str> {
        self.system_prompt.as_deref()
    }

    /// Session に最初に渡す指示。`prompts` の `user` のファイルの本文、input の値、提出の手順の順である。
    pub fn initial_instruction(&self) -> &str {
        &self.initial_instruction
    }
}

/// Command の Node を起動する内容。
#[derive(Clone, PartialEq, Eq)]
pub struct CommandLaunch {
    pub execution_tree_id: ExecutionTreeId,
    pub node_execution_id: NodeExecutionId,
    /// Command を実行する worktree の path。
    pub worktree_path: String,
    /// 実行する shell の command。定義の `run` に書いた文字列そのままである。
    pub command: String,
    /// 定義の `env` で宣言され、束縛から解決した環境変数。名前から値を引く。
    /// このうち Command に渡す変数は、`ChildProcessEnvironment::for_command` が決める。
    pub definition_env: BTreeMap<EnvironmentVariableName, String>,
}

/// 起動した Command の process。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnedCommand {
    /// Command を実行した shell。事実に記録する。
    pub shell: String,
}

/// 終了した Command の出力。
#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
    /// `stdout` を JSON として読めたときの値。読めないときは `None`。
    pub stdout_value: Option<WorkflowValue>,
}

/// Command の process の終わり方。
#[derive(Debug, Clone, PartialEq)]
pub enum CommandExit {
    /// process が終了し、出力を読めた。
    Exited(CommandOutput),
    /// 止める要求で process を止めた。
    Cancelled,
    /// process の終了か出力を読めなかった。技術的な失敗として持つ。
    Failed(crate::domain::workflow::WorkflowTechnicalFailure),
}

/// Command の終わり方から決まる、その Node の扱い。
#[derive(Debug, Clone, PartialEq)]
pub enum CommandExitHandling {
    /// 出力を Node の結果として記録する。
    RecordOutput(CommandOutput),
    /// 取り消しとして扱い、何も記録しない。
    RecordNothing,
    /// 理由 `reason` で Node の失敗にする。
    Fail { reason: String },
}

impl CommandExit {
    /// この終わり方を受けて、Node をどう扱うかを決める。失敗しない。
    ///
    /// 終了して出力を読めたら出力を記録し、止める要求で止めたら何も記録しない。
    /// 終了か出力を読めなかったら、`command runtime failed: <失敗の内容>` を理由に Node の失敗にする。
    pub fn handling(self) -> CommandExitHandling {
        match self {
            Self::Exited(output) => CommandExitHandling::RecordOutput(output),
            Self::Cancelled => CommandExitHandling::RecordNothing,
            Self::Failed(error) => CommandExitHandling::Fail {
                reason: format!("command runtime failed: {error}"),
            },
        }
    }
}

impl CommandExitHandling {
    /// 出力を記録できなかった失敗 `error` を、Node の失敗の理由にする。失敗しない。
    ///
    /// 理由は `command completion failed: <失敗の文言>` である。
    pub fn output_record_failure_reason(error: &WorkflowError) -> String {
        format!("command completion failed: {error}")
    }
}

#[cfg(test)]
#[path = "node_launch_test.rs"]
mod node_launch_tests;
