use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::{
    ExecutionTreeId, NodeExecutionId, SessionPermission, SessionSpec, WorkflowError, WorkflowValue,
};

/// Session の Node を起動する内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSessionLaunch {
    /// 実行木が属する worktree の path。Session の所属を決める。
    pub workspace_worktree_path: String,
    /// Session が作業する worktree の path。
    pub worktree_path: String,
    pub provider: ProviderKind,
    pub model: Option<String>,
    pub permission: Option<SessionPermission>,
    pub execution_tree_id: ExecutionTreeId,
    pub node_execution_id: NodeExecutionId,
    /// Session に最初に渡す指示。
    pub initial_instruction: String,
}

impl NodeSessionLaunch {
    /// Session の定義 `spec` から、NodeExecution `node_execution_id` の Session を起動する内容を作る。
    ///
    /// provider、model、permission は `spec` の値をそのまま使う。
    pub fn new(
        spec: &SessionSpec,
        workspace_worktree_path: &str,
        worktree_path: &str,
        execution_tree_id: &ExecutionTreeId,
        node_execution_id: &NodeExecutionId,
        initial_instruction: String,
    ) -> Self {
        Self {
            workspace_worktree_path: workspace_worktree_path.to_string(),
            worktree_path: worktree_path.to_string(),
            provider: spec.provider,
            model: spec.model.clone(),
            permission: spec.permission,
            execution_tree_id: execution_tree_id.clone(),
            node_execution_id: node_execution_id.clone(),
            initial_instruction,
        }
    }
}

/// Command の Node を起動する内容。
#[derive(Clone, PartialEq, Eq)]
pub struct CommandLaunch {
    pub execution_tree_id: ExecutionTreeId,
    pub node_execution_id: NodeExecutionId,
    /// Command を実行する worktree の path。
    pub worktree_path: String,
    /// 実行する shell の command。パラメータの参照は描画済みで、secret を含みうる。
    pub command: String,
    /// 定義の `env` で宣言され、束縛から解決した環境変数。宣言の順に並ぶ。
    pub definition_env: Vec<(String, String)>,
    /// Command を実行する Session の ID。Session に属さない Command では None。
    pub session_id: Option<String>,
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
