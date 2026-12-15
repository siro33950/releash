//! External interaction ports for workflow.

use crate::domain::workflow::{NodeExecutionId, WorkflowError};

/// サーバの定義フォルダを利用できる状態にするサービス。
pub trait WorkflowDirectoryService: Send + Sync {
    /// サーバの定義フォルダを利用できる状態にして返す。
    fn prepare(&self) -> Result<crate::domain::workflow::WorkflowDirectory, WorkflowError>;
}

/// 管理対象の worktree の path を解決するサービス。
#[async_trait::async_trait]
pub trait ManagedWorktreeService: Send + Sync {
    /// 設定済みのリポジトリが持つ worktree の path を、正規の path にして返す。
    ///
    /// 設定済みのリポジトリの worktree でない path では失敗する。
    async fn resolve(&self, worktree_path: &str) -> Result<String, WorkflowError>;
}

#[async_trait::async_trait]
pub trait IsolatedWorktreeService: Send + Sync {
    async fn repository_root(&self, worktree_path: &str) -> Result<String, WorkflowError>;
    /// 専用の worktree `worktree` を、`parent_worktree_path` の worktree から分けて用意済みにする。
    ///
    /// 既に用意してあれば何もしない。用意してある worktree が `worktree` の path・リポジトリ・
    /// branch と合わないとき、用意できないときは失敗する。
    async fn ensure_created(
        &self,
        parent_worktree_path: &str,
        worktree: &crate::domain::workflow::IsolatedWorktree,
    ) -> Result<(), WorkflowError>;
    /// `worktree_path` に worktree のディレクトリがあるかを返す。
    ///
    /// 在るかどうかを確かめられないときは、技術的な失敗で失敗する。業務の失敗は無い。
    async fn exists(
        &self,
        worktree_path: &str,
    ) -> Result<bool, crate::domain::failure::TechnicalFailure>;
}

pub trait NodeProcessReader: Send + Sync {
    fn presence(
        &self,
        workspace: &str,
        node_execution_id: &NodeExecutionId,
        kind: crate::domain::workflow::NodeKindName,
        session_id: Option<&str>,
    ) -> Result<crate::domain::workflow::NodeProcessPresence, crate::domain::workflow::WorkflowError>;
}

/// Node の定義の ID を採番するサービス。
pub trait NodeDefinitionIdSource: Send + Sync {
    /// まだ使われていない ID を返す。
    fn next_id(&self) -> crate::domain::workflow::NodeDefinitionId;
}

/// NodeExecution の ID を採番するサービス。
pub trait NodeExecutionIdSource: Send + Sync {
    /// まだ使われていない ID を返す。
    fn next_id(&self) -> NodeExecutionId;
}

/// Command の Node の Command を起動し、終わりを待って結果を得て、止めるサービス。
#[async_trait::async_trait]
pub trait CommandProcessService: Send + Sync {
    /// `launch` の Command を起動する。
    ///
    /// 起動できなかったときは、技術的な失敗で失敗する。文言は
    /// `failed to spawn command: <理由>` か `failed to prepare command: <理由>` である。
    fn start(
        &self,
        launch: &crate::domain::workflow::CommandLaunch,
    ) -> Result<crate::domain::workflow::SpawnedCommand, WorkflowError>;

    /// NodeExecution `node_execution_id` の Command の終わりを待ち、終わり方を返す。
    ///
    /// Command を起動していない NodeExecution と、既に終わりを待った NodeExecution では、
    /// すぐに `CommandExit::Failed` を返す。待てなかった理由は、種類を分けない技術的な失敗の文言に入る。
    async fn wait_exit(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> crate::domain::workflow::CommandExit;

    /// NodeExecution `node_execution_id` の Command を止める。
    ///
    /// 終わりの待ちは、終わり方として `CommandExit::Cancelled` を受け取る。
    /// 止める Command が無ければ何もしない。
    fn stop(&self, node_execution_id: &NodeExecutionId);

    /// 開始を記録しなかった NodeExecution `node_execution_id` の Command を、すぐに止める。
    ///
    /// 終わり方は誰にも届かない。止める Command が無ければ何もしない。
    fn abort(&self, node_execution_id: &NodeExecutionId);
}

/// workflow の事実に記録する時刻を返すサービス。
pub trait WorkflowClock: Send + Sync {
    /// 今の時刻。UNIX 時刻の秒である。
    fn now(&self) -> f64;
}

/// Artifact と表示から伏せる secret の値を返すサービス。
pub trait SecretValueSource: Send + Sync {
    /// 設定済みの secret の値と、環境変数から集めた secret の値を、
    /// `secret_masker::normalize_secret_values` で整えて返す。読めない設定は無いものとする。
    fn secret_values(&self) -> Vec<String>;
}
