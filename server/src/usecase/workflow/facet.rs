use std::sync::Arc;

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};

use crate::domain::workflow::services::facet_loading::{
    self, FacetLocations, FacetReferences, ResolvedFacets,
};
use crate::domain::workflow::{
    DefinitionOrigins, FacetPath, FacetRepository, ResolvedWorkflowDefinition, WorkflowDefinition,
    WorkflowError, WorkflowFacetContents,
};

/// Facet のパス `paths` のファイルを、出所の並び `origins` の各出所で探し、使われる Facet を取得する。
///
/// 本文を読むのは、使われるファイルだけである。隠れた builtin のファイルは読まない。
/// 呼ぶたびに `facets` から読み、前に読んだ内容を使わない。探せないときは `FacetRepository::locate` の、
/// 読めないときは `FacetRepository::get` の失敗を返す。
pub(crate) async fn resolve_facets(
    paths: Vec<FacetPath>,
    origins: &DefinitionOrigins,
    facets: &dyn FacetRepository,
) -> Result<ResolvedFacets, WorkflowError> {
    let mut found = Vec::with_capacity(paths.len());
    for path in paths {
        let found_origins = facets.locate(origins, &path).await?;
        found.push((path, found_origins));
    }
    let locations = FacetLocations::new(origins, found);
    let mut used = Vec::new();
    for file in locations.used() {
        used.push(facets.get(file).await?);
    }
    locations.resolve(used)
}

/// 定義 `definitions` が参照する Facet を、出所の並び `origins` から解決する。
///
/// 参照は `FacetReferences::new(definitions)` が集める。詳細、起動、診断は、どれもこの関数で解決する。
pub(crate) async fn resolve_definition_facets(
    definitions: &[WorkflowDefinition],
    origins: &DefinitionOrigins,
    facets: &dyn FacetRepository,
) -> Result<ResolvedFacets, WorkflowError> {
    resolve_facets(FacetReferences::new(definitions).paths(), origins, facets).await
}

/// 実行中の定義 `workflow` の Session が参照する Facet を `facets` から読み、Session の定義ごとの内容にする。
///
/// 実行は、起動のときに解決した定義（`ResolvedWorkflowDefinition`）だけを持つので、参照は
/// `facet_loading::referenced_facets` が集める。
///
/// 呼ぶたびに `facets` から読み、前に読んだ内容を使わない。参照先の Facet を読めないときは
/// [`resolve_facets`] の失敗を、読んだ内容が定義と合わないときは
/// `facet_loading::workflow_facet_contents` の失敗をそのまま返す。
pub(crate) async fn load_workflow_facet_contents(
    workflow: &ResolvedWorkflowDefinition,
    origins: &DefinitionOrigins,
    facets: &dyn FacetRepository,
) -> Result<WorkflowFacetContents, WorkflowError> {
    let resolved =
        resolve_facets(facet_loading::referenced_facets(workflow), origins, facets).await?;
    facet_loading::workflow_facet_contents(workflow, &resolved)
}

#[derive(Clone)]
/// Facet の外部編集を扱う。
pub struct WorkflowFacetUsecase {
    facets: Arc<dyn FacetRepository>,
    origins: DefinitionOrigins,
    editor_settings: Arc<dyn EditorSettingsGateway>,
    editor_launcher: Arc<dyn EditorLauncherGateway>,
}

impl WorkflowFacetUsecase {
    /// Facet の取得と外部編集の依存先を受け取る。
    pub fn new(
        facets: Arc<dyn FacetRepository>,
        origins: DefinitionOrigins,
        editor_settings: Arc<dyn EditorSettingsGateway>,
        editor_launcher: Arc<dyn EditorLauncherGateway>,
    ) -> Self {
        Self {
            facets,
            origins,
            editor_settings,
            editor_launcher,
        }
    }

    /// パス `path` で使われる Facet を、選択中の外部エディタで開く。
    ///
    /// `path` が Facet のパスの書き方に合わないとき、どの出所にもファイルが無いとき、
    /// 使われる Facet が builtin のときは、エディタを開かずに失敗する。
    pub async fn open_in_editor(&self, path: &str) -> Result<(), WorkflowError> {
        let path = FacetPath::new(path)?;
        let resolved =
            resolve_facets(vec![path.clone()], &self.origins, self.facets.as_ref()).await?;
        let paths = resolved.get(&path)?.editor_paths()?;
        let editor = self
            .editor_settings
            .selected_editor()
            .map_err(WorkflowError::Editor)?;
        self.editor_launcher
            .open_paths(&paths, &editor, "ファセット")
            .map_err(WorkflowError::Editor)
    }
}

#[cfg(test)]
#[path = "facet_test.rs"]
pub(crate) mod facet_tests;
