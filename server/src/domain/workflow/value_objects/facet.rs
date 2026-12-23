use std::collections::BTreeMap;

use crate::domain::workflow::{NodeDefinitionId, ResolvedWorkflowDefinition, WorkflowError};

/// Session の prompt を構成する Facet の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FacetKind {
    Policy,
    Knowledge,
    Instruction,
}

impl std::str::FromStr for FacetKind {
    type Err = WorkflowError;

    /// Facet の種類を解釈し、解釈できない指定を拒否する。
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "policy" => Ok(Self::Policy),
            "knowledge" => Ok(Self::Knowledge),
            "instruction" => Ok(Self::Instruction),
            _ => Err(WorkflowError::validation(format!(
                "不明なファセットの種類: {value}"
            ))),
        }
    }
}

impl FacetKind {
    /// Facet の種類の正規識別子を返す。
    pub fn canonical_name(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::Knowledge => "knowledge",
            Self::Instruction => "instruction",
        }
    }
}

/// 出所のディレクトリを起点とする、Facet の相対パス。`facets/policies/coding.md` が例である。
///
/// 定義の `facets` の欄に書いた指定のうち、書き方に合うものだけがこの型になる。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FacetPath(String);

impl FacetPath {
    /// 定義の `facets` の欄に書いた指定 `value` を、Facet のパスにする。
    ///
    /// 次の指定は、出所のディレクトリの外を指しうるので受け付けない。
    ///
    /// - 空の指定
    /// - `./` か `../` で始まる指定
    /// - `/` で区切った要素に `..` を含む指定
    /// - 絶対パス
    ///
    /// 種類別のフォルダの名前と拡張子は補わない。書いたとおりのパスになる。
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidFacetPath> {
        let value = value.into();
        if value.is_empty()
            || value.starts_with("./")
            || value.starts_with('/')
            || value.split('/').any(|part| part == "..")
        {
            Err(InvalidFacetPath { value })
        } else {
            Ok(Self(value))
        }
    }

    /// 出所のディレクトリからの相対パスを返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Facet のパスの書き方に合わない指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidFacetPath {
    /// 定義に書かれていた指定。
    pub value: String,
}

impl InvalidFacetPath {
    /// この失敗を表す Diagnostic の code を返す。`FAC001` である。
    pub fn diagnostic_code(&self) -> &'static str {
        "FAC001"
    }
}

/// 入力の誤りとして、`WorkflowError::Validation` にする。文言は `InvalidFacetPath` の表示である。
impl From<InvalidFacetPath> for WorkflowError {
    fn from(error: InvalidFacetPath) -> Self {
        Self::Validation(error.to_string())
    }
}

/// Diagnostic の message にする文を書く。書かれていた指定を含める。
impl std::fmt::Display for crate::domain::workflow::InvalidFacetPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ファセットの相対パスが不正です: '{}'", self.value)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FacetContents {
    pub policy: Option<String>,
    pub knowledge: Vec<String>,
    pub instruction: Option<String>,
}

impl FacetContents {
    pub fn is_empty(&self) -> bool {
        self.policy.is_none() && self.knowledge.is_empty() && self.instruction.is_none()
    }
}

/// 実行する workflow の、Session の定義ごとの facet の中身。定義は ID で指す。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkflowFacetContents {
    nodes: BTreeMap<NodeDefinitionId, FacetContents>,
}

impl WorkflowFacetContents {
    /// 定義 `definition` の facet の中身を返す。
    ///
    /// item ごとの定義では、`ResolvedWorkflowDefinition::loaded_node` で引いた元の定義の中身を返す。
    pub fn for_node(
        &self,
        workflow: &ResolvedWorkflowDefinition,
        definition: &NodeDefinitionId,
    ) -> Option<&FacetContents> {
        self.nodes.get(&workflow.loaded_node(definition)?.id)
    }

    /// Session の定義ごとの facet の中身から作る。
    pub fn new(nodes: BTreeMap<NodeDefinitionId, FacetContents>) -> Self {
        Self { nodes }
    }
}

#[cfg(test)]
#[path = "facet_test.rs"]
pub(crate) mod facet_tests;
