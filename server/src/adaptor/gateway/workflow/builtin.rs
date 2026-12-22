use std::fmt;

use super::diagnostics;
use super::facet::{FacetError, FacetKind};
use super::schema::Summary;
use super::storage;
use crate::domain::workflow::validation::{self, ValidationError};
use crate::domain::workflow::WorkflowDefinitionContent;
use crate::usecase::workflow::diagnostic_dto::DiagnosticItem;

struct BuiltinEntry {
    filename: &'static str,
    content: &'static str,
    description: &'static str,
}

const BUILTINS: &[BuiltinEntry] = &[
    BuiltinEntry {
        filename: "development.yml",
        content: include_str!("../../../../../workflows/development.yml"),
        description: "依頼を分析し、必要な工程を選んで実行する。",
    },
    BuiltinEntry {
        filename: "simple.yml",
        content: include_str!("../../../../../workflows/simple.yml"),
        description: "小規模な変更を実装して検証する。",
    },
    BuiltinEntry {
        filename: "bugfix.yml",
        content: include_str!("../../../../../workflows/bugfix.yml"),
        description: "不具合を再現し、回帰テストを追加してから修正と検証を行う。",
    },
    BuiltinEntry {
        filename: "review.yml",
        content: include_str!("../../../../../workflows/review.yml"),
        description: "正しさとテストの観点から並行してレビューし、指摘をまとめる。",
    },
    BuiltinEntry {
        filename: "review-fix.yml",
        content: include_str!("../../../../../workflows/review-fix.yml"),
        description: "レビューの指摘ごとに対応方針を決め、修正して再検証する。",
    },
];

/// builtin workflow の load パイプラインで発生しうるエラー。
///
/// `serde_saphyr::Error` は型を直接持たず、format 済み文字列を保持する
/// （`Display` で表示するだけのため）。`ValidationError` / `FacetError` は
/// 既存型を `source` フィールドにそのまま保持し、上位で patten match 可能。
///
/// `serde_saphyr::Error` / `ValidationError` の失敗は仕様上「同梱 YAML が壊れている」
/// 状態（CI で 100% 再現する）。`FacetError` は利用者環境の facets ディレクトリ
/// I/O に依存するため、起動時 panic ではなく上位への伝播で扱う。
#[derive(Debug)]
pub enum BuiltinError {
    YamlParse {
        filename: &'static str,
        message: String,
    },
    Diagnostics {
        filename: &'static str,
        diagnostics: Vec<DiagnosticItem>,
    },
    Validation {
        filename: &'static str,
        source: ValidationError,
    },
    FacetResolution {
        filename: &'static str,
        source: FacetError,
    },
}

impl fmt::Display for BuiltinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::YamlParse { filename, message } => {
                write!(f, "Invalid builtin workflow '{filename}': {message}")
            }
            Self::Diagnostics {
                filename,
                diagnostics,
            } => {
                let messages = diagnostics
                    .iter()
                    .map(|item| format!("{}: {}", item.code, item.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(f, "Invalid builtin workflow '{filename}': {messages}")
            }
            Self::Validation { filename, source } => write!(
                f,
                "Invalid builtin workflow '{filename}': {source}",
                filename = filename,
                source = source
            ),
            Self::FacetResolution { filename, source } => write!(
                f,
                "Failed to resolve facets for builtin workflow '{filename}': {source}",
                filename = filename,
                source = source
            ),
        }
    }
}

impl std::error::Error for BuiltinError {}

/// 共通 load パイプライン: parse → validation → facet 解決後参照検証。
///
/// [02] schema 境界: built-in と user-authored YAML の load 経路を統一する。
/// 解決済み facet 本文は gateway 側 read model として検証し、Workflow definition には
/// facet ref だけを残す。
///
/// `base_facets_dir` には構築時に決めた保存先を渡せば、user-side で
/// 上書きされた facet も拾える。fallback として builtin 同梱本文が `facet::load_facet`
/// 内で参照されるため、builtin workflow の facet 参照は必ず解決される。
///
/// `Result::Ok(None)` は「`name` に対応する builtin が存在しない」を表し、
/// load 失敗とは区別する。
pub fn load_builtin_workflow_resolved(
    name: &str,
    base_facets_dir: &std::path::Path,
) -> Result<Option<WorkflowDefinitionContent>, BuiltinError> {
    let Some(entry) = BUILTINS
        .iter()
        .find(|e| e.filename.strip_suffix(".yml") == Some(name))
    else {
        return Ok(None);
    };
    let diagnosis = diagnostics::diagnose_workflow_source(entry.content, Some(name));
    if diagnosis.has_errors() {
        return Err(BuiltinError::Diagnostics {
            filename: entry.filename,
            diagnostics: diagnosis.diagnostics,
        });
    }
    let wf: WorkflowDefinitionContent =
        diagnosis.workflow.ok_or_else(|| BuiltinError::YamlParse {
            filename: entry.filename,
            message: "workflow source could not be parsed".to_string(),
        })?;
    validation::validate(&wf).map_err(|err| BuiltinError::Validation {
        filename: entry.filename,
        source: err,
    })?;
    if let Err(err) =
        storage::resolve_and_validate_workflow_facets(&wf, base_facets_dir, &Default::default())
    {
        return Err(match err {
            storage::StorageError::FacetResolution(source) => BuiltinError::FacetResolution {
                filename: entry.filename,
                source,
            },
            storage::StorageError::Validation(source) => BuiltinError::Validation {
                filename: entry.filename,
                source,
            },
            storage::StorageError::Diagnostics(diagnostics) => BuiltinError::Diagnostics {
                filename: entry.filename,
                diagnostics,
            },
            other => BuiltinError::Validation {
                filename: entry.filename,
                source: validation::ValidationError::InvalidArtifactReference {
                    reference: entry.filename.to_string(),
                    kind: validation::InvalidArtifactReferenceKind::InvalidInputRef,
                    reason: other.to_string(),
                },
            },
        });
    }
    Ok(Some(wf))
}

/// 同梱 YAML を再 parse せず、`BUILTINS` メタデータから直接 `Summary` を組み立てる。
///
/// 旧実装は listing 経路でも YAML を `serde_saphyr::from_str` で parse して
/// `description` を取り出し、失敗時に `panic!` で落とす形だったが、
/// (1) `load_builtin_workflow_resolved` 経路と二重 parse になり、
/// (2) listing が同梱資産の壊れ方で panic するのは load パイプラインの
/// `BuiltinError` 設計と非対称、という問題があった。description を
/// `BuiltinEntry` のコンパイル時メタデータに移すことで両方を解消する。
pub fn list_builtin_workflows() -> Vec<Summary> {
    BUILTINS
        .iter()
        .map(|e| Summary {
            failure: None,
            name: e
                .filename
                .strip_suffix(".yml")
                .unwrap_or(e.filename)
                .to_string(),
            description: e.description.to_string(),
            builtin: true,
            is_running: false,
            source_format: crate::domain::workflow::WorkflowSourceFormat::Yaml,
        })
        .collect()
}

// --- Builtin facets ---

struct BuiltinFacetEntry {
    kind: FacetKind,
    key: &'static str,
    content: &'static str,
}

const BUILTIN_FACETS: &[BuiltinFacetEntry] = &[
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-bug-fix",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-bug-fix.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-bug-verify",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-bug-verify.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-gather",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-gather.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-plan",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-plan.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-review-verify",
        content: include_str!(
            "../../../../../workflows/facets/instructions/builtin-review-verify.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-security",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-security.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-analyze",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-analyze.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-investigate",
        content: include_str!(
            "../../../../../workflows/facets/instructions/builtin-investigate.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-design",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-design.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-implement",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-implement.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-verify",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-verify.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-reproduce",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-reproduce.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-regression",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-regression.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-fix",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-fix.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-correctness",
        content: include_str!(
            "../../../../../workflows/facets/instructions/builtin-correctness.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-coverage",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-coverage.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-merge",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-merge.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "builtin-decide",
        content: include_str!("../../../../../workflows/facets/instructions/builtin-decide.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "coding",
        content: include_str!("../../../../../workflows/facets/policies/coding.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "planning",
        content: include_str!("../../../../../workflows/facets/policies/planning.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "reviewing",
        content: include_str!("../../../../../workflows/facets/policies/reviewing.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "reporting",
        content: include_str!("../../../../../workflows/facets/policies/reporting.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "triage",
        content: include_str!("../../../../../workflows/facets/policies/triage.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Policy,
        key: "author-spec-governance",
        content: include_str!("../../../../../workflows/facets/policies/author-spec-governance.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Knowledge,
        key: "releash-thread-cli",
        content: include_str!("../../../../../workflows/facets/knowledge/releash-thread-cli.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Knowledge,
        key: "implement-task",
        content: include_str!("../../../../../workflows/facets/knowledge/implement-task.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Knowledge,
        key: "spec-behavior",
        content: include_str!("../../../../../workflows/facets/knowledge/spec-behavior.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Knowledge,
        key: "spec-design",
        content: include_str!("../../../../../workflows/facets/knowledge/spec-design.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Knowledge,
        key: "spec-requirements",
        content: include_str!("../../../../../workflows/facets/knowledge/spec-requirements.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-consider-spec",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-consider-spec.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-final-review",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-final-review.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-intake",
        content: include_str!("../../../../../workflows/facets/instructions/author-spec-intake.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-repair-spec",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-repair-spec.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-validate-spec",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-validate-spec.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-write-behavior",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-write-behavior.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-write-design",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-write-design.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "author-spec-write-requirements",
        content: include_str!(
            "../../../../../workflows/facets/instructions/author-spec-write-requirements.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "create_parallel_tasks",
        content: include_str!(
            "../../../../../workflows/facets/instructions/create_parallel_tasks.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "fix-report",
        content: include_str!("../../../../../workflows/facets/instructions/fix-report.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "implementation-confirmation",
        content: include_str!(
            "../../../../../workflows/facets/instructions/implementation-confirmation.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "policy-confirmation",
        content: include_str!(
            "../../../../../workflows/facets/instructions/policy-confirmation.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "policy-report",
        content: include_str!("../../../../../workflows/facets/instructions/policy-report.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-report",
        content: include_str!("../../../../../workflows/facets/instructions/review-report.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "existing-spec-create-fix-plan",
        content: include_str!(
            "../../../../../workflows/facets/instructions/existing-spec-create-fix-plan.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "existing-spec-decide-fix-policy",
        content: include_str!(
            "../../../../../workflows/facets/instructions/existing-spec-decide-fix-policy.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "existing-spec-decide-fix-policy-manual",
        content: include_str!(
            "../../../../../workflows/facets/instructions/existing-spec-decide-fix-policy-manual.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "existing-spec-resolve-request",
        content: include_str!(
            "../../../../../workflows/facets/instructions/existing-spec-resolve-request.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "implement_fix_plan",
        content: include_str!("../../../../../workflows/facets/instructions/implement_fix_plan.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "implement_single_task",
        content: include_str!(
            "../../../../../workflows/facets/instructions/implement_single_task.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "verify_fixes",
        content: include_str!("../../../../../workflows/facets/instructions/verify_fixes.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "verify_implementation",
        content: include_str!(
            "../../../../../workflows/facets/instructions/verify_implementation.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-acceptance",
        content: include_str!("../../../../../workflows/facets/instructions/review-acceptance.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-structure",
        content: include_str!("../../../../../workflows/facets/instructions/review-structure.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-quality",
        content: include_str!("../../../../../workflows/facets/instructions/review-quality.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-test",
        content: include_str!("../../../../../workflows/facets/instructions/review-test.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-security",
        content: include_str!("../../../../../workflows/facets/instructions/review-security.md"),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "review-architecture",
        content: include_str!(
            "../../../../../workflows/facets/instructions/review-architecture.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "full-review-verify-and-classify",
        content: include_str!(
            "../../../../../workflows/facets/instructions/full-review-verify-and-classify.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "import_pr_review_comments",
        content: include_str!(
            "../../../../../workflows/facets/instructions/import_pr_review_comments.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "decide_pr_review_fix_policy",
        content: include_str!(
            "../../../../../workflows/facets/instructions/decide_pr_review_fix_policy.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "decide_pr_review_fix_policy_manual",
        content: include_str!(
            "../../../../../workflows/facets/instructions/decide_pr_review_fix_policy_manual.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "create_pr_review_fix_plan",
        content: include_str!(
            "../../../../../workflows/facets/instructions/create_pr_review_fix_plan.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "report_no_pr_review_comments",
        content: include_str!(
            "../../../../../workflows/facets/instructions/report_no_pr_review_comments.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "report_incomplete_pr_review",
        content: include_str!(
            "../../../../../workflows/facets/instructions/report_incomplete_pr_review.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "implement_pr_review_fix_plan",
        content: include_str!(
            "../../../../../workflows/facets/instructions/implement_pr_review_fix_plan.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "verify_pr_review_fixes",
        content: include_str!(
            "../../../../../workflows/facets/instructions/verify_pr_review_fixes.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "pr_review_confirmation",
        content: include_str!(
            "../../../../../workflows/facets/instructions/pr_review_confirmation.md"
        ),
    },
    BuiltinFacetEntry {
        kind: FacetKind::Instruction,
        key: "finalize_pr_review",
        content: include_str!("../../../../../workflows/facets/instructions/finalize_pr_review.md"),
    },
];

pub fn get_builtin_facet(kind: FacetKind, key: &str) -> Option<&'static str> {
    BUILTIN_FACETS
        .iter()
        .find(|e| e.kind == kind && e.key == key)
        .map(|e| e.content)
}

pub fn list_builtin_facet_keys(kind: FacetKind) -> Vec<&'static str> {
    BUILTIN_FACETS
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| e.key)
        .collect()
}

pub fn builtin_workflow_source(name: &str) -> Option<&'static str> {
    BUILTINS
        .iter()
        .find(|e| e.filename.strip_suffix(".yml") == Some(name))
        .map(|e| e.content)
}

#[cfg(test)]
#[path = "builtin_test.rs"]
mod builtin_tests;
