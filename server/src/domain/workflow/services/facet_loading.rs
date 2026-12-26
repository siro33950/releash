use crate::domain::workflow::value_objects::diagnostic::{
    DiagnosticFacet, DiagnosticItem, DiagnosticStage, Severity,
};
use crate::domain::workflow::{
    DefinitionOrigin, DefinitionOrigins, Facet, FacetKind, FacetPath, OriginFile,
    WorkflowDefinition, WorkflowDefinitionContent, WorkflowError,
};

/// Session の Node が参照する Facet のパスのうち、層の並びのどの層にもファイルが無いもの一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingFacetReference {
    pub node: String,
    pub kind: FacetKind,
    pub path: FacetPath,
}

impl MissingFacetReference {
    /// この失敗を表す Diagnostic の code を返す。`FAC002` である。
    pub fn diagnostic_code(&self) -> &'static str {
        "FAC002"
    }
}

/// Diagnostic の message にする文を書く。
/// `node '<Node の名前>' が存在しないファセット '<Facet のパス>' (<種類の正規識別子>) を参照しています` とする。
impl std::fmt::Display for MissingFacetReference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "node '{}' が存在しないファセット '{}' ({}) を参照しています",
            self.node,
            self.path.as_str(),
            self.kind.canonical_name()
        )
    }
}

/// 定義 `workflow` の Session が `facets` の欄に書いた指定を、Node の名前、種類、指定の組で全件返す。
/// 種類は、指定を書いた欄で決まる。指定は、書かれていたとおりの値である。
/// 順序は Node の並び順にし、同じ Node の中では policy、knowledge、instruction の順にする。
/// 同じ指定を複数の Node が書いていれば、Node ごとに一件ずつ返す。
pub fn facet_references(workflow: &WorkflowDefinitionContent) -> Vec<(&str, FacetKind, &str)> {
    let mut references = Vec::new();
    for node in &workflow.nodes {
        if let Some(session) = node.session() {
            references.extend(
                session
                    .facets
                    .specs()
                    .map(|(kind, spec)| (node.name.as_str(), kind, spec)),
            );
        }
    }
    references
}

/// Facet のパスごとに、ファイルがある層から、使われるファイルと隠れたファイルを決めた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetLocations {
    found: std::collections::BTreeMap<FacetPath, Vec<OriginFile>>,
}

impl FacetLocations {
    /// パスごとに確かめた、ファイルがある層 `found` から作る。
    ///
    /// `found` の各組は、Facet のパスと、そのパスのファイルがある層である。
    /// どの層にもファイルが無いパスは、空の集合を持つ。ファイルは、`origins` の層の
    /// `OriginDirectory::facet` が決め、`origins.directories()` の順（近い層の順）に並べる。
    /// 同じパスの組が複数あれば、層を合わせる。`origins.directories()` に無い層は、`found` にあっても使わない。
    pub fn new(
        origins: &DefinitionOrigins,
        found: Vec<(FacetPath, std::collections::BTreeSet<DefinitionOrigin>)>,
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
                    .map(|directory| directory.facet(&path))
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

    /// [`Self::used`] のファイルから取得した Facet `used` を受け取り、解決した Facet にする。
    ///
    /// `used` の Facet のファイルが、[`Self::used`] のファイルと過不足なく一致しないときは、
    /// `WorkflowError::InvalidState` で失敗する。
    pub fn resolve(self, used: Vec<Facet>) -> Result<ResolvedFacets, WorkflowError> {
        let mut used = used;
        used.sort_by(|a, b| a.file().relative_path().cmp(b.file().relative_path()));
        if !self.used().into_iter().eq(used.iter().map(Facet::file)) {
            return Err(WorkflowError::InvalidState(
                "取得したファセットが選択したファイルと一致しません".into(),
            ));
        }
        Ok(ResolvedFacets {
            locations: self,
            used,
        })
    }
}

/// Facet のパスごとの、使われる Facet と、隠れたファイル。
///
/// [`FacetLocations::resolve`] だけが作る。使われる Facet は、使われるファイルから取得したものである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFacets {
    locations: FacetLocations,
    used: Vec<Facet>,
}

impl ResolvedFacets {
    /// パス `path` で使われる Facet を返す。層の並びのどの層にもファイルが無ければ None。
    pub fn used(&self, path: &FacetPath) -> Option<&Facet> {
        self.used
            .binary_search_by(|facet| facet.file().relative_path().cmp(path.as_str()))
            .ok()
            .map(|index| &self.used[index])
    }

    /// パス `path` で使われる Facet を返す。
    ///
    /// 層の並びのどの層にもファイルが無ければ、`WorkflowError::NotFound` で失敗する。
    pub fn get(&self, path: &FacetPath) -> Result<&Facet, WorkflowError> {
        self.used(path)
            .ok_or_else(|| WorkflowError::NotFound(path.as_str().into()))
    }

    /// パス `path` で隠れたファイルを、近い層の順に全件返す。
    ///
    /// 使われるファイルより遠い層にある、同じパスのファイルである。無ければ空。
    /// 同じパスのファイルが 3 つの層の全部にあるときは、利用者の層のファイルと builtin のファイルを返す。
    pub fn hidden(&self, path: &FacetPath) -> &[OriginFile] {
        self.locations
            .found
            .get(path)
            .and_then(|files| files.get(1..))
            .unwrap_or_default()
    }
}

/// Facet を参照する定義と Node。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetUsageEntry {
    pub workflow_name: String,
    pub node_name: String,
}

/// 定義から参照された Facet 一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferencedFacet {
    /// 参照を書いた `facets` の欄で決まる種類。
    pub kind: FacetKind,
    /// 使われる Facet。
    pub facet: Facet,
    /// この Facet に隠れた、同じパスのファイル（`ResolvedFacets::hidden`）。無ければ空。
    pub hidden: Vec<OriginFile>,
    /// この Facet を、この種類で参照する定義と Node。
    pub usage: Vec<FacetUsageEntry>,
}

/// 定義から Facet への参照を、種類とパスの組ごとにまとめたもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacetReferences {
    references: std::collections::BTreeMap<(FacetKind, FacetPath), Vec<FacetUsageEntry>>,
}

impl FacetReferences {
    /// 定義 `definitions` の Session が書いた参照を、種類とパスの組ごとに集める。
    ///
    /// - 内容を解釈できなかった定義の参照と、書き方に合わない指定（`FacetPath::new` の失敗）は含めない。
    /// - 同じパスを違う欄から参照していれば、種類ごとに別の組にする。
    pub fn new(definitions: &[WorkflowDefinition]) -> Self {
        let mut references = std::collections::BTreeMap::new();
        for content in definitions
            .iter()
            .filter_map(|definition| definition.content().ok())
        {
            for (node, kind, spec) in facet_references(content) {
                if let Ok(path) = FacetPath::new(spec) {
                    references
                        .entry((kind, path))
                        .or_insert_with(Vec::new)
                        .push(FacetUsageEntry {
                            workflow_name: content.name.clone(),
                            node_name: node.into(),
                        });
                }
            }
        }
        Self { references }
    }

    /// 種類 `kind` の参照だけにする。
    pub fn of_kind(self, kind: FacetKind) -> Self {
        let mut result = self;
        result.references.retain(|(k, _), _| *k == kind);
        result
    }

    /// 種類 `kind` の、パス `path` の参照だけにする。
    ///
    /// `path` が Facet のパスの書き方に合わないとき、その種類でどの定義からも参照されていないときは、空になる。
    pub fn only(self, kind: FacetKind, path: &str) -> Self {
        let mut result = self.of_kind(kind);
        result.references.retain(|(_, p), _| p.as_str() == path);
        result
    }

    /// 参照されたパスを、重複なく返す。
    pub fn paths(&self) -> Vec<FacetPath> {
        self.references
            .keys()
            .map(|(_, p)| p.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// 参照を、解決した Facet `facets` と組にして返す。
    ///
    /// `facets` は、[`Self::paths`] のパスを解決したものである。層の並びのどの層にもファイルが無いパスの参照は含めない。
    /// 順序は、policy、knowledge、instruction の順にし、同じ種類の中ではパスの昇順にする。
    pub fn resolve(self, facets: &ResolvedFacets) -> Vec<ReferencedFacet> {
        self.references
            .into_iter()
            .filter_map(|((kind, path), usage)| {
                Some(ReferencedFacet {
                    kind,
                    facet: facets.used(&path)?.clone(),
                    hidden: facets.hidden(&path).to_vec(),
                    usage,
                })
            })
            .collect()
    }
}

/// Session の Node `node` が `facets` の欄 `kind` に書いた指定 `spec` についての、Error の Diagnostic を作る。
///
/// 段階は `DiagnosticStage::for_code` が code から決める。対象の workflow 名、Node の名前、Facet の指定、
/// 種類を持つ。位置と対象のファイルは持たない。定義ファイルを持つ呼び出し元が入れる。
pub(crate) fn facet_diagnostic(
    workflow: &str,
    node: &str,
    kind: FacetKind,
    spec: &str,
    code: &str,
    message: String,
) -> DiagnosticItem {
    DiagnosticItem {
        code: code.into(),
        severity: Severity::Error,
        stage: DiagnosticStage::for_code(code),
        span: None,
        message,
        workflow_name: Some(workflow.into()),
        node_name: Some(node.into()),
        facet: Some(DiagnosticFacet {
            kind,
            path: spec.into(),
        }),
        field: Some(kind.canonical_name().into()),
        file: None,
    }
}

/// Facet の本文 `content` が、Node の入力 `inputs` と `schemas` で解決できない値を参照しているときの
/// Diagnostic を、誤りごとに返す。誤りが無ければ空である。
///
/// code と message は、`validation::ValidationError` の `diagnostic_code` と表示である。
/// 対象の Node と Facet は、Diagnostic の項目が持つ。message には入れない。
/// 本文を検査するのは、定義の診断である。実行は、開始時に検査に通った本文を固定して使うので、
/// Session の起動では検査しない。
pub(crate) fn facet_content_diagnostics(
    workflow: &str,
    node: &str,
    inputs: &[crate::domain::workflow::InputParam],
    schemas: &std::collections::BTreeMap<String, crate::domain::workflow::SchemaDef>,
    kind: FacetKind,
    spec: &str,
    content: &str,
) -> Vec<DiagnosticItem> {
    let mut errors = Vec::new();
    super::reference::validate_node_template_content(inputs, schemas, content, &mut errors);
    errors
        .into_iter()
        .map(super::validation::reference_error_to_validation_error)
        .map(|error| {
            facet_diagnostic(
                workflow,
                node,
                kind,
                spec,
                error.diagnostic_code(),
                error.to_string(),
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "facet_loading_test.rs"]
mod facet_loading_tests;
