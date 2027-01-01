use std::path::{Path, PathBuf};

use crate::domain::workflow::{
    DefinitionOrigin, DefinitionOrigins, OriginFile, PromptKind, PromptPath, WorkflowError,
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
    /// サーバが使っている利用者の層と builtin。worktree を対象にしない。
    AppliedConfigDirectory,
    /// 登録した Repository の worktree。値は、利用者が指定したとおりの worktree の path である。
    /// 設定画面で同じ worktree を選んだときと同じ層の並びを診断する。
    Worktree(String),
    /// 利用者が指定した、workflow 定義を置いたディレクトリ。利用者の層として扱う。
    Directory(DiagnosticsDirectory),
}

impl WorkflowDiagnosticsTarget {
    /// 診断の要求が指定したディレクトリ `directory` と worktree `worktree` から、診断の対象を決める。
    ///
    /// - どちらも無ければ `AppliedConfigDirectory`
    /// - `worktree` だけなら `Worktree`
    /// - `directory` だけなら `Directory`。絶対 path でなければ `DiagnosticsDirectory::new` の失敗で失敗する
    /// - 両方を指定した要求は、`WorkflowError::Validation`
    ///   （`diagnostics target directory and worktree cannot be specified together`）で拒否する
    pub fn new(
        directory: Option<PathBuf>,
        worktree: Option<String>,
    ) -> Result<Self, WorkflowError> {
        match (directory, worktree) {
            (None, None) => Ok(Self::AppliedConfigDirectory),
            (None, Some(path)) => Ok(Self::Worktree(path)),
            (Some(path), None) => DiagnosticsDirectory::new(path).map(Self::Directory),
            (Some(_), Some(_)) => Err(WorkflowError::Validation(
                "diagnostics target directory and worktree cannot be specified together".into(),
            )),
        }
    }

    /// この対象が worktree を対象にするとき、利用者が指定した worktree の path を返す。
    ///
    /// `Worktree` でだけ返す。ほかの対象は worktree を対象にしないので None。
    pub fn worktree(&self) -> Option<&str> {
        if let Self::Worktree(path) = self {
            Some(path)
        } else {
            None
        }
    }

    /// この対象の診断が定義と `prompts` のファイルを探す層の並びを返す。
    ///
    /// `applied` は、[`Self::worktree`] の worktree を対象に、サーバが決めた層の並びである。
    /// worktree を対象にしない対象では、利用者の層と builtin の並びである。
    /// 利用者が指定したディレクトリの診断では、利用者の層を、指定したディレクトリに差し替える
    /// （`DefinitionOrigins::with_user_directory`）。ほかの対象では、`applied` をそのまま返す。
    pub fn origins(&self, applied: &DefinitionOrigins) -> DefinitionOrigins {
        match self {
            Self::Directory(dir) => applied.with_user_directory(dir),
            _ => applied.clone(),
        }
    }

    /// 層 `origin` の定義を、この対象が診断するかを返す。
    ///
    /// サーバが使っている定義の診断（`AppliedConfigDirectory` と `Worktree`）では、どの層も真。
    /// 利用者が指定したディレクトリの診断では、利用者の層だけが真で、builtin は偽である。
    pub fn diagnoses(&self, origin: DefinitionOrigin) -> bool {
        !matches!(self, Self::Directory(_)) || origin == DefinitionOrigin::User
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 診断の重大度。
pub enum Severity {
    Error,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Diagnostic の種類が属する分類。定義の誤りは、型、参照の解決、名前の規則のどれかで検出する。
pub enum DiagnosticStage {
    /// 型。field の有無と値の形を確かめる。定義を読めない誤りと、Lua の評価の誤りも、ここに入る。
    ParseShape,
    /// 参照の解決。書いた参照が、その場所で使える値やファイルを指すかを確かめる。
    /// 誤りでない知らせ（Info）も、ここに入る。
    Resolve,
    /// 名前の規則。識別子の規則、予約語、名前の重複を確かめる。
    Name,
}

/// 定義の誤りの種類。定義が、型、参照の解決、名前の規則のどれかに合わない。
///
/// 定義の中身の誤りと、ファイルを解釈する前に決まる workflow 名の誤り（規則に合わないファイル名、
/// 同じ層の同じ名前の定義）の両方を表す。定義のファイルを読めない誤りと、知らせは含まない。
/// 定義の検査（`validation::validate_all`、`validation::validate_name`）が返す誤りは、この種類だけを
/// 持つ。定義を読む側、目録、`prompts` のファイルの解決も、同じ誤りにこの種類を使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefinitionErrorKind {
    /// 未知の field。その場所に書けない field を書いた。Sequence か Fanout に書いた `artifact`、
    /// Session の宣言か Fanout の子の要素に書いた `lifetime`、Session でない Node を指す Sequence の子の
    /// 要素に書いた `lifetime` が入る。
    UnknownField,
    /// 必須の field が無い。`next` の無い Sequence の子、`default` の無い enum の分岐、
    /// `main` の無い定義が入る。
    MissingField,
    /// 値の形が違う。field の値が、その field の受け付ける形や範囲に無い。
    /// 1 未満の `max_iterations`、`prompts` のパスの書き方の誤り、空の `nodes` や `children`、
    /// 上限を超えた Node の数、object でない Artifact の Contract、`transient`・`scoped`・`singleton` の
    /// どれでもない `lifetime` が入る。
    InvalidValue,
    /// 解決できない参照。書いた参照が、その場所で使える値、Node、Contract、ファイルを指さない。
    /// 指す先の型がその場所に合わない参照（boolean でない field を指す `check`、enum でない field を
    /// 指す `match`、enum に無い値の `cases` のキー、配列でない値を指す `each`、要素の型が子の
    /// input の Contract と合わない `each`）も、この種類である。
    /// `main` から到達できない Node、複数の Sequence か Fanout の子にした Node、子にした `main`、
    /// children を通じて自分自身を含む Sequence か Fanout、どの層にも無い `prompts` のファイルが入る。
    /// 実行木全体で 1 つの会話にならない `lifetime: singleton` の要素も、この種類である。`each` を書いた子の
    /// 下にある要素と、Fanout の異なる子の下から届く要素が当たる。
    UnresolvedReference,
    /// 配線の無い input。子が宣言した input に、children の要素の `inputs` が値を配線していない。
    UnwiredInput,
    /// 識別子の規則に合わない名前。
    InvalidIdentifier,
    /// 予約語を使った名前。
    ReservedName,
    /// 重複した名前。同じ Sequence か Fanout に同じ Node を複数回置いた定義、同じ層の同じ名前の
    /// 定義が入る。
    DuplicateName,
}

/// Diagnostic の種類。定義の誤りと知らせの分類は、ここだけが決める。
///
/// 同じ種類の誤りは、書いた構文によらず同じ code になる。構文ごとの専用の種類は設けない。
/// YAML と Lua で同じ誤りは、同じ種類になる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticKind {
    /// YAML の構文の誤り。定義のファイルを読み込めないときも、この種類である。
    Syntax,
    /// Lua の構文の誤り。
    LuaSyntax,
    /// Lua の評価の誤り。実行時の誤り、上限の超過、`r.workflow{}` を返さない定義が入る。
    /// 無い API を呼んだ定義も、この種類である。
    LuaEvaluation,
    /// Lua の `require` を解決できない。
    LuaRequire,
    /// 定義の誤り。
    Definition(DefinitionErrorKind),
    /// builtin の workflow 定義であることの知らせ。
    BuiltinWorkflow,
    /// 対象の worktree のリポジトリを信用していないので、`.releash/` を読んでいないことの知らせ。
    UntrustedRepository,
    /// builtin の `prompts` のファイルであることの知らせ。
    BuiltinPrompt,
}

impl From<DefinitionErrorKind> for DiagnosticKind {
    fn from(kind: DefinitionErrorKind) -> Self {
        Self::Definition(kind)
    }
}

impl DiagnosticKind {
    /// この種類の code を返す。種類ごとに 1 つで、ほかの種類と重ならない。
    pub const fn code(self) -> &'static str {
        match self {
            Self::Syntax => "WFS001",
            Self::Definition(DefinitionErrorKind::UnknownField) => "WFS002",
            Self::Definition(DefinitionErrorKind::MissingField) => "WFS003",
            Self::Definition(DefinitionErrorKind::InvalidValue) => "WFS004",
            Self::LuaSyntax => "WFS009",
            Self::LuaEvaluation => "WFS010",
            Self::LuaRequire => "WFS011",
            Self::Definition(DefinitionErrorKind::UnresolvedReference) => "WFR001",
            Self::Definition(DefinitionErrorKind::UnwiredInput) => "WFR002",
            Self::Definition(DefinitionErrorKind::InvalidIdentifier) => "WFN001",
            Self::Definition(DefinitionErrorKind::ReservedName) => "WFN002",
            Self::Definition(DefinitionErrorKind::DuplicateName) => "WFN003",
            Self::BuiltinWorkflow => "WFI000",
            Self::UntrustedRepository => "WFI001",
            Self::BuiltinPrompt => "WFI002",
        }
    }

    /// この種類が属する分類を返す。
    pub const fn stage(self) -> DiagnosticStage {
        match self {
            Self::Syntax
            | Self::Definition(
                DefinitionErrorKind::UnknownField
                | DefinitionErrorKind::MissingField
                | DefinitionErrorKind::InvalidValue,
            )
            | Self::LuaSyntax
            | Self::LuaEvaluation
            | Self::LuaRequire => DiagnosticStage::ParseShape,
            Self::Definition(
                DefinitionErrorKind::UnresolvedReference | DefinitionErrorKind::UnwiredInput,
            )
            | Self::BuiltinWorkflow
            | Self::UntrustedRepository
            | Self::BuiltinPrompt => DiagnosticStage::Resolve,
            Self::Definition(
                DefinitionErrorKind::InvalidIdentifier
                | DefinitionErrorKind::ReservedName
                | DefinitionErrorKind::DuplicateName,
            ) => DiagnosticStage::Name,
        }
    }

    /// この種類の重大度を返す。知らせは Info、それ以外は Error である。
    pub const fn severity(self) -> Severity {
        match self {
            Self::BuiltinWorkflow | Self::UntrustedRepository | Self::BuiltinPrompt => {
                Severity::Info
            }
            _ => Severity::Error,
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

/// Diagnostic が対象にする `prompts` のファイル。種類と指定は、必ず一緒に持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticPrompt {
    /// 指定が書かれていた、定義の `prompts` の field の種類。
    pub kind: PromptKind,
    /// ファイルの指定。定義の `prompts` に書かれていたとおりの値である。
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// 定義または `prompts` のファイルについて検出した一つの診断。
///
/// code、重大度、分類は、種類から決まる（[`DiagnosticKind`]）。種類と食い違う値は持てない。
pub struct DiagnosticItem {
    pub kind: DiagnosticKind,
    pub span: Option<DiagnosticSpan>,
    pub message: String,
    /// 対象の workflow 名（対象の worktree についての知らせでは None）
    pub workflow_name: Option<String>,
    /// 対象の node 名
    pub node_name: Option<String>,
    /// 対象の `prompts` のファイル
    pub prompt: Option<DiagnosticPrompt>,
    /// 対象フィールド
    pub field: Option<String>,
    /// 対象のファイル。workflow の診断では定義のファイル、`prompts` のファイルについての診断ではそのファイルである。
    pub file: Option<OriginFile>,
}

impl DiagnosticItem {
    /// 種類 `kind` と文言 `message` だけを持つ診断を作る。対象は、作った後に足す。
    pub fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            span: None,
            message: message.into(),
            workflow_name: None,
            node_name: None,
            prompt: None,
            field: None,
            file: None,
        }
    }

    pub fn code(&self) -> &'static str {
        self.kind.code()
    }

    pub fn severity(&self) -> Severity {
        self.kind.severity()
    }

    pub fn stage(&self) -> DiagnosticStage {
        self.kind.stage()
    }
}

/// `<code>: <message>` と書く。対象の Node があれば ` node=<Node の名前>`、対象の `prompts` のファイルがあれば
/// ` prompt=<種類>/<指定>`、対象のファイルがあれば ` (<ファイルの絶対パス>)` を、この順に続ける。
///
/// 失敗理由のように文字列だけを残す場所でも、対象の Node とファイルが分かるようにするためである。
/// message は対象を足さずにそのまま書く。message が対象の名前を含む Diagnostic では、
/// 同じ名前が 2 回出る。対象が分からなくなるよりも、重なるほうを採る。
impl std::fmt::Display for DiagnosticItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message)?;
        if let Some(node) = &self.node_name {
            write!(f, " node={node}")?;
        }
        if let Some(prompt) = &self.prompt {
            write!(
                f,
                " prompt={}/{}",
                prompt.kind.canonical_name(),
                prompt.path
            )?;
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

/// 診断の対象にした workflow 定義、または隠れた定義。
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosedWorkflow {
    pub name: String,
    /// 定義のファイル。同じ層の直下で名前が重複しているときは 2 つである。
    pub files: Vec<OriginFile>,
    /// 隠れた定義で、優先された定義（`CatalogEntry::hidden_by`）のファイル。隠れていないときは空。
    pub hidden_by: Vec<OriginFile>,
    /// `DiagnosticReport::items` のうち、対象のファイルがこの定義のファイルである Diagnostic の件数。
    pub summary: DiagnosticSummary,
}

/// 診断の対象にした `prompts` のファイル。
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosedPrompt {
    pub path: PromptPath,
    /// パスを書いた `prompts` の field で決まる種類。
    pub kind: PromptKind,
    /// 使われるファイル。
    pub file: OriginFile,
    /// このファイルに隠れた、同じパスのファイル。近い層の順に並ぶ。無ければ空。
    pub hidden: Vec<OriginFile>,
    /// `DiagnosticReport::items` のうち、対象のファイルがこのファイルである Diagnostic の件数。
    pub summary: DiagnosticSummary,
}

#[derive(Debug, Clone, PartialEq)]
/// 定義と `prompts` のファイルの診断と、その対象。
pub struct DiagnosticReport {
    pub items: Vec<DiagnosticItem>,
    /// 対象にした定義と、隠れた定義。名前の昇順で、同じ名前では近い層の定義が先。
    pub workflows: Vec<DiagnosedWorkflow>,
    /// 対象にした定義が参照する `prompts` のファイル。隠れたファイルは、項目にせず、使われるファイルの `hidden` に持つ。
    pub prompts: Vec<DiagnosedPrompt>,
}

impl DiagnosticReport {
    /// 診断の全体の件数を、重大度ごとに数える。1 件の診断は、定義と `prompts` のファイルの両方に関わっていても 1 件と数える。
    pub fn total(&self) -> DiagnosticSummary {
        let error_count = self
            .items
            .iter()
            .filter(|item| item.severity() == Severity::Error)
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
