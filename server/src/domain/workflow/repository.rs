//! Persistence ports for workflow.
//!
//! Implementations live in `adaptor/gateway/workflow/`; durable execution reads
//! are provided by the canonical workspace query port.

use crate::domain::workflow::entities::workflow_execution::{
    ExecutionTree, ExecutionTreeStart, StartedPrompts,
};
use crate::domain::workflow::value_objects::{
    ExecutionTreeId, ExecutionTreeRevision, NodeExecutionId,
};
use crate::domain::workflow::{
    CatalogEntry, DefinitionOrigins, OriginFile, PendingNodeFact, PromptFile, PromptPath,
    WorkflowCatalog, WorkflowDefinition, WorkflowError,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeArchiveRecord {
    pub execution_id: String,
    pub archived_at: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionTreeArchiveCandidate {
    pub execution_id: String,
    pub worktree_path: String,
    pub workspace_identity: String,
    pub repository_root: Option<String>,
}

/// 実行木を保存する。
///
/// 開始時の本文（`StartedPrompts`）は、実行木の事実とは別に読む。読むのは `find_started_prompts` だけである。
/// `find` と `find_tree_id_of_node` は、開始時の本文を読まない。
/// 実行木の事実を読むほかの読み取り（Workspace の一覧など）も、開始時の本文を読まない。
#[async_trait::async_trait]
pub trait ExecutionTreeRepository: Send + Sync {
    /// まだ使われていない実行木の ID を返す。
    ///
    /// ID は UUID（version 4）を文字列にしたものである。
    fn next_id(&self) -> ExecutionTreeId;
    /// 新しい実行木の開始の記録 `start` を記録する。
    ///
    /// 開始の事実の最初の 1 件（実行木の開始）と開始時の本文は、1 回の書き込みで記録する。
    /// 両方を記録するか、どちらも記録しない。この書き込みが、記録先の 1 回の書き込みの上限を超えるときは、
    /// 何も記録せずに、容量の超過の失敗で失敗する。
    /// 残りの開始の事実は、その後に、この変更の前と同じ規則で記録する。
    /// 残りが実行木の完了の事実を含むときは、残りの全部を 1 回の書き込みで記録する。全部を記録するか、どれも記録しない。
    /// この書き込みが、記録先の 1 回の書き込みの上限を超えるときは、残りをどれも記録せずに、容量の超過の失敗で失敗する。
    /// 含まないときは、1 件ずつ記録する。このとき、件数と合計の大きさに上限は無い。
    /// 残りの事実の記録に失敗すると、それまでに記録した事実と本文は残る。
    ///
    /// 記録した開始時の本文は、実行木の記録がある間、変わらずに残る。
    /// サーバを再起動しても、実行木をアーカイブして復元しても、同じ内容を読める。
    async fn append_start(&self, start: &ExecutionTreeStart<'_>) -> Result<(), WorkflowError>;

    /// 実行木 `tree` と、その開始時の本文の組を返す。
    ///
    /// 記録から読んだ PromptFile のパスと本文の組を、`ExecutionTree::started_prompts` に渡して作る。
    /// 開始時の本文を記録していない実行木では、空の組を渡す。
    /// 記録が `tree` の定義と合わないときは、`ExecutionTree::started_prompts` の失敗で失敗する。
    /// 記録を読めないとき、記録先を使えないとき、記録された PromptFile のパスが PromptFile のパスの書き方に
    /// 合わない（記録が壊れている）ときは、技術的な失敗で失敗する。
    async fn find_started_prompts<'a>(
        &self,
        tree: &'a ExecutionTree,
    ) -> Result<StartedPrompts<'a>, WorkflowError>;

    /// 実行木 `id` を事実から導いて返す。実行木が無いときは None。
    ///
    /// 実行木は、読んだ行の head の版とともに返す。
    /// 読み込めない実行木も、状態が「読み込めない」の実行木として同じ形で返す。
    /// 事実から実行木を導けないとき、読み戻せない事実を含む実行木の所属も読めないとき、
    /// 記録を読めないとき、記録先を使えないときは、技術的な失敗で失敗する。
    async fn find(
        &self,
        id: &ExecutionTreeId,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError>;

    /// NodeExecution `node_execution_id` が属する実行木の ID を返す。見つからないときは None。
    ///
    /// 記録を読めないとき、記録先を使えないとき、記録された実行木の ID が実行木の ID の形でない
    /// （記録が壊れている）ときは、技術的な失敗で失敗する。
    async fn find_tree_id_of_node(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<ExecutionTreeId>, WorkflowError>;

    /// 版が `expected` の実行木 `id` に、事実 `facts` をまとめて追記し、追記した後の版を返す。
    ///
    /// 全部を記録するか、どれも記録しない。実行木の版が `expected` でなければ、何も記録せず
    /// `WorkflowError::Conflict`（`execution '<id>' changed before commit`）で失敗する。
    async fn append(
        &self,
        id: &ExecutionTreeId,
        expected: ExecutionTreeRevision,
        facts: &[PendingNodeFact],
    ) -> Result<ExecutionTreeRevision, WorkflowError>;
}

/// 実行木のアーカイブと復元を記録し、その対象を読む。
///
/// 最初の事実が持つ所属の情報を読めない実行木は、どのメソッドも対象にしない。
/// 一覧は返さず、ID を指定した読み取りと操作は `WorkflowError::NotFound` を返す。
#[async_trait::async_trait]
pub trait ExecutionTreeArchiveRepository: Send + Sync {
    async fn location(
        &self,
        execution_id: &str,
    ) -> Result<ExecutionTreeArchiveCandidate, WorkflowError>;
    fn worktree_identity(&self, path: &str) -> Result<String, WorkflowError>;
    async fn worktree_target_page(
        &self,
        worktree_path: &str,
        after: Option<&str>,
    ) -> Result<Vec<ExecutionTreeArchiveCandidate>, WorkflowError>;
    async fn candidate_page(
        &self,
        after: Option<&str>,
    ) -> Result<Vec<ExecutionTreeArchiveCandidate>, WorkflowError>;
    async fn record_repository_root(
        &self,
        execution_id: &str,
        repository_root: &str,
        timestamp: f64,
    ) -> Result<(), WorkflowError>;
    /// 実行木をアーカイブする。完了していない実行木、完了した実行木、読み込めない実行木を、
    /// 同じメソッドでアーカイブする。アーカイブ済みの実行木では、何も記録しない。
    async fn archive(
        &self,
        execution_id: &ExecutionTreeId,
        archived_at: f64,
    ) -> Result<(), WorkflowError>;
    async fn restore(
        &self,
        execution_id: &ExecutionTreeId,
        restored_at: f64,
    ) -> Result<(), WorkflowError>;
}

/// Node が出した Artifact を取得する。
#[async_trait::async_trait]
pub trait NodeArtifactRepository: Send + Sync {
    /// 実行木 `tree` で、表示名 `display_name` の Node が最後に出した Artifact を返す。
    ///
    /// 表示名から定義の ID への解決と、最後の Artifact の選択は、
    /// `artifact_query::latest_artifact_by_display_name` の規則で決める。
    /// 定義はあるが Artifact がまだ無いときは None を返す。
    /// 取得の失敗は、`artifact_query::latest_artifact_by_display_name` が返す失敗をそのまま返す。
    async fn latest_by_display_name(
        &self,
        tree: &ExecutionTreeId,
        display_name: &str,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError>;

    /// NodeExecution `node_execution_id` が最後に出した Artifact を返す。
    ///
    /// Artifact がまだ無いときは None を返す。
    async fn latest_by_node_execution(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<crate::domain::workflow::Artifact>, WorkflowError>;
}

/// workflow 定義の目録と、目録の定義を取得する。
#[async_trait::async_trait]
pub trait WorkflowDefinitionRepository: Send + Sync {
    /// 層の並び `origins` の目録を返す。
    ///
    /// `origins.directories()` の各層のディレクトリの直下にあるファイルを `OriginDirectory::child` で表して並べ、
    /// `WorkflowCatalog::new` で目録にする。`origins.directories()` に無い層のディレクトリは読まない。
    /// サブフォルダの中は読まない。ディレクトリが無い層は、ファイルが無いものとして扱う。
    /// path にディレクトリでないものがある層は、`OriginDirectory::non_directory_is_absent` が真なら、
    /// ディレクトリが無い層と同じに扱う。どの層でそう扱うかを、gateway は決めない。
    /// ただし `OriginDirectory::must_exist` が真のディレクトリが無いときは、
    /// `WorkflowError::NotFound`（`directory does not exist: <ディレクトリ>`）で失敗する。
    /// ディレクトリを読めないときは、技術的な失敗で失敗する。
    async fn catalog(&self, origins: &DefinitionOrigins) -> Result<WorkflowCatalog, WorkflowError>;

    /// 層の並び `origins` の目録の 1 件 `entry` の定義を取得する。
    ///
    /// Lua の定義と部品が書いた `require` のうち、Releash が提供する部品の名前でないものは、次のとおりに読む。
    /// `require` がどのファイルを読むかと、探す順は、domain の型が決める。この trait の実装は、それを変えない。
    ///
    /// - 名前を `LuaModuleName::new` で Lua ファイルの名前にする。書き方に合わない名前は、`InvalidLuaModuleName` の
    ///   表示を message にした `WFS011` の Error の Diagnostic になる。
    /// - `origins.module_files(名前)` のファイルを先頭から確かめ、最初に在るファイルを読む。
    ///   ほかのファイルは読まない。
    /// - どのファイルも無い `require` は、`WFS011` の Error の Diagnostic になる。
    ///
    /// 評価環境が外部 I/O を持たないことと、メモリ量と命令数の上限は、層の数に関わらず変えない。
    ///
    /// 定義ファイルを解釈する処理を `WorkflowDefinition::restore` に渡して復元する。
    /// ファイルを読めないとき、解釈か検査で誤りがあるときも、その結果を持つ定義を返し、失敗にしない。
    /// ファイルを読めないときの解釈の結果は、`WFS001` の Error の Diagnostic 1 件を持つ
    /// `ParsedDefinition::Invalid` である。Diagnostic の stage は `ParseShape`、message は
    /// `ワークフロー '<名前>' の読み込みに失敗: <失敗>` である。
    /// 内容の `name` は `entry.name()` である。定義ファイルに書いた `name` と `builtin` は、
    /// 未知の項目として扱う。PromptFile の参照は確かめない。
    async fn get(
        &self,
        origins: &DefinitionOrigins,
        entry: &CatalogEntry,
    ) -> Result<WorkflowDefinition, WorkflowError>;
}

/// PromptFile のファイルを探し、PromptFile を取得する。
#[async_trait::async_trait]
pub trait PromptFileRepository: Send + Sync {
    /// 層の並び `origins` の各層（`origins.directories()`）に、パス `path` のファイルがあるかを確かめる。本文は読まない。
    ///
    /// ファイルがある層を返す。確かめるファイルは `OriginDirectory::prompt` が決める。
    /// `origins.directories()` に無い層のディレクトリは確かめない。
    /// 種類別のフォルダの名前と拡張子は補わない。どの層にもファイルが無ければ、空の集合を返す。
    /// ファイルがあるかを確かめられないときは、技術的な失敗で失敗する。
    async fn locate(
        &self,
        origins: &DefinitionOrigins,
        path: &PromptPath,
    ) -> Result<std::collections::BTreeSet<crate::domain::workflow::DefinitionOrigin>, WorkflowError>;

    /// ファイル `file` の本文を読み、PromptFile を取得する。
    ///
    /// ファイルが無いとき、読めないときは、技術的な失敗で失敗する。
    async fn get(&self, file: &OriginFile) -> Result<PromptFile, WorkflowError>;
}

/// 起動時に続きを進める実行木を列挙する。
#[async_trait::async_trait]
pub trait WorkflowStartupRepository: Send + Sync {
    /// 続きを進める候補の実行木の ID を返す。
    ///
    /// 最初の事実が持つ所属の情報を読めない実行木は返さない。
    async fn list_tree_ids(&self) -> Result<Vec<String>, WorkflowError>;
}
