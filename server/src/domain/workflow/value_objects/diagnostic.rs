use std::path::{Path, PathBuf};

use crate::domain::workflow::{
    DefinitionOrigin, DefinitionOrigins, FacetKind, FacetPath, OriginFile, WorkflowError,
};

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

/// 診断する workflow 定義の置き場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowDiagnosticsTarget {
    /// サーバが今使っている利用者の定義ディレクトリ。
    AppliedConfigDirectory,
    /// 利用者が指定した、workflow 定義を置いたディレクトリ。利用者の定義ディレクトリとして扱う。
    Directory(DiagnosticsDirectory),
}

impl WorkflowDiagnosticsTarget {
    /// この対象の診断が定義と Facet を探す出所の並びを返す。
    ///
    /// `applied` は、サーバが今使っている出所の並びである。利用者が指定したディレクトリの診断では、
    /// 利用者の定義ディレクトリを、指定したディレクトリに差し替える。
    pub fn origins(&self, applied: &DefinitionOrigins) -> DefinitionOrigins {
        match self {
            Self::AppliedConfigDirectory => applied.clone(),
            Self::Directory(dir) => applied.with_user_directory(dir),
        }
    }

    /// 出所 `origin` の定義を、この対象が診断するかを返す。
    ///
    /// サーバが今使っている定義の診断では、どの出所も真。利用者が指定したディレクトリの診断では、
    /// 利用者の定義ディレクトリだけが真で、builtin は偽である。
    pub fn diagnoses(&self, origin: DefinitionOrigin) -> bool {
        matches!(self, Self::AppliedConfigDirectory) || origin == DefinitionOrigin::User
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
    /// 接頭辞が `WFR`・`WFU`・`FAC`・`WFI` なら `Resolve`、`WFT` なら `Typecheck`、
    /// `WFC` なら `ControlFlow`、それ以外は `ParseShape` にする。
    pub fn for_code(code: &str) -> Self {
        if ["WFR", "WFU", "FAC", "WFI"]
            .iter()
            .any(|prefix| code.starts_with(prefix))
        {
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

/// Diagnostic が対象にする Facet。種類と指定は、必ず一緒に持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticFacet {
    /// 指定が書かれていた、定義の `facets` の欄の種類。
    pub kind: FacetKind,
    /// Facet の指定。定義の `facets` の欄に書かれていたとおりの値である。
    pub path: String,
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
    /// 対象の Facet
    pub facet: Option<DiagnosticFacet>,
    /// 対象フィールド
    pub field: Option<String>,
    /// 対象のファイル。workflow の診断では定義のファイル、Facet の本文の診断では Facet のファイルである。
    pub file: Option<OriginFile>,
}

/// `<code>: <message>` と書く。対象の Node があれば ` node=<Node の名前>`、対象の Facet があれば
/// ` facet=<種類>/<指定>`、対象のファイルがあれば ` (<ファイルの絶対パス>)` を、この順に続ける。
///
/// 失敗理由のように文字列だけを残す場所でも、対象の Node と Facet が分かるようにするためである。
/// message は対象を足さずにそのまま書く。message が対象の名前を含む Diagnostic（`FAC002` など）では、
/// 同じ名前が 2 回出る。対象が分からなくなるよりも、重なるほうを採る。
impl std::fmt::Display for DiagnosticItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(node) = &self.node_name {
            write!(f, " node={node}")?;
        }
        if let Some(facet) = &self.facet {
            write!(f, " facet={}/{}", facet.kind.canonical_name(), facet.path)?;
        }
        if let Some(file) = &self.file {
            write!(f, " ({})", file.location().display())?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
/// 対象ごとの重大度別の診断件数。
pub struct DiagnosticSummary {
    pub error_count: usize,
    pub info_count: usize,
}

/// 診断の対象にした workflow 定義、または隠れた builtin の定義。
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosedWorkflow {
    pub name: String,
    /// 定義のファイル。同じ出所の直下で名前が重複しているときは 2 つである。
    pub files: Vec<OriginFile>,
    /// 隠れた builtin の定義で、優先された利用者の定義ディレクトリの定義のファイル。隠れていないときは空。
    pub hidden_by: Vec<OriginFile>,
    /// `DiagnosticReport::items` のうち、対象のファイルがこの定義のファイルである Diagnostic の件数。
    pub summary: DiagnosticSummary,
}

/// 診断の対象にした Facet。
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosedFacet {
    pub path: FacetPath,
    /// 参照を書いた `facets` の欄で決まる種類。
    pub kind: FacetKind,
    /// 使われる Facet のファイル。
    pub file: OriginFile,
    /// この Facet に隠れた、同じパスの builtin のファイル。無ければ None。
    pub hidden: Option<OriginFile>,
    /// `DiagnosticReport::items` のうち、対象のファイルがこの Facet のファイルである Diagnostic の件数。
    pub summary: DiagnosticSummary,
}

#[derive(Debug, Clone, PartialEq)]
/// 定義と Facet の診断と、その対象。
pub struct DiagnosticReport {
    pub items: Vec<DiagnosticItem>,
    /// 対象にした定義と、隠れた builtin の定義。名前の昇順で、同じ名前では利用者の定義ディレクトリの定義が先。
    pub workflows: Vec<DiagnosedWorkflow>,
    /// 対象にした定義が参照する Facet。隠れた builtin の Facet は、項目にせず、使われる Facet の `hidden` に持つ。
    pub facets: Vec<DiagnosedFacet>,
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

#[cfg(test)]
#[path = "diagnostic_test.rs"]
mod diagnostic_tests;
