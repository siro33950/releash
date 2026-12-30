use std::path::PathBuf;

use crate::domain::workflow::{OriginFile, WorkflowError};

/// Session に渡すファイル。定義の `prompts` に書いたパスで使われるファイルである。
///
/// 層と、層のディレクトリからの相対パスで識別され、本文を所有する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptFile {
    file: OriginFile,
    content: String,
}

impl PromptFile {
    /// 取得したファイルと本文を復元する。
    pub fn restore(file: OriginFile, content: String) -> Self {
        Self { file, content }
    }

    /// ファイルを返す。層と、層のディレクトリからの相対パスを持つ。
    pub fn file(&self) -> &OriginFile {
        &self.file
    }

    /// 本文を返す。
    pub fn content(&self) -> &str {
        &self.content
    }

    /// 外部エディタに渡す、層のディレクトリとファイルを返す。リポジトリの層と利用者の層のファイルで返す。
    ///
    /// ファイルの詳細が client に伝える「外部エディタで開けるか」は、これが成功するかである。
    /// client は、層の種類から、開けるかを決めない。
    ///
    /// builtin のファイルは、`WorkflowError::Validation`（`ビルトインのファイルは外部エディタで開けません`）で拒否する。
    pub fn editor_paths(&self) -> Result<[PathBuf; 2], WorkflowError> {
        self.file.editor_paths().ok_or_else(|| {
            WorkflowError::validation("ビルトインのファイルは外部エディタで開けません")
        })
    }
}

#[cfg(test)]
#[path = "prompt_file_test.rs"]
mod prompt_file_tests;
