use std::sync::Arc;

use crate::domain::workflow::{
    DefinitionOrigins, ManagedWorktree, ManagedWorktreeService, RepositoryLayer, WorkflowError,
};

/// 対象の worktree について、定義と PromptFile を探す層の並びを決める手順。
///
/// 一覧、詳細、起動、診断、起動メニュー、外部エディタは、どれもこの手順で層の並びを決める。
/// 同じ worktree では、どの入口でも同じ並びになる。
#[derive(Clone)]
pub(crate) struct DefinitionLayers {
    /// worktree を対象にしないときの層の並び。利用者の層と builtin である。
    base: DefinitionOrigins,
    worktrees: Arc<dyn ManagedWorktreeService>,
}

impl DefinitionLayers {
    /// worktree を対象にしないときの層の並び `base` と、worktree と層のディレクトリを確かめる依存先を受け取る。
    pub(crate) fn new(base: DefinitionOrigins, worktrees: Arc<dyn ManagedWorktreeService>) -> Self {
        Self { base, worktrees }
    }

    /// worktree `worktree` を対象にした層の並びを返す。None のときは、worktree を対象にしない並びを返す。
    ///
    /// 呼ぶたびに、Repository の信用を確かめ直す。前に決めた並びを使わない。層のディレクトリがあるかは確かめない。
    /// 登録した Repository の worktree でない path では、`ManagedWorktreeService::resolve` の失敗で失敗する。
    pub(crate) async fn resolve(
        &self,
        worktree: Option<&str>,
    ) -> Result<DefinitionOrigins, WorkflowError> {
        Ok(match worktree {
            Some(worktree) => self.for_worktree(&self.worktrees.resolve(worktree).await?),
            None => self.base.clone(),
        })
    }

    /// 解決済みの worktree `worktree` を対象にした層の並びを返す。層のディレクトリがあるかは確かめない。
    pub(crate) fn for_worktree(&self, worktree: &ManagedWorktree) -> DefinitionOrigins {
        self.base.for_worktree(worktree)
    }

    /// 層の並び `origins` の対象の worktree に、リポジトリの層のディレクトリがあるかを返す。診断が使う。
    ///
    /// worktree を対象にしない並びでは、確かめずに偽を返す。あるかを確かめられないときは、
    /// `ManagedWorktreeService::has_repository_layer` の失敗で失敗する。
    pub(crate) async fn layer_present(
        &self,
        origins: &DefinitionOrigins,
    ) -> Result<bool, WorkflowError> {
        match origins.worktree() {
            Some(worktree) => self.worktrees.has_repository_layer(worktree).await,
            None => Ok(false),
        }
    }

    /// worktree `worktree` のリポジトリの層を、その Repository の信用と、層のディレクトリがあるかとともに返す。
    ///
    /// 登録した Repository の worktree でない path では、`ManagedWorktreeService::resolve` の失敗で失敗する。
    pub(crate) async fn repository_layer(
        &self,
        worktree: &str,
    ) -> Result<RepositoryLayer, WorkflowError> {
        self.layer_of(&self.worktrees.resolve(worktree).await?)
            .await
    }

    /// 解決済みの worktree `worktree` のリポジトリの層を、層のディレクトリがあるかを確かめて返す。
    async fn layer_of(&self, worktree: &ManagedWorktree) -> Result<RepositoryLayer, WorkflowError> {
        let present = self.worktrees.has_repository_layer(worktree).await?;
        Ok(RepositoryLayer::new(worktree, present))
    }
}
