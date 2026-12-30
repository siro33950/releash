use std::path::{Path, PathBuf};

use crate::domain::workflow::{
    DiagnosticsDirectory, LuaModuleName, ManagedWorktree, PromptPath, RepositoryLayer,
    WorkflowDirectory,
};

/// workflow 定義か PromptFile のファイルがある層。
///
/// 並びは、層を探す順である。同じ名前の定義か同じパスの PromptFile が複数の層にあるときは、
/// 先に並ぶ層（近い層）のものが使われる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DefinitionOrigin {
    /// リポジトリの層。対象の worktree の直下の `.releash/`。
    Repository,
    /// 利用者の層。`~/.releash`。`RELEASH_WORKFLOWS_DIR` を指定してサーバを起動したときは、指定したディレクトリ。
    User,
    /// Releash に同梱された builtin。
    Builtin,
}

/// 層と、その層のファイルを置くディレクトリ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OriginDirectory {
    origin: DefinitionOrigin,
    path: PathBuf,
    must_exist: bool,
}

impl OriginDirectory {
    /// 層を返す。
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

    /// この path にディレクトリでないものがあるとき、ディレクトリが無いものとして扱うかを返す。
    ///
    /// リポジトリの層で真である。worktree の `.releash` がディレクトリでないとき、その Repository は層を
    /// 持たない（`ManagedWorktreeService::has_repository_layer` が偽を返すのと同じ扱い）。
    /// 利用者の層と builtin では偽で、ディレクトリを読めない失敗にする。
    pub fn non_directory_is_absent(&self) -> bool {
        self.origin == DefinitionOrigin::Repository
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

    /// このディレクトリの、PromptFile のパス `path` のファイルを表す。
    pub fn prompt(&self, path: &PromptPath) -> OriginFile {
        OriginFile {
            directory: self.clone(),
            relative_path: path.as_str().into(),
        }
    }

    /// このディレクトリの、`require` の名前 `name` が指すファイルを表す。相対パスは
    /// `LuaModuleName::relative_path` である。
    pub fn module(&self, name: &LuaModuleName) -> OriginFile {
        OriginFile {
            directory: self.clone(),
            relative_path: name.relative_path(),
        }
    }
}

/// 対象の worktree について、workflow 定義、部品、PromptFile を探す層の並び。
///
/// 一覧、詳細、起動、診断、起動メニュー、Lua の `require`、PromptFile の参照は、どれも同じ対象の同じ並びを使う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefinitionOrigins {
    /// 対象の worktree。worktree を対象にしないときは None。
    worktree: Option<ManagedWorktree>,
    user: PathBuf,
    /// 利用者の層のディレクトリが、利用者が診断の対象に指定したディレクトリか。
    user_specified: bool,
    builtin: PathBuf,
}

impl DefinitionOrigins {
    /// 利用者の層のディレクトリ `user` と、builtin のファイルを置いたディレクトリ `builtin` から、
    /// worktree を対象にしない並びを作る。
    pub fn new(user: WorkflowDirectory, builtin: PathBuf) -> Self {
        Self {
            worktree: None,
            user: user.path().to_path_buf(),
            user_specified: false,
            builtin,
        }
    }

    /// worktree `worktree` を対象にした並びを返す。
    ///
    /// 利用者の層と builtin は変えない。リポジトリの層を並びに入れるかは、[`Self::directories`] が
    /// `ManagedWorktree::searches_repository_layer` で決める。層のディレクトリがあるかは使わない。
    pub fn for_worktree(&self, worktree: &ManagedWorktree) -> Self {
        Self {
            worktree: Some(worktree.clone()),
            ..self.clone()
        }
    }

    /// 利用者の層のディレクトリを、利用者が指定した `directory` に差し替えた並びを返す。builtin は変えない。
    ///
    /// 返す並びは、worktree を対象にしない。リポジトリの層を持たない。
    pub fn with_user_directory(&self, directory: &DiagnosticsDirectory) -> Self {
        Self {
            worktree: None,
            user: directory.as_path().to_path_buf(),
            user_specified: true,
            builtin: self.builtin.clone(),
        }
    }

    /// 対象の worktree を返す。worktree を対象にしない並びでは None。
    pub fn worktree(&self) -> Option<&ManagedWorktree> {
        self.worktree.as_ref()
    }

    /// 対象の worktree のリポジトリの層を返す。worktree を対象にしない並びでは None。
    ///
    /// `present` は、その worktree の層のディレクトリ（`ManagedWorktree::layer_directory`）があるかである。
    /// 信用は、この並びを決めた worktree の信用を使う。並びに入れた層と、読んでいるかを示す層の信用は、
    /// 食い違わない。worktree を対象にしない並びでは、`present` を使わない。
    pub fn repository_layer(&self, present: bool) -> Option<RepositoryLayer> {
        self.worktree()
            .map(|worktree| RepositoryLayer::new(worktree, present))
    }

    /// Lua の `require` が名前 `name` で読むファイルの候補を、探す順に返す。
    ///
    /// [`Self::directories`] の各層の `OriginDirectory::module` を、その順に並べたものである。
    /// `require` は、このうち最初に在るファイルを読む。`require` を書いた定義か部品が
    /// どの層にあっても、同じ並びである。
    pub fn module_files(&self, name: &LuaModuleName) -> Vec<OriginFile> {
        self.directories()
            .iter()
            .map(|dir| dir.module(name))
            .collect()
    }

    /// 層のディレクトリを、探す順に返す。
    ///
    /// - worktree を対象にし、そのリポジトリの層を探すとき（`ManagedWorktree::searches_repository_layer`）は、
    ///   リポジトリの層、利用者の層、builtin の順である。
    /// - それ以外（worktree を対象にしない、信用していない Repository の worktree を対象にした）では、
    ///   利用者の層、builtin の順である。
    ///
    /// リポジトリの層と builtin の `OriginDirectory::must_exist` は偽である。
    /// 利用者が指定したディレクトリに差し替えた並びでは、利用者の層の `OriginDirectory::must_exist` が真になる。
    pub fn directories(&self) -> Vec<OriginDirectory> {
        let mut directories = Vec::with_capacity(3);
        if let Some(worktree) = self
            .worktree
            .as_ref()
            .filter(|worktree| worktree.searches_repository_layer())
        {
            directories.push(OriginDirectory {
                origin: DefinitionOrigin::Repository,
                path: worktree.layer_directory(),
                must_exist: false,
            });
        }
        directories.extend([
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
        ]);
        directories
    }
}

/// 層のディレクトリからの相対パスで指す、定義か PromptFile のファイル。
///
/// 相対パスは、層のディレクトリの外を指さない。`OriginDirectory::child` と
/// `OriginDirectory::prompt` だけが作る。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OriginFile {
    directory: OriginDirectory,
    relative_path: String,
}

impl OriginFile {
    /// 層を返す。
    pub fn origin(&self) -> DefinitionOrigin {
        self.directory.origin()
    }

    /// 層のディレクトリからの相対パスを返す。区切りは `/` である。
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    /// 層のディレクトリの絶対パスを返す。
    pub fn directory(&self) -> &Path {
        &self.directory.path
    }

    /// ファイルの絶対パスを返す。
    pub fn location(&self) -> PathBuf {
        self.directory.path.join(&self.relative_path)
    }

    /// 外部エディタに渡す、層のディレクトリとファイルの絶対パスを返す。
    ///
    /// リポジトリの層と利用者の層のファイルで返す。builtin のファイルは外部エディタで開かないので None。
    pub fn editor_paths(&self) -> Option<[PathBuf; 2]> {
        (self.origin() != DefinitionOrigin::Builtin)
            .then(|| [self.directory.path.clone(), self.location()])
    }
}

#[cfg(test)]
#[path = "source_test.rs"]
mod source_tests;
