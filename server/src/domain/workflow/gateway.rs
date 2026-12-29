//! External interaction ports for workflow.

use crate::domain::workflow::{NodeExecutionId, WorkflowError};

/// 利用者の層のディレクトリを利用できる状態にするサービス。
pub trait WorkflowDirectoryService: Send + Sync {
    /// 利用者の層のディレクトリを、無ければ作って返す。
    fn prepare(&self) -> Result<crate::domain::workflow::WorkflowDirectory, WorkflowError>;
}

/// サーバの起動時に、利用者の層の置き場所を確かめ、この変更の前の置き場所から移すサービス。
pub trait UserLayerMigrationService: Send + Sync {
    /// 利用者の層の置き場所の候補を確かめて返す。ファイルは作らず、変えない。
    ///
    /// - 環境変数 `RELEASH_WORKFLOWS_DIR` に空でない指定があれば、その絶対 path の
    ///   `UserLayerCandidates::Specified` を返す。このとき、ホームディレクトリ、OS の設定用ディレクトリ、
    ///   `~/.releash`、この変更の前の置き場所は、読まず、確かめない。
    /// - 指定が無ければ、`~/.releash` とこの変更の前の置き場所を確かめて、
    ///   `UserLayerCandidates::Unspecified` を返す。この変更の前の置き場所は、OS の設定用ディレクトリの下の
    ///   `releash/workflows` である。OS の設定用ディレクトリを求められないときは、無いものとする。
    ///
    /// 指定を絶対 path にできないとき、指定が無くてホームディレクトリを求められないとき、
    /// ディレクトリがあるかを確かめられないときは、技術的な失敗で失敗する。
    fn candidates(&self) -> Result<crate::domain::workflow::UserLayerCandidates, WorkflowError>;

    /// 置き場所 `placement` が移す元を持つ（`UserLayerPlacement::migrate_from`）とき、移す元を、
    /// `placement.directory()` に移し、移した後の置き場所を返す。
    ///
    /// 移す元の直下の項目のうち、`UserLayerPlacement::carries_over` が真の項目を、中身ごと移す。
    /// 偽の項目は、移さず、中のファイルを含めて消す。どの項目を移すかを、この実装は決めない。
    /// 移した先のディレクトリの権限は、持ち主だけが読み、書き、中を探せる権限（モード 0700）にする。
    /// 移す元のディレクトリの権限は引き継がない。移した項目の権限は変えない。
    /// 移した先を置いた後、移す元を消す。移す元を消せなかったときは、失敗にしない。このとき、移す元は残り、
    /// 移した項目は、移した先に全部ある。
    /// 返す置き場所は、移した後の候補を `UserLayerPlacement::decide` に渡して決める。移した後の候補は、
    /// `UserLayerCandidates::Unspecified` で、`home` が移した先、`home_exists` が真、`legacy` が、移す元を
    /// 消せたら None、消せなければ移す元である。移す元が残っているかは、消した結果から決め、
    /// ファイルシステムを確かめ直さない。移した後の置き場所を、この実装は決めない。
    /// 移す元を持たない置き場所では、何も作らず、何も変えず、`placement` をそのまま返す。
    /// 移した先を置く前に移せなかったときは、技術的な失敗で失敗する。このとき、移す前のファイルは、
    /// どれも失わず、移した先は作らない。
    fn apply(
        &self,
        placement: crate::domain::workflow::UserLayerPlacement,
    ) -> Result<crate::domain::workflow::UserLayerPlacement, WorkflowError>;
}

/// 利用者の層に、Lua の補完用のファイルを作るサービス。
pub trait LuaEditorSupportService: Send + Sync {
    /// 利用者の層 `directory` に、補完用の辞書と `.luarc.json` を用意する。
    ///
    /// - 補完用の辞書を `WorkflowDirectory::type_dictionary_path` に書く。内容が同じなら書かない。
    /// - `.luarc.json`（`WorkflowDirectory::luarc_path`）は、今の内容（無ければ None）と、Releash が作る内容を
    ///   `LuarcState::of` に渡し、返った状態の `LuarcState::should_write` が真のときだけ、Releash が今作る内容で書く。
    ///   内容が同じなら書かない。ファイルの状態と、書くかどうかを、この実装は決めない。
    /// - `.luarc.json` の形式は、この実装が持つ。`LuarcState::of` に渡す、Releash が作る内容は、次の 2 つである。
    ///   今作る内容は、`runtime.version` が `Lua 5.4` で、`workspace.library` が `.types` の 1 件である JSON。
    ///   この変更の前の Releash が作った内容は、`workspace.library` が `.releash` の 1 件で、ほかは今作る内容と同じ JSON。
    /// - `directory` が無ければ作る。`directory` の外には、何も作らず、何も書かない。
    ///   この変更の前の Releash が作った `directory` の直下の `.releash/` は、作らず、消さない。
    ///
    /// 書けなかったときは、技術的な失敗で失敗する。
    fn generate(
        &self,
        directory: &crate::domain::workflow::WorkflowDirectory,
    ) -> Result<(), WorkflowError>;
}

/// 管理対象の worktree を解決し、その worktree のリポジトリの層のディレクトリを確かめるサービス。
#[async_trait::async_trait]
pub trait ManagedWorktreeService: Send + Sync {
    /// 登録した Repository が持つ worktree の path `worktree_path` を、正規の path、
    /// その worktree を持つ登録した Repository の path、その Repository の信用の組にして返す。
    ///
    /// 信用は、worktree を探すのに読んだのと同じアプリ全体の設定の `AppConfig::repository_trust` で決める。
    ///
    /// 同じ worktree を複数の登録が持つとき（同じ Repository を実体の path とシンボリックリンクを通る path で
    /// 登録したとき）は、設定に登録した順で先の Repository を返す。信用は登録ごとの記録なので、先の登録の
    /// 信用が worktree に当たる。
    ///
    /// 登録した Repository の worktree でない path では失敗する。
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError>;

    /// worktree `worktree` のリポジトリの層のディレクトリ（`ManagedWorktree::layer_directory`）があるかを返す。
    ///
    /// ディレクトリの中のファイルは読まない。あるかを確かめられないときは、技術的な失敗で失敗する。
    /// 結果は、層を読んでいるかを利用者に示すのに使う。定義と PromptFile を探す層の並びは、この結果を使わない。
    async fn has_repository_layer(
        &self,
        worktree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError>;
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
    /// Command には、`ChildProcessEnvironment::for_command` が決めた環境変数を渡す。どの変数を、どの値で
    /// 渡すかを、この実装は決めない。Command は、その関数が決めなかった名前の変数を、サーバのプロセスの
    /// 環境変数から継承する。
    /// `for_command` に渡す `CliSearchPath` は、その型の説明のとおりに作る。
    /// `for_command` に渡す base branch は、Command を実行する worktree（`launch.worktree_path`）の
    /// base branch である。`child_process_environment` のモジュールの説明のとおりに求める。
    /// Session の provider TUI を起動する実装（`ProviderAgentLaunchGateway::prepare`）と、同じ処理で求める。
    /// base branch が決まらなければ、`for_command` に渡さずに Command を起動する。
    ///
    /// 起動できなかったときは、技術的な失敗で失敗する。文言は
    /// `failed to spawn command: <理由>` か `failed to prepare command: <理由>` である。
    /// CLI の wrapper を用意できなかったときと、base branch を求める Git の読み取りが技術的な理由で
    /// 失敗したときは、Command を起動せず、文言は `failed to prepare command: <理由>` である。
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
