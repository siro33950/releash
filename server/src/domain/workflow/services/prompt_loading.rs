use crate::domain::workflow::value_objects::diagnostic::{DiagnosticItem, DiagnosticPrompt};
use crate::domain::workflow::{
    DefinitionOrigin, DefinitionOrigins, DiagnosticKind, OriginFile, PromptFile, PromptKind,
    PromptPath, WorkflowDefinition, WorkflowDefinitionContent, WorkflowError,
};

/// Session の Node が `prompts` に書いたパスのうち、層の並びのどの層にもファイルが無いもの一件。
///
/// 定義の誤りの種類は、解決できない参照（`DefinitionErrorKind::UnresolvedReference`）である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingPromptReference {
    pub node: String,
    pub kind: PromptKind,
    pub path: PromptPath,
}

/// Diagnostic の message にする文を書く。
/// `node '<Node の名前>' の prompts の <種類> に書いたファイル '<パス>' が、どの層にもありません` とする。
impl std::fmt::Display for MissingPromptReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "node '{}' の prompts の {} に書いたファイル '{}' が、どの層にもありません",
            self.node,
            self.kind.canonical_name(),
            self.path.as_str()
        )
    }
}

/// 定義 `workflow` の Session が `prompts` に書いた指定を、Node の名前、種類、指定の組で全件返す。
/// 種類は、指定を書いた field（`system` か `user`）で決まる。指定は、書かれていたとおりの値である。
/// 順序は Node の並び順にし、同じ Node の中では `system`、`user` の順で、それぞれ書いた順にする。
/// 同じ指定を複数の Node が書いていれば、Node ごとに一件ずつ返す。
pub fn prompt_references(workflow: &WorkflowDefinitionContent) -> Vec<(&str, PromptKind, &str)> {
    let mut references = Vec::new();
    for node in &workflow.nodes {
        if let Some(session) = node.session() {
            references.extend(
                session
                    .prompts
                    .specs()
                    .map(|(kind, spec)| (node.name.as_str(), kind, spec)),
            );
        }
    }
    references
}

/// ファイルのパスごとに、ファイルがある層から、使われるファイルと隠れたファイルを決めた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLocations {
    found: std::collections::BTreeMap<PromptPath, Vec<OriginFile>>,
}

impl PromptLocations {
    /// パスごとに確かめた、ファイルがある層 `found` から作る。
    ///
    /// `found` の各組は、ファイルのパスと、そのパスのファイルがある層である。
    /// どの層にもファイルが無いパスは、空の集合を持つ。ファイルは、`origins` の層の
    /// `OriginDirectory::prompt` が決め、`origins.directories()` の順（近い層の順）に並べる。
    /// 同じパスの組が複数あれば、層を合わせる。`origins.directories()` に無い層は、`found` にあっても使わない。
    pub fn new(
        origins: &DefinitionOrigins,
        found: Vec<(PromptPath, std::collections::BTreeSet<DefinitionOrigin>)>,
    ) -> Self {
        let mut origins_by_path = std::collections::BTreeMap::new();
        for (path, found) in found {
            origins_by_path
                .entry(path)
                .or_insert_with(std::collections::BTreeSet::new)
                .extend(found);
        }
        let locations = origins_by_path
            .into_iter()
            .map(|(path, found)| {
                let files = origins
                    .directories()
                    .into_iter()
                    .filter(|directory| found.contains(&directory.origin()))
                    .map(|directory| directory.prompt(&path))
                    .collect();
                (path, files)
            })
            .collect();
        Self { found: locations }
    }

    /// 使われるファイルを、パスの昇順に全件返す。
    ///
    /// パスごとに、層の並びの順に探して、先に見つかったファイルである。参照を書いた定義がどの層にあっても同じである。
    /// どの層にもファイルが無いパスの分は無い。
    pub fn used(&self) -> Vec<&OriginFile> {
        self.found
            .values()
            .filter_map(|files| files.first())
            .collect()
    }

    /// [`Self::used`] のファイルから取得した PromptFile `used` を受け取り、解決した PromptFile にする。
    ///
    /// `used` の PromptFile のファイルが、[`Self::used`] のファイルと過不足なく一致しないときは、
    /// `WorkflowError::InvalidState` で失敗する。
    pub fn resolve(self, used: Vec<PromptFile>) -> Result<ResolvedPrompts, WorkflowError> {
        let mut used = used;
        used.sort_by(|a, b| a.file().relative_path().cmp(b.file().relative_path()));
        if !self
            .used()
            .into_iter()
            .eq(used.iter().map(PromptFile::file))
        {
            return Err(WorkflowError::InvalidState(
                "取得したファイルが選択したファイルと一致しません".into(),
            ));
        }
        Ok(ResolvedPrompts {
            locations: self,
            used,
        })
    }
}

/// ファイルのパスごとの、使われる PromptFile と、隠れたファイル。
///
/// [`PromptLocations::resolve`] だけが作る。使われる PromptFile は、使われるファイルから取得したものである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedPrompts {
    locations: PromptLocations,
    used: Vec<PromptFile>,
}

impl ResolvedPrompts {
    /// パス `path` で使われる PromptFile を返す。層の並びのどの層にもファイルが無ければ None。
    pub fn used(&self, path: &PromptPath) -> Option<&PromptFile> {
        self.used
            .binary_search_by(|prompt| prompt.file().relative_path().cmp(path.as_str()))
            .ok()
            .map(|index| &self.used[index])
    }

    /// パス `path` で使われる PromptFile を返す。
    ///
    /// 層の並びのどの層にもファイルが無ければ、`WorkflowError::NotFound` で失敗する。
    pub fn get(&self, path: &PromptPath) -> Result<&PromptFile, WorkflowError> {
        self.used(path)
            .ok_or_else(|| WorkflowError::NotFound(path.as_str().into()))
    }

    /// パス `path` で隠れたファイルを、近い層の順に全件返す。
    ///
    /// 使われるファイルより遠い層にある、同じパスのファイルである。無ければ空。
    /// 同じパスのファイルが 3 つの層の全部にあるときは、利用者の層のファイルと builtin のファイルを返す。
    pub fn hidden(&self, path: &PromptPath) -> &[OriginFile] {
        self.locations
            .found
            .get(path)
            .and_then(|files| files.get(1..))
            .unwrap_or_default()
    }
}

/// PromptFile を参照する定義と Node。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptUsageEntry {
    pub workflow_name: String,
    pub node_name: String,
}

/// 定義から参照された PromptFile 一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferencedPrompt {
    /// 参照を書いた `prompts`で決まる種類。
    pub kind: PromptKind,
    /// 使われる PromptFile。
    pub prompt: PromptFile,
    /// この PromptFile に隠れた、同じパスのファイル（`ResolvedPrompts::hidden`）。無ければ空。
    pub hidden: Vec<OriginFile>,
    /// この PromptFile を、この種類で参照する定義と Node。
    pub usage: Vec<PromptUsageEntry>,
}

/// 定義から PromptFile への参照を、種類とパスの組ごとにまとめたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptReferences {
    references: std::collections::BTreeMap<(PromptKind, PromptPath), Vec<PromptUsageEntry>>,
}

impl PromptReferences {
    /// 定義 `definitions` の Session が書いた参照を、種類とパスの組ごとに集める。
    ///
    /// - 内容を解釈できなかった定義の参照と、書き方に合わない指定（`PromptPath::new` の失敗）は含めない。
    /// - 同じパスを違う欄から参照していれば、種類ごとに別の組にする。
    pub fn new(definitions: &[WorkflowDefinition]) -> Self {
        let mut references = std::collections::BTreeMap::new();
        for content in definitions
            .iter()
            .filter_map(|definition| definition.content().ok())
        {
            for (node, kind, spec) in prompt_references(content) {
                if let Ok(path) = PromptPath::new(spec) {
                    references
                        .entry((kind, path))
                        .or_insert_with(Vec::new)
                        .push(PromptUsageEntry {
                            workflow_name: content.name.clone(),
                            node_name: node.into(),
                        });
                }
            }
        }
        Self { references }
    }

    /// 種類 `kind` の参照だけにする。
    pub fn of_kind(self, kind: PromptKind) -> Self {
        let mut result = self;
        result.references.retain(|(k, _), _| *k == kind);
        result
    }

    /// 種類 `kind` の、パス `path` の参照だけにする。
    ///
    /// `path` が ファイルのパスの書き方に合わないとき、その種類でどの定義からも参照されていないときは、空になる。
    pub fn only(self, kind: PromptKind, path: &str) -> Self {
        let mut result = self.of_kind(kind);
        result.references.retain(|(_, p), _| p.as_str() == path);
        result
    }

    /// 参照されたパスを、重複なく返す。
    pub fn paths(&self) -> Vec<PromptPath> {
        self.references
            .keys()
            .map(|(_, p)| p.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// 参照を、解決した PromptFile `prompts` と組にして返す。
    ///
    /// `prompts` は、[`Self::paths`] のパスを解決したものである。層の並びのどの層にもファイルが無いパスの参照は含めない。
    /// 順序は、`system`、`user` の順にし、同じ種類の中ではパスの昇順にする。
    pub fn resolve(self, prompts: &ResolvedPrompts) -> Vec<ReferencedPrompt> {
        self.references
            .into_iter()
            .filter_map(|((kind, path), usage)| {
                Some(ReferencedPrompt {
                    kind,
                    prompt: prompts.used(&path)?.clone(),
                    hidden: prompts.hidden(&path).to_vec(),
                    usage,
                })
            })
            .collect()
    }
}

/// Session の Node `node` が `prompts` の `kind` に書いた指定 `spec` についての Diagnostic を作る。
///
/// code、重大度、分類は、種類 `diagnostic` が決める。対象の workflow 名、Node の名前、ファイルの指定と種類を持つ。
/// 対象の field は `prompts.<種類>` である。位置と対象のファイルは持たない。定義ファイルを持つ呼び出し元が入れる。
pub(crate) fn prompt_diagnostic(
    workflow: &str,
    node: &str,
    kind: PromptKind,
    spec: &str,
    diagnostic: DiagnosticKind,
    message: String,
) -> DiagnosticItem {
    DiagnosticItem {
        workflow_name: Some(workflow.into()),
        node_name: Some(node.into()),
        prompt: Some(DiagnosticPrompt {
            kind,
            path: spec.into(),
        }),
        field: Some(format!("prompts.{}", kind.canonical_name())),
        ..DiagnosticItem::new(diagnostic, message)
    }
}

#[cfg(test)]
#[path = "prompt_loading_test.rs"]
mod prompt_loading_tests;
