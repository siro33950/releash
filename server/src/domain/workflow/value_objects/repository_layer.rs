use std::path::{Path, PathBuf};

/// 利用者が、登録した Repository の層の定義と PromptFile を、サーバが読んで使うことを認めたか。
///
/// 単位は登録した Repository で、その worktree の全部に共通である。
/// 記録は、アプリ全体の設定（`AppConfig`）が持つ。Repository の中には記録しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepositoryTrust {
    /// 利用者がまだ決めていない。信用していない Repository として扱う。
    Undecided,
    /// 利用者が信用した。
    Trusted,
    /// 利用者が確認を断ったか、信用を取り消した。
    Declined,
}

/// 登録した Repository の worktree と、その Repository の信用。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ManagedWorktree {
    path: String,
    repository: String,
    trust: RepositoryTrust,
}

impl ManagedWorktree {
    /// worktree の正規の path `path`、その worktree を持つ登録した Repository の path `repository`、
    /// その Repository の信用 `trust` から作る。
    ///
    /// `repository` は、アプリ全体の設定に登録されているとおりの値である。
    /// `trust` は、同じ設定の `AppConfig::repository_trust` が返した値である。
    pub fn new(path: String, repository: String, trust: RepositoryTrust) -> Self {
        Self {
            path,
            repository,
            trust,
        }
    }

    /// worktree の正規の path を返す。
    pub fn path(&self) -> &str {
        &self.path
    }

    /// worktree の正規の path を取り出す。
    pub fn into_path(self) -> String {
        self.path
    }

    /// この worktree を持つ、登録した Repository の path を返す。
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// この worktree を持つ Repository の信用を返す。
    pub fn trust(&self) -> RepositoryTrust {
        self.trust
    }

    /// この worktree のリポジトリの層のディレクトリを返す。worktree の直下の `.releash` である。
    pub fn layer_directory(&self) -> PathBuf {
        Path::new(self.path()).join(".releash")
    }

    /// この worktree のリポジトリの層を、定義と PromptFile を探す層の並びに入れるかを返す。
    ///
    /// 信用が `Trusted` のときだけ真。層のディレクトリがあるかは見ない。ディレクトリが無いときは、
    /// ファイルが無い層として扱う。`Undecided` と `Declined` では偽で、層の中のファイルは、定義、部品、
    /// PromptFile のどれとしても読まない。
    pub fn searches_repository_layer(&self) -> bool {
        self.trust == RepositoryTrust::Trusted
    }

    /// path `worktree` の worktree の、リポジトリの層のディレクトリを返す。
    ///
    /// 解決済みの worktree の [`Self::layer_directory`] と同じ値である。worktree を解決する前に、層の
    /// ディレクトリの変化を監視する対象を決めるのに使う。`worktree` が登録した Repository の worktree かは確かめない。
    pub fn layer_directory_of(worktree: &Path) -> PathBuf {
        worktree.join(".releash")
    }
}

/// 対象の worktree のリポジトリの層と、サーバがそれを読むかを利用者に示す材料。
///
/// 層のディレクトリがあるかを持つ。定義と PromptFile を探す層の並びは、これを使わず、
/// `ManagedWorktree::searches_repository_layer` で決まる。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepositoryLayer {
    repository: String,
    directory: PathBuf,
    trust: RepositoryTrust,
    present: bool,
}

impl RepositoryLayer {
    /// worktree `worktree` のリポジトリの層を作る。
    ///
    /// Repository の path、層のディレクトリ、信用は、`worktree` から取る。
    /// `present` は、層のディレクトリ（`ManagedWorktree::layer_directory`）があるかである。
    pub fn new(worktree: &ManagedWorktree, present: bool) -> Self {
        Self {
            repository: worktree.repository().into(),
            directory: worktree.layer_directory(),
            trust: worktree.trust(),
            present,
        }
    }

    /// worktree を持つ、登録した Repository の path を返す。
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// 層のディレクトリの絶対 path を返す。
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// サーバがこの層を読むか、読まないならその理由を返す。
    ///
    /// - ディレクトリが無ければ、信用に関わらず `Absent`
    /// - ディレクトリがあり、信用が `Trusted` なら `Read`
    /// - ディレクトリがあり、信用が `Undecided` なら `AwaitingDecision`
    /// - ディレクトリがあり、信用が `Declined` なら `Declined`
    pub fn usage(&self) -> RepositoryLayerUse {
        match (self.present, self.trust) {
            (false, _) => RepositoryLayerUse::Absent,
            (true, RepositoryTrust::Trusted) => RepositoryLayerUse::Read,
            (true, RepositoryTrust::Undecided) => RepositoryLayerUse::AwaitingDecision,
            (true, RepositoryTrust::Declined) => RepositoryLayerUse::Declined,
        }
    }
}

/// 対象の worktree のリポジトリの層を、サーバが読むか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RepositoryLayerUse {
    /// worktree に層のディレクトリが無い。
    Absent,
    /// 層のディレクトリがあり、信用した Repository なので読む。
    Read,
    /// 層のディレクトリがあり、信用するかを利用者がまだ決めていないので読まない。画面は、信用するかを利用者に尋ねる。
    AwaitingDecision,
    /// 層のディレクトリがあり、利用者が確認を断ったか信用を取り消したので読まない。
    Declined,
}
