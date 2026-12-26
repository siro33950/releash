use std::sync::Arc;

use crate::domain::workflow::{
    LuaEditorSupportService, UserLayerMigrationService, UserLayerPlacement, WorkflowDirectory,
    WorkflowError,
};

/// サーバの起動時に、利用者の層を使える状態にする。
pub struct UserLayerUsecase {
    migration: Arc<dyn UserLayerMigrationService>,
    editor_support: Arc<dyn LuaEditorSupportService>,
}

impl UserLayerUsecase {
    /// 置き場所を確かめて移す依存先と、補完用のファイルを作る依存先を受け取る。
    pub fn new(
        migration: Arc<dyn UserLayerMigrationService>,
        editor_support: Arc<dyn LuaEditorSupportService>,
    ) -> Self {
        Self {
            migration,
            editor_support,
        }
    }

    /// 利用者の層の置き場所を決め、決めたとおりに、この変更の前の置き場所から移す。
    ///
    /// 置き場所は `UserLayerPlacement::decide` が決める。サーバは、返した置き場所のディレクトリ
    /// （`UserLayerPlacement::directory`）を利用者の層として使う。
    /// 返すのは、移した後の置き場所（`UserLayerMigrationService::apply` の戻り値）である。
    /// 読まずに残す、この変更の前の置き場所は、返した置き場所の `UserLayerPlacement::leftover` が持つ。
    /// 移した後に消せずに残った、移す元も、ここに持つ。残っていることのログは、サーバの起動の入口が出す。
    /// 候補を確かめられないとき、移せないときは、その失敗を返す。このとき、サーバは起動を続けない。
    pub fn place(&self) -> Result<UserLayerPlacement, WorkflowError> {
        let placement = UserLayerPlacement::decide(self.migration.candidates()?);
        self.migration.apply(placement)
    }

    /// 利用者の層 `directory` に、Lua の補完用の辞書と `.luarc.json` を用意する。
    ///
    /// 作る場所と書くかどうかは、`LuaEditorSupportService::generate` の定めのとおりである。
    /// 失敗は呼び出し側に返す。起動は、この失敗では止めない。
    pub fn generate_editor_support(
        &self,
        directory: &WorkflowDirectory,
    ) -> Result<(), WorkflowError> {
        self.editor_support.generate(directory)
    }
}

#[cfg(test)]
#[path = "user_layer_test.rs"]
mod user_layer_tests;
