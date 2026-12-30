use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// 利用者の層のディレクトリ。サーバが、利用者の定義、部品、PromptFile を読むフォルダである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowDirectory {
    path: PathBuf,
}

impl WorkflowDirectory {
    /// 定義の保管場所を表す。
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// 定義の保管場所を返す。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// フォルダを外部エディタで開く対象を返す。
    pub fn editor_paths(&self) -> [PathBuf; 1] {
        [self.path.clone()]
    }
}

impl WorkflowDirectory {
    /// Releash が作る補完用の辞書のファイルの絶対 path を返す。利用者の層の `.types/releash.lua` である。
    ///
    /// `.types` は名前が `.` で始まるフォルダなので、中のファイルは、定義にも部品にもならない。
    pub fn type_dictionary_path(&self) -> PathBuf {
        self.path.join(".types/releash.lua")
    }

    /// Lua の言語サーバの設定ファイルの絶対 path を返す。利用者の層の `.luarc.json` である。
    pub fn luarc_path(&self) -> PathBuf {
        self.path.join(".luarc.json")
    }
}

/// サーバの起動時に確かめた、利用者の層の `.luarc.json` の状態。
///
/// ファイルの形式は持たない。状態は、ファイルの内容と、Releash が作る内容が、文字として同じかだけで決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LuarcState {
    /// ファイルが無い。
    Absent,
    /// Releash が作った内容のままである。この変更の前の Releash が作った内容のままのファイルも含む。
    Generated,
    /// 利用者が書き換えた。
    Edited,
}

impl LuarcState {
    /// `.luarc.json` の今の内容 `existing` と、Releash が作る内容 `generated` から、状態を決める。
    ///
    /// - `existing` が None（ファイルが無い）なら `Absent`
    /// - `existing` が、`generated` のどれかと 1 文字も違わなければ `Generated`
    /// - ほかは `Edited`
    ///
    /// `generated` は、Releash が今作る内容と、この変更の前の Releash が作った内容を、ファイルの形式で
    /// 書いたものである。形式を持つ側が渡す。
    pub fn of(existing: Option<&str>, generated: &[&str]) -> Self {
        match existing {
            None => Self::Absent,
            Some(text) if generated.contains(&text) => Self::Generated,
            Some(_) => Self::Edited,
        }
    }

    /// この状態の `.luarc.json` を、サーバの起動時に、Releash が今作る内容で書くかを返す。
    ///
    /// `Absent` と `Generated` で真、`Edited` で偽である。利用者が書き換えたファイルは変えない。
    pub fn should_write(self) -> bool {
        matches!(self, Self::Absent | Self::Generated)
    }
}

/// サーバの起動時に確かめた、利用者の層の置き場所の候補。
///
/// この変更の前の置き場所から移した後の候補は、移した実装が、移した結果から作る
/// （`UserLayerMigrationService::apply`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserLayerCandidates {
    /// 環境変数 `RELEASH_WORKFLOWS_DIR` で指定したディレクトリの絶対 path。
    /// 指定があるときは、`~/.releash` とこの変更の前の置き場所を確かめていない。
    Specified(PathBuf),
    /// 環境変数 `RELEASH_WORKFLOWS_DIR` の指定が無い（無いか、空である）。
    Unspecified {
        /// `~/.releash` の絶対 path。
        home: PathBuf,
        /// `~/.releash` があるか。
        home_exists: bool,
        /// 在る、この変更の前の置き場所の絶対 path。無ければ None。
        legacy: Option<PathBuf>,
    },
}

/// 利用者の層の置き場所と、サーバの起動時に、この変更の前の置き場所をどう扱うか。
///
/// [`Self::decide`] だけが作る。候補から決めた組み合わせのほかは、値にならない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLayerPlacement {
    directory: WorkflowDirectory,
    previous: PreviousUserLayer,
}

/// この変更の前の置き場所の扱い。
#[derive(Debug, Clone, PartialEq, Eq)]
enum PreviousUserLayer {
    /// 確かめていないか、無い。何もしない。
    Untouched,
    /// この置き場所を、利用者の層のディレクトリに移す。
    Migrate(PathBuf),
    /// この置き場所は残っているが、読まず、変えない。
    Leftover(PathBuf),
}

impl UserLayerPlacement {
    /// 置き場所の候補 `candidates` から、利用者の層の置き場所を決める。
    ///
    /// - `Specified` なら、指定したディレクトリを使う。何も移さず、残した置き場所も持たない
    /// - `Unspecified` で、`~/.releash` が無く、この変更の前の置き場所があれば、`~/.releash` を使い、
    ///   この変更の前の置き場所を移す元にする
    /// - `Unspecified` で、`~/.releash` があれば、`~/.releash` を使い、何も移さない。この変更の前の置き場所が
    ///   あれば、読まずに残す置き場所として持つ。2 つの置き場所のファイルは混ぜない。同じ名前のファイルの
    ///   片方が失われるためである
    /// - `Unspecified` で、どちらも無ければ、`~/.releash` を使い、何も移さず、残した置き場所も持たない
    pub fn decide(candidates: UserLayerCandidates) -> Self {
        let (path, previous) = match candidates {
            UserLayerCandidates::Specified(path) => (path, PreviousUserLayer::Untouched),
            UserLayerCandidates::Unspecified {
                home,
                home_exists,
                legacy,
            } => (
                home,
                match legacy {
                    None => PreviousUserLayer::Untouched,
                    Some(path) if home_exists => PreviousUserLayer::Leftover(path),
                    Some(path) => PreviousUserLayer::Migrate(path),
                },
            ),
        };
        Self {
            directory: WorkflowDirectory::new(path),
            previous,
        }
    }

    /// 利用者の層のディレクトリを返す。移すときは、移した先である。
    pub fn directory(&self) -> &WorkflowDirectory {
        &self.directory
    }

    /// サーバの起動時に [`Self::directory`] へ移す、この変更の前の置き場所を返す。移さないときは None。
    pub fn migrate_from(&self) -> Option<&Path> {
        if let PreviousUserLayer::Migrate(path) = &self.previous {
            Some(path)
        } else {
            None
        }
    }

    /// 移す元の直下にある、名前が `entry` の項目を、[`Self::directory`] へ移すかを決める。
    ///
    /// `.releash` だけが偽である。`.releash` は、この変更の前の Releash が補完用のファイルを作ったフォルダで、
    /// 中のファイルを含めて、移した先に残さない。ほかの名前は、`.` で始まる名前を含めて、真である。
    /// 移す元を持たない置き場所では、どの名前でも偽である。
    pub fn carries_over(&self, entry: &OsStr) -> bool {
        self.migrate_from().is_some() && entry != ".releash"
    }

    /// サーバが読まずに残す、この変更の前の置き場所を返す。無ければ None。
    ///
    /// サーバの起動の入口は、これがあるとき、残っていることを warn のログに出す。
    pub fn leftover(&self) -> Option<&Path> {
        if let PreviousUserLayer::Leftover(path) = &self.previous {
            Some(path)
        } else {
            None
        }
    }
}

#[cfg(test)]
#[path = "directory_test.rs"]
mod directory_tests;
