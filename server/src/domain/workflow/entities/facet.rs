use std::path::PathBuf;

use crate::domain::workflow::{OriginFile, WorkflowError};

/// Facet のパスと出所で識別され、本文を所有する Facet。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facet {
    file: OriginFile,
    content: String,
}

impl Facet {
    /// 取得した Facet のファイルと本文を復元する。
    pub fn restore(file: OriginFile, content: String) -> Self {
        Self { file, content }
    }

    /// Facet のファイルを返す。出所と、出所のディレクトリからの相対パス（Facet のパス）を持つ。
    pub fn file(&self) -> &OriginFile {
        &self.file
    }

    /// Facet の本文を返す。
    pub fn content(&self) -> &str {
        &self.content
    }

    /// 外部エディタに渡す、利用者の定義ディレクトリとファイルを返す。
    ///
    /// builtin の Facet は、`WorkflowError::Validation`（`ビルトインファセットは外部エディタで開けません`）で拒否する。
    pub fn editor_paths(&self) -> Result<[PathBuf; 2], WorkflowError> {
        self.file.editor_paths().ok_or_else(|| {
            WorkflowError::validation("ビルトインファセットは外部エディタで開けません")
        })
    }
}

#[cfg(test)]
#[path = "facet_test.rs"]
mod facet_tests;
