use std::sync::Arc;

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};
use crate::domain::workflow::WorkflowDirectoryService;

use crate::domain::workflow::{DefinitionOrigins, WorkflowDefinitionRepository, WorkflowError};

#[derive(Clone)]
/// 定義の外部編集を扱う。
pub struct WorkflowDefinitionUsecase {
    definitions: Arc<dyn WorkflowDefinitionRepository>,
    origins: DefinitionOrigins,
    editor_settings: Arc<dyn EditorSettingsGateway>,
    editor_launcher: Arc<dyn EditorLauncherGateway>,
    directory_service: Arc<dyn WorkflowDirectoryService>,
}

impl WorkflowDefinitionUsecase {
    /// 定義の取得と外部編集の依存先を受け取る。
    pub fn new(
        definitions: Arc<dyn WorkflowDefinitionRepository>,
        origins: DefinitionOrigins,
        editor_settings: Arc<dyn EditorSettingsGateway>,
        editor_launcher: Arc<dyn EditorLauncherGateway>,
        directory_service: Arc<dyn WorkflowDirectoryService>,
    ) -> Self {
        Self {
            definitions,
            origins,
            editor_settings,
            editor_launcher,
            directory_service,
        }
    }

    /// 名前 `name` で使われる定義を、選択中の外部エディタで開く。
    ///
    /// その名前の定義が無いとき、使われる定義が builtin のとき、名前が重複しているときは、
    /// エディタを開かずに失敗する。
    pub async fn open_in_editor(&self, name: &str) -> Result<(), WorkflowError> {
        let catalog = self.definitions.catalog(&self.origins).await?;
        let workflow = self.definitions.get(catalog.get(name)?).await?;
        let paths = workflow.editor_paths()?;
        let editor = self
            .editor_settings
            .selected_editor()
            .map_err(WorkflowError::Editor)?;
        self.editor_launcher
            .open_paths(&paths, &editor, "ワークフロー")
            .map_err(WorkflowError::Editor)
    }

    /// 定義フォルダを用意し、選択中の外部エディタで開く。
    pub fn open_directory_in_editor(&self) -> Result<(), WorkflowError> {
        let directory = self.directory_service.prepare()?;
        let paths = directory.editor_paths();
        let editor = self
            .editor_settings
            .selected_editor()
            .map_err(WorkflowError::Editor)?;
        self.editor_launcher
            .open_paths(&paths, &editor, "フォルダ")
            .map_err(WorkflowError::Editor)
    }
}
