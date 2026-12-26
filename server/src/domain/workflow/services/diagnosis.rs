//! workflow 定義と Facet の診断の結果を組み立てる。

use crate::domain::workflow::services::facet_loading::ResolvedFacets;
use crate::domain::workflow::value_objects::diagnostic::DiagnosticReport;
use crate::domain::workflow::{
    DefinitionOrigins, WorkflowCatalog, WorkflowDefinition, WorkflowDiagnosticsTarget,
};

/// 診断の対象 `target`、層の並び `origins`、目録 `catalog`、診断する定義 `definitions`、
/// 解決した Facet `facets` から、診断の結果を組み立てる。
///
/// `origins` は `target.origins(..)` が返した層の並びで、`catalog` はその並びの目録である。
/// `layer_present` は、`origins` の対象の worktree に、リポジトリの層のディレクトリがあるかである。
/// worktree を対象にしない並びでは使わない。
/// `definitions` は `catalog.diagnosed(target)` が返した定義を取得したもので、
/// `facets` は `FacetReferences::new(definitions).paths()` のパスを解決したものである。
///
/// - `items`: 次の順に並べる。
///   1. `origins.repository_layer(layer_present)` の層があり、その層を読まないとき
///      （`RepositoryLayer::usage` が `AwaitingDecision` か `Declined`）、`WFI001` の Info 1 件。
///      層の信用は、`origins` を決めた worktree の信用である。
///      message は `リポジトリ '<Repository の path>' を信用していないため、'<層のディレクトリ>' の定義と
///      ファセットを読んでいません` である。段階は `DiagnosticStage::for_code` が code から決める。
///      対象の workflow 名、Node、Facet、項目、ファイル、位置は持たない。
///   2. 定義ごとの `WorkflowDefinition::diagnostics`
///   3. `catalog` の隠れた定義のうち、`target` がその層を診断するもの
///      （`WorkflowDiagnosticsTarget::diagnoses`）ごとの `CatalogEntry::diagnostics`。
///      利用者が指定したディレクトリの診断では、隠れた定義は builtin なので出さない。
///   4. 使われる Facet ごとの Diagnostic。builtin の Facet の `FAC000` の Info
///      （`ビルトインファセット '<Facet のパス>' (<種類>)`）と、本文にある参照の形でないテンプレート変数ごとの
///      `FAC003` の Error（`ファセット '<Facet のパス>' に未定義のテンプレート変数 '{{<変数>}}' が含まれています`）
///      である。どちらも、対象の Facet のパス、種類、ファイルを持つ。
/// - `workflows`: `definitions` の定義と、`catalog` の隠れた定義。隠れた定義は、優先された定義のファイルを持つ。
///   同じ名前の定義が 3 つの層の全部にあるときは、利用者の層の定義と builtin の定義の両方が、隠れた定義として入る。
/// - `facets`: `FacetReferences::new(definitions).resolve(facets)` の Facet。隠れたファイルは全件持つ。
/// - `workflows` と `facets` の件数は、`items` のうち、対象のファイルがその定義か Facet のファイルである
///   Diagnostic を数える。`items` に無い Diagnostic は数えない。
pub fn report(
    target: &WorkflowDiagnosticsTarget,
    origins: &DefinitionOrigins,
    layer_present: bool,
    catalog: &WorkflowCatalog,
    definitions: &[WorkflowDefinition],
    facets: &ResolvedFacets,
) -> DiagnosticReport {
    use super::{facet_loading::FacetReferences, reference};
    use crate::domain::workflow::RepositoryLayerUse;
    use crate::domain::workflow::{value_objects::diagnostic::*, DefinitionOrigin, OriginFile};
    let mut items = Vec::new();
    if let Some(layer) = origins.repository_layer(layer_present).filter(|layer| {
        matches!(
            layer.usage(),
            RepositoryLayerUse::AwaitingDecision | RepositoryLayerUse::Declined
        )
    }) {
        let code = "WFI001";
        items.push(DiagnosticItem {
            code: code.into(),
            stage: DiagnosticStage::for_code(code),
            severity: Severity::Info,
            message: format!(
                "リポジトリ '{}' を信用していないため、'{}' の定義とファセットを読んでいません",
                layer.repository(),
                layer.directory().display()
            ),
            span: None,
            workflow_name: None,
            node_name: None,
            facet: None,
            field: None,
            file: None,
        });
    }
    items.extend(
        definitions
            .iter()
            .flat_map(|definition| definition.diagnostics(facets)),
    );
    items.extend(
        catalog
            .entries()
            .iter()
            .filter(|entry| !entry.hidden_by().is_empty() && target.diagnoses(entry.origin()))
            .flat_map(|entry| entry.diagnostics()),
    );
    let resolved = FacetReferences::new(definitions).resolve(facets);
    for entry in &resolved {
        let file = entry.facet.file();
        let path = file.relative_path();
        let kind = entry.kind.canonical_name();
        let mut add = |code: &str, severity, message: String| {
            let item = DiagnosticItem {
                code: code.into(),
                severity,
                stage: DiagnosticStage::Resolve,
                span: None,
                message,
                workflow_name: None,
                node_name: None,
                facet: Some(DiagnosticFacet {
                    kind: entry.kind,
                    path: path.into(),
                }),
                field: Some("content".into()),
                file: Some(file.clone()),
            };
            items.push(item);
        };
        if file.origin() == DefinitionOrigin::Builtin {
            add(
                "FAC000",
                Severity::Info,
                format!("ビルトインファセット '{path}' ({kind})"),
            );
        }
        for var in reference::extract_template_references(entry.facet.content())
            .into_iter()
            .filter(|value| reference::split_reference(value).is_none())
        {
            add("FAC003",Severity::Error,format!("ファセット '{path}' に未定義のテンプレート変数 '{{{{{var}}}}}' が含まれています"));
        }
    }
    let mut counts = std::collections::HashMap::<&OriginFile, DiagnosticSummary>::new();
    for item in &items {
        if let Some(file) = &item.file {
            let count = counts.entry(file).or_default();
            match item.severity {
                Severity::Error => count.error_count += 1,
                Severity::Info => count.info_count += 1,
            }
        }
    }
    let workflows = catalog
        .entries()
        .iter()
        .filter(|entry| !entry.hidden_by().is_empty() || target.diagnoses(entry.origin()))
        .map(|entry| {
            let files: Vec<_> = entry
                .files()
                .iter()
                .map(|file| file.file().clone())
                .collect();
            let mut summary = DiagnosticSummary::default();
            for count in files.iter().filter_map(|file| counts.get(file)) {
                summary.error_count += count.error_count;
                summary.info_count += count.info_count;
            }
            DiagnosedWorkflow {
                name: entry.name().into(),
                files,
                hidden_by: entry
                    .hidden_by()
                    .iter()
                    .map(|file| file.file().clone())
                    .collect(),
                summary,
            }
        })
        .collect();
    let facets = resolved
        .into_iter()
        .map(|entry| {
            let file = entry.facet.file().clone();
            DiagnosedFacet {
                path: crate::domain::workflow::FacetPath::new(file.relative_path())
                    .expect("resolved facet path"),
                kind: entry.kind,
                summary: counts.get(&file).cloned().unwrap_or_default(),
                file,
                hidden: entry.hidden,
            }
        })
        .collect();
    DiagnosticReport {
        items,
        workflows,
        facets,
    }
}

#[cfg(test)]
#[path = "diagnosis_test.rs"]
mod diagnosis_tests;
