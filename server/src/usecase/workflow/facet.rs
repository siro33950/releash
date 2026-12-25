use std::sync::Arc;

use crate::domain::external_editor::{EditorLauncherGateway, EditorSettingsGateway};

use crate::domain::workflow::services::facet_loading::{
    FacetLocations, FacetReferences, ResolvedFacets,
};
use crate::domain::workflow::{
    DefinitionOrigins, FacetPath, FacetRepository, WorkflowDefinition, WorkflowError,
};
use crate::usecase::workflow::layers::DefinitionLayers;

/// Facet のパス `paths` のファイルを、層の並び `origins` の各層で探し、使われる Facet を取得する。
///
/// 本文を読むのは、使われるファイルだけである。隠れたファイルは読まない。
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

/// 定義 `definitions` が参照する Facet を、層の並び `origins` から解決する。
///
/// 参照は `FacetReferences::new(definitions)` が集める。詳細、起動、診断は、どれもこの関数で解決する。
pub(crate) async fn resolve_definition_facets(
    definitions: &[WorkflowDefinition],
    origins: &DefinitionOrigins,
    facets: &dyn FacetRepository,
) -> Result<ResolvedFacets, WorkflowError> {
    resolve_facets(FacetReferences::new(definitions).paths(), origins, facets).await
}

#[derive(Clone)]
/// Facet の外部編集を扱う。
pub struct WorkflowFacetUsecase {
    facets: Arc<dyn FacetRepository>,
    layers: DefinitionLayers,
    editor_settings: Arc<dyn EditorSettingsGateway>,
    editor_launcher: Arc<dyn EditorLauncherGateway>,
}

impl WorkflowFacetUsecase {
    /// Facet の取得と外部編集の依存先を受け取る。
    pub fn new(
        facets: Arc<dyn FacetRepository>,
        layers: DefinitionLayers,
        editor_settings: Arc<dyn EditorSettingsGateway>,
        editor_launcher: Arc<dyn EditorLauncherGateway>,
    ) -> Self {
        Self {
            facets,
            layers,
            editor_settings,
            editor_launcher,
        }
    }

    /// worktree `worktree` を対象に、パス `path` で使われる Facet を、選択中の外部エディタで開く。
    ///
    /// `worktree` が None のときは、worktree を対象にしない。
    /// リポジトリの層の Facet と利用者の層の Facet を開く。エディタには、その層のディレクトリとファイルを渡す。
    /// `path` が Facet のパスの書き方に合わないとき、層の並びのどの層にもファイルが無いとき、
    /// 使われる Facet が builtin のときは、エディタを開かずに失敗する。
    pub async fn open_in_editor(
        &self,
        worktree: Option<&str>,
        path: &str,
    ) -> Result<(), WorkflowError> {
        let path = FacetPath::new(path)?;
        let origins = self.layers.resolve(worktree).await?;
        let resolved = resolve_facets(vec![path.clone()], &origins, self.facets.as_ref()).await?;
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
