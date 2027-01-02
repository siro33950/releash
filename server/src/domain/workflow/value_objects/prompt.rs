use std::collections::BTreeMap;

use crate::domain::workflow::WorkflowError;

/// Session に渡すファイルの種類。パスを書いた `prompts` の field で決まる。
///
/// ファイルを置くフォルダの名前は、種類に関わらない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PromptKind {
    /// `system` に書いたファイル。本文は、最初の指示とは別に provider へ渡る（`ProviderLaunchOptions`）。
    System,
    /// `user` に書いたファイル。本文は最初の指示の本文になる。
    User,
}

impl std::str::FromStr for PromptKind {
    type Err = WorkflowError;

    /// 種類の指定 `value` を読む。`system` と `user` 以外は、`WorkflowError::Validation`
    /// （`不明な prompt の種類: <値>`）で失敗する。
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.canonical_name() == value)
            .ok_or_else(|| WorkflowError::validation(format!("不明な prompt の種類: {value}")))
    }
}

impl PromptKind {
    /// 種類の全件。`system`、`user` の順である。
    pub const ALL: [Self; 2] = [Self::System, Self::User];

    /// 定義に書く field の名前を返す。`system` か `user` である。
    pub fn canonical_name(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
        }
    }
}

/// 層のディレクトリを起点とする、Session に渡すファイルの相対パス。`prompts/policies/coding.md` が例である。
///
/// 定義の `prompts` に書いた指定のうち、書き方に合うものだけがこの型になる。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PromptPath(String);

impl PromptPath {
    /// 定義の `prompts` に書いた指定 `value` を、ファイルのパスにする。
    ///
    /// 次の指定は、層のディレクトリの外を指しうるので受け付けない。
    ///
    /// - 空の指定
    /// - `./` か `../` で始まる指定
    /// - `/` で区切った要素のどれかが `..` である指定
    /// - 絶対パス
    ///
    /// フォルダの名前と拡張子は補わない。書いたとおりのパスになる。
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidPromptPath> {
        let value = value.into();
        if value.is_empty()
            || value.starts_with("./")
            || value.starts_with('/')
            || value.split('/').any(|part| part == "..")
        {
            Err(InvalidPromptPath { value })
        } else {
            Ok(Self(value))
        }
    }

    /// 層のディレクトリからの相対パスを返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// `prompts` のパスの書き方に合わない指定。定義の誤りの種類は、値の形の誤り
/// （`DefinitionErrorKind::InvalidValue`）である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidPromptPath {
    /// 定義に書かれていた指定。
    pub value: String,
}

/// 入力の誤りとして、`WorkflowError::Validation` にする。文言は `InvalidPromptPath` の表示である。
impl From<InvalidPromptPath> for WorkflowError {
    fn from(error: InvalidPromptPath) -> Self {
        Self::Validation(error.to_string())
    }
}

/// Diagnostic の message にする文を書く。書かれていた指定を含める。
///
/// 文言は `prompts のパスの書き方が不正です: '<指定>'` である。
impl std::fmt::Display for InvalidPromptPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "prompts のパスの書き方が不正です: '{}'", self.value)
    }
}

/// 1 つの Session の `prompts` のファイルの本文。種類ごとに、書いた順に並ぶ。
///
/// 定義の `prompts` から `PromptContents::resolve` だけが作る。種類と順は、作った後に変えられない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptContents<'a> {
    /// `system` に書いたファイルの本文。
    system: Vec<&'a str>,
    /// `user` に書いたファイルの本文。
    user: Vec<&'a str>,
}

impl<'a> PromptContents<'a> {
    /// Session の `prompts` に書いた指定 `prompts` の本文を、パスと本文の組 `contents` から引く。
    ///
    /// 種類ごとに、書いた順に並べる。`prompts` に、パスの書き方に合わない指定か、`contents` に
    /// 本文の無いパスが 1 つでもあれば None を返す。一部だけの本文は返さない。
    pub fn resolve(
        prompts: &super::SessionPrompts,
        contents: &'a BTreeMap<PromptPath, String>,
    ) -> Option<Self> {
        let resolve = |paths: &[String]| {
            paths
                .iter()
                .map(|path| {
                    contents
                        .get(&PromptPath::new(path).ok()?)
                        .map(String::as_str)
                })
                .collect::<Option<Vec<_>>>()
        };
        Some(Self {
            system: resolve(&prompts.system)?,
            user: resolve(&prompts.user)?,
        })
    }

    /// provider の system prompt に足す文言を決める。
    ///
    /// `system` の本文を、書いた順に空行で区切ってつなぐ。`system` が空のときは None を返す。
    /// 新しい会話の起動と、会話を引き継いだ起動は、同じ文言を使う。
    pub fn system_prompt(&self) -> Option<String> {
        (!self.system.is_empty()).then(|| self.system.join("\n\n"))
    }

    /// 最初の指示の本文を決める。
    ///
    /// `user` の本文を、書いた順に空行で区切ってつなぐ。`user` が空のときは None を返す。
    /// `system` の本文は含めない。本文の中の `{{ }}` は、値に置き換えない。
    pub fn user_body(&self) -> Option<String> {
        (!self.user.is_empty()).then(|| self.user.join("\n\n"))
    }
}

#[cfg(test)]
#[path = "prompt_test.rs"]
pub(crate) mod prompt_tests;
