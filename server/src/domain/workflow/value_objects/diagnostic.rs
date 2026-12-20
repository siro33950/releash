use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::domain::workflow::WorkflowError;

/// 診断する workflow 定義を置いた、利用者が指定したディレクトリ。絶対 path である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsDirectory(PathBuf);

impl DiagnosticsDirectory {
    /// 絶対 path でないディレクトリは、どこを指すかが決まらないため受け付けない(`WorkflowError::Validation`)。
    /// ディレクトリが実在するかは、ここでは確かめない。
    pub fn new(path: PathBuf) -> Result<Self, WorkflowError> {
        if !path.is_absolute() {
            return Err(WorkflowError::Validation(format!(
                "diagnostics target directory must be an absolute path: {}",
                path.display()
            )));
        }
        Ok(Self(path))
    }

    /// 診断するディレクトリの path を返す。
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 診断の重大度。
pub enum Severity {
    Error,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 診断が対象とする定義の検証段階。
pub enum DiagnosticStage {
    ParseShape,
    Resolve,
    Typecheck,
    ControlFlow,
}

impl DiagnosticStage {
    /// Diagnostic の code が属する段階を返す。
    /// 接頭辞が `WFR`・`WFU`・`FAC` なら `Resolve`、`WFT` なら `Typecheck`、
    /// `WFC` なら `ControlFlow`、それ以外は `ParseShape` にする。
    pub fn for_code(code: &str) -> Self {
        if code.starts_with("WFR") || code.starts_with("WFU") || code.starts_with("FAC") {
            DiagnosticStage::Resolve
        } else if code.starts_with("WFT") {
            DiagnosticStage::Typecheck
        } else if code.starts_with("WFC") {
            DiagnosticStage::ControlFlow
        } else {
            DiagnosticStage::ParseShape
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 診断の対象となるソース内の位置。
pub struct DiagnosticSpan {
    pub source: Option<String>,
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 定義または Facet について検出した一つの診断。
pub struct DiagnosticItem {
    pub code: String,
    pub severity: Severity,
    pub stage: DiagnosticStage,
    pub span: Option<DiagnosticSpan>,
    pub message: String,
    /// 対象の workflow 名（ファセット診断の場合は None）
    pub workflow_name: Option<String>,
    /// 対象の node 名
    pub node_name: Option<String>,
    /// 対象のファセットキー（ファセット診断の場合）
    pub facet_key: Option<String>,
    /// 対象のファセット種別
    pub facet_kind: Option<String>,
    /// 対象フィールド
    pub field: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
/// 対象ごとの重大度別の診断件数。
pub struct DiagnosticSummary {
    pub error_count: usize,
    pub info_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
/// 定義と Facet の診断および参照関係。
pub struct DiagnosticReport {
    pub items: Vec<DiagnosticItem>,
    /// workflow名 → そのworkflowの診断サマリ
    pub workflow_summaries: HashMap<String, DiagnosticSummary>,
    /// "kind/key" → そのファセットの診断サマリ
    pub facet_summaries: HashMap<String, DiagnosticSummary>,
    /// ファセットキー → 参照元 workflow/node 情報のリスト
    pub facet_usage: HashMap<String, Vec<FacetUsageEntry>>,
}

impl DiagnosticReport {
    /// 診断の全体の件数を、重大度ごとに数える。1 件の診断は、定義と Facet の両方に関わっていても 1 件と数える。
    pub fn total(&self) -> DiagnosticSummary {
        let error_count = self
            .items
            .iter()
            .filter(|item| item.severity == Severity::Error)
            .count();
        DiagnosticSummary {
            error_count,
            info_count: self.items.len() - error_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
/// Facet を参照する定義、Node と枠。
pub struct FacetUsageEntry {
    pub workflow_name: String,
    pub node_name: String,
    pub slot: String,
}

#[cfg(test)]
#[path = "diagnostic_test.rs"]
mod diagnostic_tests;
