use std::path::{Path, PathBuf};

use crate::domain::workflow::{DiagnosticsDirectory, FacetPath, WorkflowDirectory};

/// workflow 定義か Facet のファイルの出所。
///
/// 並びは優先順である。同じ名前の定義か同じパスの Facet が両方にあるときは、
/// 利用者の定義ディレクトリのものが使われる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DefinitionOrigin {
    /// 利用者の定義ディレクトリ。
    User,
    /// Releash に同梱された builtin。
    Builtin,
}

/// 出所と、その出所のファイルを置くディレクトリ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OriginDirectory {
    origin: DefinitionOrigin,
    path: PathBuf,
    must_exist: bool,
}

impl OriginDirectory {
    /// 出所を返す。
    pub fn origin(&self) -> DefinitionOrigin {
        self.origin
    }

    /// ディレクトリの絶対パスを返す。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// ディレクトリが無いことを失敗にするかを返す。
    ///
    /// 利用者が診断の対象に指定したディレクトリで真である。偽のディレクトリは、無ければファイルが無いものとして扱う。
    pub fn must_exist(&self) -> bool {
        self.must_exist
    }

    /// このディレクトリの直下の、名前が `file_name` のファイルを表す。
    ///
    /// `file_name` が 1 つのパス要素でないとき（空、`.`、`..`、区切りを含む）は None。
    pub fn child(&self, file_name: &str) -> Option<OriginFile> {
        (Path::new(file_name).file_name()?.to_str()? == file_name).then(|| OriginFile {
            directory: self.clone(),
            relative_path: file_name.into(),
        })
    }

    /// このディレクトリの、Facet のパス `path` のファイルを表す。
    pub fn facet(&self, path: &FacetPath) -> OriginFile {
        OriginFile {
            directory: self.clone(),
            relative_path: path.as_str().into(),
        }
    }
}

/// workflow 定義と Facet を探す出所の並び。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionOrigins {
    user: PathBuf,
    /// 利用者の定義ディレクトリが、利用者が診断の対象に指定したディレクトリか。
    user_specified: bool,
    builtin: PathBuf,
}

impl DefinitionOrigins {
    /// 利用者の定義ディレクトリ `user` と、builtin のファイルを置いたディレクトリ `builtin` から作る。
    pub fn new(user: WorkflowDirectory, builtin: PathBuf) -> Self {
        Self {
            user: user.path().to_path_buf(),
            user_specified: false,
            builtin,
        }
    }

    /// 利用者の定義ディレクトリを、利用者が指定した `directory` に差し替えた並びを返す。builtin は変えない。
    pub fn with_user_directory(&self, directory: &DiagnosticsDirectory) -> Self {
        Self {
            user: directory.as_path().to_path_buf(),
            user_specified: true,
            builtin: self.builtin.clone(),
        }
    }

    /// 出所のディレクトリを、優先順に返す。利用者の定義ディレクトリ、builtin の順である。
    ///
    /// 利用者が指定したディレクトリに差し替えた並びでは、利用者の定義ディレクトリの
    /// `OriginDirectory::must_exist` が真になる。
    pub fn directories(&self) -> [OriginDirectory; 2] {
        [
            OriginDirectory {
                origin: DefinitionOrigin::User,
                path: self.user.clone(),
                must_exist: self.user_specified,
            },
            OriginDirectory {
                origin: DefinitionOrigin::Builtin,
                path: self.builtin.clone(),
                must_exist: false,
            },
        ]
    }
}

/// 出所のディレクトリからの相対パスで指す、定義か Facet のファイル。
///
/// 相対パスは、出所のディレクトリの外を指さない。`OriginDirectory::child` と
/// `OriginDirectory::facet` だけが作る。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OriginFile {
    directory: OriginDirectory,
    relative_path: String,
}

impl OriginFile {
    /// 出所を返す。
    pub fn origin(&self) -> DefinitionOrigin {
        self.directory.origin()
    }

    /// 出所のディレクトリからの相対パスを返す。区切りは `/` である。
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    /// 出所のディレクトリの絶対パスを返す。
    pub fn directory(&self) -> &Path {
        &self.directory.path
    }

    /// ファイルの絶対パスを返す。
    pub fn location(&self) -> PathBuf {
        self.directory.path.join(&self.relative_path)
    }

    /// 外部エディタに渡す、出所のディレクトリとファイルの絶対パスを返す。
    ///
    /// 利用者の定義ディレクトリのファイルでだけ返す。builtin のファイルは外部エディタで開かないので None。
    pub fn editor_paths(&self) -> Option<[PathBuf; 2]> {
        (self.origin() == DefinitionOrigin::User)
            .then(|| [self.directory.path.clone(), self.location()])
    }
}

#[cfg(test)]
#[path = "source_test.rs"]
mod source_tests;
