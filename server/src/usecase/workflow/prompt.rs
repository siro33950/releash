use std::sync::Arc;

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};

use crate::domain::workflow::services::prompt_loading::{
    PromptLocations, PromptReferences, ResolvedPrompts,
};
use crate::domain::workflow::{
    DefinitionOrigins, PromptFileRepository, PromptPath, WorkflowDefinition, WorkflowError,
};
use crate::usecase::workflow::layers::DefinitionLayers;

/// PromptFile のパス `paths` のファイルを、層の並び `origins` の各層で探し、使われる PromptFile を取得する。
///
/// 本文を読むのは、使われるファイルだけである。隠れたファイルは読まない。
/// 呼ぶたびに `prompts` から読み、前に読んだ内容を使わない。探せないときは `PromptFileRepository::locate` の、
/// 読めないときは `PromptFileRepository::get` の失敗を返す。
pub(crate) async fn resolve_prompts(
    paths: Vec<PromptPath>,
    origins: &DefinitionOrigins,
    prompts: &dyn PromptFileRepository,
) -> Result<ResolvedPrompts, WorkflowError> {
    let mut found = Vec::with_capacity(paths.len());
    for path in paths {
        let found_origins = prompts.locate(origins, &path).await?;
        found.push((path, found_origins));
    }
    let locations = PromptLocations::new(origins, found);
    let mut used = Vec::new();
    for file in locations.used() {
        used.push(prompts.get(file).await?);
    }
    locations.resolve(used)
}

/// 定義 `definitions` が参照する PromptFile を、層の並び `origins` から解決する。
///
/// 参照は `PromptReferences::new(definitions)` が集める。詳細、起動、診断は、どれもこの関数で解決する。
pub(crate) async fn resolve_definition_prompts(
    definitions: &[WorkflowDefinition],
    origins: &DefinitionOrigins,
    prompts: &dyn PromptFileRepository,
) -> Result<ResolvedPrompts, WorkflowError> {
    resolve_prompts(PromptReferences::new(definitions).paths(), origins, prompts).await
}

#[derive(Clone)]
/// PromptFile の外部編集を扱う。
pub struct WorkflowPromptUsecase {
    prompts: Arc<dyn PromptFileRepository>,
    layers: DefinitionLayers,
    editor_settings: Arc<dyn EditorSettingsGateway>,
    editor_launcher: Arc<dyn EditorLauncherGateway>,
}

impl WorkflowPromptUsecase {
    /// PromptFile の取得と外部編集の依存先を受け取る。
    pub fn new(
        prompts: Arc<dyn PromptFileRepository>,
        layers: DefinitionLayers,
        editor_settings: Arc<dyn EditorSettingsGateway>,
        editor_launcher: Arc<dyn EditorLauncherGateway>,
    ) -> Self {
        Self {
            prompts,
            layers,
            editor_settings,
            editor_launcher,
        }
    }

    /// worktree `worktree` を対象に、パス `path` で使われる PromptFile を、選択中の外部エディタで開く。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    /// リポジトリの層の PromptFile と利用者の層の PromptFile を開く。エディタには、その層のディレクトリとファイルを渡す。
    /// `path` が PromptFile のパスの書き方に合わないとき、層の並びのどの層にもファイルが無いとき、
    /// 使われる PromptFile が builtin のときは、エディタを開かずに失敗する。
    pub async fn open_in_editor(
        &self,
        worktree: Option<&str>,
        path: &str,
    ) -> Result<(), WorkflowError> {
        let path = PromptPath::new(path)?;
        let origins = self.layers.resolve(worktree).await?;
        let resolved = resolve_prompts(vec![path.clone()], &origins, self.prompts.as_ref()).await?;
        let paths = resolved.get(&path)?.editor_paths()?;
        let editor = self
            .editor_settings
            .selected_editor()
            .map_err(WorkflowError::Editor)?;
        self.editor_launcher
            .open_paths(&paths, &editor, "prompts のファイル")
            .map_err(WorkflowError::Editor)
    }
}

#[cfg(test)]
#[path = "prompt_test.rs"]
pub(crate) mod prompt_tests;
