use crate::domain::workflow::{DiagnosticsDirectory, WorkflowError};

use super::diagnostic_dto::DiagnosticReport;

/// 診断する workflow 定義の置き場所。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowDiagnosticsTarget {
    /// サーバが今使っている workflow 定義のフォルダ。
    AppliedConfigDirectory,
    /// 利用者が指定した、workflow 定義を置いたディレクトリ。
    Directory(DiagnosticsDirectory),
}

/// 定義と Facet をデータソースから読み、診断する。
pub trait WorkflowDiagnosticsQueryService: Send + Sync {
    /// `target` の定義と Facet を診断し、その結果を返す。
    fn diagnose_all(
        &self,
        target: WorkflowDiagnosticsTarget,
    ) -> Result<DiagnosticReport, WorkflowError>;
}
