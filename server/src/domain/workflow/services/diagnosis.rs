//! workflow 定義と `prompts` のファイルの診断の結果を組み立てる。

use crate::domain::workflow::services::prompt_loading::ResolvedPrompts;
use crate::domain::workflow::value_objects::diagnostic::DiagnosticReport;
use crate::domain::workflow::{
    DefinitionOrigins, WorkflowCatalog, WorkflowDefinition, WorkflowDiagnosticsTarget,
};

/// 診断の対象 `target`、層の並び `origins`、目録 `catalog`、診断する定義 `definitions`、
/// 解決した `prompts` のファイル `prompts` から、診断の結果を組み立てる。
///
/// `origins` は `target.origins(..)` が返した層の並びで、`catalog` はその並びの目録である。
/// `layer_present` は、`origins` の対象の worktree に、リポジトリの層のディレクトリがあるかである。
/// worktree を対象にしない並びでは使わない。
/// `definitions` は `catalog.diagnosed(target)` が返した定義を取得したもので、
/// `prompts` は `PromptReferences::new(definitions).paths()` のパスを解決したものである。
///
/// - `items`: 次の順に並べる。
///   1. `origins.repository_layer(layer_present)` の層があり、その層を読まないとき
///      （`RepositoryLayer::usage` が `AwaitingDecision` か `Declined`）、
///      `DiagnosticKind::UntrustedRepository` の知らせ 1 件。層の信用は、`origins` を決めた worktree の信用である。
///      message は `リポジトリ '<Repository の path>' を信用していないため、'<層のディレクトリ>' の定義と
///      prompts のファイルを読んでいません` である。
///      対象の workflow 名、Node、`prompts` のファイル、項目、ファイル、位置は持たない。
///   2. 定義ごとの `WorkflowDefinition::diagnostics`
///   3. `catalog` の隠れた定義のうち、`target` がその層を診断するもの
///      （`WorkflowDiagnosticsTarget::diagnoses`）ごとの `CatalogEntry::diagnostics`。
///      利用者が指定したディレクトリの診断では、隠れた定義は builtin なので出さない。
///   4. 使われる `prompts` のファイルのうち、builtin のファイルごとの `DiagnosticKind::BuiltinPrompt` の知らせ
///      （`ビルトインの prompts のファイル '<パス>' (<種類>)`）。対象のファイルのパス、種類、ファイルを持つ。
///      ファイルの本文は検査しない。本文の `{{ }}` は、書いたとおりの文字列として渡る。
/// - `workflows`: `definitions` の定義と、`catalog` の隠れた定義。隠れた定義は、優先された定義のファイルを持つ。
///   同じ名前の定義が 3 つの層の全部にあるときは、利用者の層の定義と builtin の定義の両方が、隠れた定義として入る。
/// - `prompts`: `PromptReferences::new(definitions).resolve(prompts)` のファイル。隠れたファイルは全件持つ。
/// - `workflows` と `prompts` の件数は、`items` のうち、対象のファイルがその定義か `prompts` のファイルである
///   Diagnostic を数える。`items` に無い Diagnostic は数えない。
pub fn report(
    target: &WorkflowDiagnosticsTarget,
    origins: &DefinitionOrigins,
    layer_present: bool,
    catalog: &WorkflowCatalog,
    definitions: &[WorkflowDefinition],
    prompts: &ResolvedPrompts,
) -> DiagnosticReport {
    use super::prompt_loading::PromptReferences;
    use crate::domain::workflow::RepositoryLayerUse;
    use crate::domain::workflow::{
        value_objects::diagnostic::*, DefinitionOrigin, DiagnosticKind, OriginFile,
    };
    let mut items = Vec::new();
    if let Some(layer) = origins.repository_layer(layer_present).filter(|layer| {
        matches!(
            layer.usage(),
            RepositoryLayerUse::AwaitingDecision | RepositoryLayerUse::Declined
        )
    }) {
        items.push(DiagnosticItem::new(
            DiagnosticKind::UntrustedRepository,
            format!(
                "リポジトリ '{}' を信用していないため、'{}' の定義と prompts のファイルを読んでいません",
                layer.repository(),
                layer.directory().display()
            ),
        ));
    }
    items.extend(
        definitions
            .iter()
            .flat_map(|definition| definition.diagnostics(prompts)),
    );
    items.extend(
        catalog
            .entries()
            .iter()
            .filter(|entry| !entry.hidden_by().is_empty() && target.diagnoses(entry.origin()))
            .flat_map(|entry| entry.diagnostics()),
    );
    let resolved = PromptReferences::new(definitions).resolve(prompts);
    for entry in &resolved {
        let file = entry.prompt.file();
        if file.origin() == DefinitionOrigin::Builtin {
            let path = file.relative_path();
            items.push(DiagnosticItem {
                prompt: Some(DiagnosticPrompt {
                    kind: entry.kind,
                    path: path.into(),
                }),
                file: Some(file.clone()),
                ..DiagnosticItem::new(
                    DiagnosticKind::BuiltinPrompt,
                    format!(
                        "ビルトインの prompts のファイル '{path}' ({})",
                        entry.kind.canonical_name()
                    ),
                )
            });
        }
    }
    let mut counts = std::collections::HashMap::<&OriginFile, DiagnosticSummary>::new();
    for item in &items {
        if let Some(file) = &item.file {
            let count = counts.entry(file).or_default();
            match item.severity() {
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
    let prompts = resolved
        .into_iter()
        .map(|entry| {
            let file = entry.prompt.file().clone();
            DiagnosedPrompt {
                path: crate::domain::workflow::PromptPath::new(file.relative_path())
                    .expect("resolved prompt path"),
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
        prompts,
    }
}

#[cfg(test)]
#[path = "diagnosis_test.rs"]
mod diagnosis_tests;
