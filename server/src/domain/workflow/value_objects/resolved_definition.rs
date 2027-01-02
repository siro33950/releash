use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::{FanoutArtifactKeys, WorkflowError};

use super::{
    CommandSpec, FieldPath, InputParam, InputParameterRef, NodeDefinitionId, NodeKindName,
    PromptPath, SchemaDef, SessionSpec, WorkflowDefinitionContent,
};

/// 実行が従う workflow 定義。
///
/// 利用者が名前で書いた定義（`WorkflowDefinitionContent`）を読み込んで作る。
/// Node の定義はどれも ID を持ち、定義どうしの参照はすべて ID である。
/// 名前で書いた定義は書式と検査に使い、実行にはこちらを使う。実行木・事実・配線が指すのはこちらだけである。
/// `each` を書いた子を持つ Fanout が実行されるたびに、item（その回の要素）ごとの定義が加わる。
///
/// ID は定義の中で重複せず、`entry` と定義どうしの参照は、必ずこの定義の中の Node を指す。
/// Session の定義が `prompts` にファイルを書いた定義は、どれも、開始時にファイルの本文を固定した実行のものである
/// （`prompts_fixed`）。固定したファイルのパスと本文は、実行木の `StartedPrompts` が持つ。
/// この定義は、パスの集合も本文も持たない。持つのは、固定したかどうかだけである。
/// 実行木の事実だけを読む処理が、本文を読まずに、続きを進められる実行かを決めるために持つ。
/// 作るのは `WorkflowDefinitionContent::load`、`restore`、`single_session` と、
/// item ごとの定義を加えた値を返す `with_item_definitions`、`with_restored_item_definitions` だけである。
/// 値は変わらない。item ごとの定義が加わるときは、実行木が、自分の持つ定義を新しい値に替える。
/// 読み込みで作った内容と、item ごとの定義の段は、値の間で共有する。
/// 新しい値を作っても、実行木を複製しても、定義と schema は複製されない。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedWorkflowDefinition {
    loaded: Arc<LoadedDefinitions>,
    entry: NodeDefinitionId,
    items: Option<Arc<ItemDefinitionLayer>>,
}

/// 読み込みで作った内容。
#[derive(Debug, PartialEq)]
struct LoadedDefinitions {
    name: String,
    description: String,
    schemas: BTreeMap<String, SchemaDef>,
    nodes: Vec<ResolvedNodeDefinition>,
    /// 開始時に `prompts` のファイルの本文を固定した実行の定義か。
    prompts_fixed: bool,
}

/// Session の定義 `nodes` が `prompts` に書いたファイルのパスの集合を返す。`system` と `user` の両方を含む。
///
/// パスの書き方に合わない指定は含めない。
fn referenced_prompts(nodes: &[ResolvedNodeDefinition]) -> BTreeSet<PromptPath> {
    nodes
        .iter()
        .filter_map(ResolvedNodeDefinition::session)
        .flat_map(|session| session.prompts.specs())
        .filter_map(|(_, path)| PromptPath::new(path).ok())
        .collect()
}

/// Session の定義 `nodes` が `prompts` にファイルを書いているのに、開始時に本文を固定していない（`prompts_fixed` が
/// false）定義を拒否する。
///
/// [`referenced_prompts`] が空でなく、`prompts_fixed` が false のとき、`WorkflowError::Validation`
/// （`prompts are not fixed at start`）で失敗する。ほかは成功する。
fn ensure_prompts_fixed(
    nodes: &[ResolvedNodeDefinition],
    prompts_fixed: bool,
) -> Result<(), WorkflowError> {
    if !prompts_fixed && !referenced_prompts(nodes).is_empty() {
        return Err(WorkflowError::validation("prompts are not fixed at start"));
    }
    Ok(())
}

macro_rules! visit_sequence_targets {
    ($child:expr, $visit:expr) => {{
        let ResolvedSequenceChild {
            next, loop_guard, ..
        } = $child;
        match next {
            ResolvedNext::To(target) => $visit(target)?,
            ResolvedNext::Check { pass, fail, .. } => {
                $visit(pass)?;
                $visit(fail)?;
            }
            ResolvedNext::Match { cases, default, .. } => {
                for (_, target) in cases {
                    $visit(target)?;
                }
                $visit(default)?;
            }
        }
        if let Some(ResolvedLoopGuard { on_exhausted, .. }) = loop_guard {
            $visit(on_exhausted)?;
        }
    }};
}

/// 定義 `nodes` の中に、自分の子でない定義を辺の行き先にする Sequence があれば拒否する。
///
/// 見るのは、Sequence の子の要素の `next` の行き先（決まった行き先、`pass`、`fail`、`cases` の値、`default`）と、
/// `loop_guard` の `on_exhausted` のうち、定義を指すもの（[`ResolvedTarget::Node`]）である。
/// 行き先が指す定義が、その Sequence の children のどの要素の定義でもないとき、`WorkflowError::Validation`
/// （`target <行き先の定義の ID> is not a child of sequence <Sequence の定義の ID>`）で失敗する。ほかは成功する。
/// 行き先が同じ Sequence の子であることを確かめるのは、ここだけである。読み込みと作り直し
/// （`ResolvedWorkflowDefinition::restore`）が、全部の定義をここに通す。
/// item ごとの定義は、ここを通った定義の写しで、children と行き先を、同じ item のために作った定義に
/// そろえて置き換えるので、通さない。
fn ensure_targets_in_children(nodes: &[ResolvedNodeDefinition]) -> Result<(), WorkflowError> {
    for node in nodes {
        let Some(sequence) = node.sequence() else {
            continue;
        };
        let children: BTreeSet<_> = sequence.children.iter().map(|c| &c.node).collect();
        let check = |target: &ResolvedTarget| {
            let ResolvedTarget::Node(id) = target else {
                return Ok(());
            };
            if !children.contains(id) {
                return Err(WorkflowError::validation(format!(
                    "target {id} is not a child of sequence {}",
                    node.id
                )));
            }
            Ok(())
        };
        for child in &sequence.children {
            visit_sequence_targets!(child, check);
        }
    }
    Ok(())
}

/// 定義 `nodes` の中に、Session でない定義を指すのに、会話を引き継ぐ範囲を持つ Sequence の子の要素があれば
/// 拒否する。
///
/// 見るのは、扱い（[`ResolvedSequenceChild::placement`]）の `lifetime` が `Transient` でない Sequence の子の
/// 要素である。その要素が指す定義が `nodes` の Session の定義でないとき、`WorkflowError::Validation`
/// （`conversation lifetime on a child that is not a session: <要素が指す定義の ID>`）で失敗する。ほかは成功する。
/// 会話を持つのは Session だけである。Command、Sequence、Fanout の呼び出しは、会話を引き継ぐ範囲を持たない。
/// 範囲を持てる要素が Sequence の子の要素だけであることは、解決済みの定義の型が決めている。Fanout の子の
/// 要素（[`ResolvedFanoutChild`]）は、範囲を持たない。Sequence の子の要素が Session を指すことを、ここで
/// 確かめる。確かめるのは、ここだけである。読み込みと作り直し（`ResolvedWorkflowDefinition::restore`）が、
/// 全部の定義をここに通す。
/// item ごとの定義は、ここを通った定義の写しで、種類も要素の扱いも変えないので、通さない。
fn ensure_lifetimes_on_sessions(nodes: &[ResolvedNodeDefinition]) -> Result<(), WorkflowError> {
    let sessions: BTreeSet<_> = nodes
        .iter()
        .filter(|n| n.session().is_some())
        .map(|n| &n.id)
        .collect();
    for child in nodes
        .iter()
        .filter_map(ResolvedNodeDefinition::sequence)
        .flat_map(|seq| &seq.children)
    {
        if child.placement.lifetime.reuses_conversation() && !sessions.contains(&child.node) {
            return Err(WorkflowError::validation(format!(
                "conversation lifetime on a child that is not a session: {}",
                child.node
            )));
        }
    }
    Ok(())
}

/// Fanout の実行 1 回が加えた item ごとの定義の段。前の段を共有して指す。
#[derive(Debug, PartialEq)]
struct ItemDefinitionLayer {
    definitions: Vec<ResolvedNodeDefinition>,
    previous: Option<Arc<ItemDefinitionLayer>>,
}

impl WorkflowDefinitionContent {
    /// 名前で書いた workflow 定義を読み込む。
    ///
    /// Node の定義ごとに `new_id` で ID を振り、名前の参照をすべて ID に解決する。
    /// 表示名は、定義に付いている名前である。1 つの Node の宣言は、置き場所がいくつあっても、1 つの定義になる。
    /// 複数の Sequence と Fanout の子の要素が、同じ定義の ID を指す。
    /// - children の要素の Node と、辺の行き先（`next`、`pass`、`fail`、`cases` の値、`default`、
    ///   `loop_guard` の `on_exhausted`）の Node は、定義の ID にする。`exit` は `ResolvedTarget::Exit` にする。
    /// - `check` と `match` の参照は、その子の Node の Artifact からの field path にする。
    /// - `inputs` の供給元は、先頭の名前で分ける。`request` は request、`item` は Fanout の item、
    ///   親の Node が宣言した input の名前は親のパラメータ、それ以外は同じ Sequence の Node の Artifact である。
    /// - `each` の参照は、Fanout 自身の input のパラメータ参照にする。
    /// - Session と Command の `artifact` は、解決済みの種類（`ResolvedNodeKind`）の同じ variant に写す。
    /// - 要素の `approval` と `isolated` は、解決済みの同じ要素の指定（[`PlacementOptions`]）に、そのまま写す。
    ///   Sequence の子の要素では [`ResolvedSequenceChild::placement`] の `options`、Fanout の子の要素では
    ///   [`ResolvedFanoutChild::options`] である。Node の定義には写さない。
    /// - Sequence の子の要素の `lifetime` は、解決済みの同じ要素の扱い（[`ResolvedSequenceChild::placement`]）に
    ///   写す。書いていない要素は `Transient` にする。Session でない Node を指す要素に書いた `lifetime` は
    ///   写さず、その要素は `Transient` にする。その誤りは、定義の検査（`validate_all`）が報告する。
    ///
    /// `main` から届かない Node の宣言も、届く Node と同じく定義にする。進行は、届かない定義を始めない。
    /// 検査を通っていない定義を渡して、解決できない参照が残っていたら失敗する。
    /// 作った定義は、作り直しと同じ検査（`ResolvedWorkflowDefinition::restore`）に通す。同じ Sequence の子でない
    /// 行き先が残っていたときも、そこで失敗する。
    /// 作る定義は、開始時に `prompts` のファイルの本文を固定した実行の定義である（`prompts_fixed` が true）。
    /// 本文は、実行木を始める `ExecutionTree::start` が固定する。
    pub fn load(
        &self,
        new_id: &mut dyn FnMut() -> NodeDefinitionId,
    ) -> Result<ResolvedWorkflowDefinition, WorkflowError> {
        use super::{Next, NodeKind, Target, ValueRef};

        let mut ids = BTreeMap::new();
        for node in &self.nodes {
            if ids.insert(node.name.as_str(), new_id()).is_some() {
                return Err(WorkflowError::validation(format!(
                    "duplicate node '{}'",
                    node.name
                )));
            }
        }
        let id = |name: &str| {
            ids.get(name)
                .cloned()
                .ok_or_else(|| WorkflowError::validation(format!("unknown node '{name}'")))
        };
        let field = |r: &ValueRef| {
            r.field_path().ok_or_else(|| {
                WorkflowError::validation(format!("invalid reference '{}'", r.raw()))
            })
        };
        let sessions: BTreeSet<_> = self
            .nodes
            .iter()
            .filter(|n| n.is_session())
            .map(|n| n.name.as_str())
            .collect();
        let mut nodes = Vec::new();
        for node in &self.nodes {
            let inputs = |entries: &[(String, ValueRef)]| {
                entries
                    .iter()
                    .map(|(name, source)| {
                        let field_path = field(source)?;
                        let resolved = match source.root() {
                            "request" => ResolvedInputSource::Request { field_path },
                            "item" => ResolvedInputSource::Item { field_path },
                            parameter if node.input.iter().any(|p| p.name == parameter) => {
                                ResolvedInputSource::ParentParameter {
                                    parameter: parameter.into(),
                                    field_path,
                                }
                            }
                            name => ResolvedInputSource::NodeArtifact {
                                node: id(name)?,
                                field_path,
                            },
                        };
                        Ok((name.clone(), resolved))
                    })
                    .collect::<Result<Vec<_>, WorkflowError>>()
            };
            let kind = match &node.kind {
                NodeKind::Command { spec, artifact } => ResolvedNodeKind::Command {
                    spec: spec.clone(),
                    artifact: artifact.clone(),
                },
                NodeKind::Session { spec, artifact } => ResolvedNodeKind::Session {
                    spec: spec.clone(),
                    artifact: artifact.clone(),
                },
                NodeKind::Fanout(spec) => ResolvedNodeKind::Fanout(ResolvedFanoutSpec {
                    children: spec
                        .children
                        .iter()
                        .map(|child| {
                            Ok(ResolvedFanoutChild {
                                options: PlacementOptions {
                                    approval: child.approval,
                                    isolated: child.isolated,
                                },
                                node: id(&child.name)?,
                                name: child.name.clone(),
                                inputs: inputs(&child.inputs)?,
                                each: child
                                    .each
                                    .as_ref()
                                    .map(|r| InputParameterRef::new(r.raw()))
                                    .transpose()
                                    .map_err(WorkflowError::validation)?,
                            })
                        })
                        .collect::<Result<_, WorkflowError>>()?,
                }),
                NodeKind::Sequence(spec) => ResolvedNodeKind::Sequence(ResolvedSequenceSpec {
                    children: spec
                        .children
                        .iter()
                        .map(|child| {
                            let target = |t: &Target| {
                                Ok::<_, WorkflowError>(match t {
                                    Target::Exit => ResolvedTarget::Exit,
                                    Target::Node(name) => ResolvedTarget::Node(id(name)?),
                                })
                            };
                            let next = match &child.next {
                                Next::To(t) => ResolvedNext::To(target(t)?),
                                Next::Check { check, pass, fail } => ResolvedNext::Check {
                                    field: field(check)?,
                                    pass: target(pass)?,
                                    fail: target(fail)?,
                                },
                                Next::Match { on, cases, default } => ResolvedNext::Match {
                                    field: field(on)?,
                                    cases: cases
                                        .iter()
                                        .map(|(k, v)| Ok((k.clone(), target(v)?)))
                                        .collect::<Result<_, WorkflowError>>()?,
                                    default: target(default)?,
                                },
                            };
                            Ok(ResolvedSequenceChild {
                                placement: CallPlacement {
                                    options: PlacementOptions {
                                        approval: child.approval,
                                        isolated: child.isolated,
                                    },
                                    lifetime: child
                                        .lifetime
                                        .filter(|_| sessions.contains(child.name.as_str()))
                                        .unwrap_or_default(),
                                },
                                node: id(&child.name)?,
                                name: child.name.clone(),
                                inputs: inputs(&child.inputs)?,
                                next,
                                loop_guard: child
                                    .loop_guard
                                    .as_ref()
                                    .map(|guard| {
                                        Ok::<_, WorkflowError>(ResolvedLoopGuard {
                                            max_iterations: guard.max_iterations,
                                            on_exhausted: target(&guard.on_exhausted)?,
                                        })
                                    })
                                    .transpose()?,
                            })
                        })
                        .collect::<Result<_, WorkflowError>>()?,
                }),
            };
            nodes.push(ResolvedNodeDefinition {
                id: id(&node.name)?,
                name: node.name.clone(),
                kind,
                source: None,
                input: node.input.clone(),
            });
        }
        ResolvedWorkflowDefinition::restore(
            self.name.clone(),
            self.description.clone(),
            self.schemas.clone(),
            nodes,
            id(&self.entry)?,
            true,
        )
    }
}

impl ResolvedWorkflowDefinition {
    /// 記録した内容から workflow 定義を作り直す。
    ///
    /// ID が重複するとき、`entry`、定義どうしの参照、`source` が指す定義が無いときは失敗する。
    /// `source` をたどった先が、`source` を持たない定義で終わらないときも失敗する。
    /// Sequence の辺の行き先が、その Sequence の子でない定義を指すときも失敗する
    /// （[`ensure_targets_in_children`]）。
    /// Session でない定義を指す Sequence の子の要素が、会話を引き継ぐ範囲を持つときも失敗する
    /// （[`ensure_lifetimes_on_sessions`]）。Sequence を持つ workflow 定義は、ここを通って作られる。
    /// そのため、会話を持たない Node の呼び出しが範囲を持つ workflow 定義は存在しない。
    ///
    /// `prompts_fixed` は、記録が、開始時に `prompts` のファイルの本文を固定した実行のものかである。
    /// 本文を固定せずに始めた実行の記録は、この値を持たない。その記録からは false を渡す。
    /// `prompts_fixed` が false で、Session の定義が `prompts` にファイルを書いているときも失敗する
    /// （[`ensure_prompts_fixed`]）。本文を固定せずに始めた実行の、ファイルを書いた定義は、この失敗で作り直せない。
    /// ファイルを書いていない定義は、作り直せる。
    pub fn restore(
        name: String,
        description: String,
        schemas: BTreeMap<String, SchemaDef>,
        nodes: Vec<ResolvedNodeDefinition>,
        entry: NodeDefinitionId,
        prompts_fixed: bool,
    ) -> Result<Self, WorkflowError> {
        let mut index = BTreeMap::new();
        for node in &nodes {
            if index.insert(&node.id, node).is_some() {
                return Err(WorkflowError::validation(format!(
                    "duplicate definition {}",
                    node.id
                )));
            }
        }
        let check = |id: &NodeDefinitionId| {
            if index.contains_key(id) {
                Ok(())
            } else {
                Err(WorkflowError::validation(format!(
                    "unknown definition {id}"
                )))
            }
        };
        check(&entry)?;
        for node in &nodes {
            let mut copy = node.clone();
            copy.visit_ids(|id, _| check(id))?;
            let mut seen = std::collections::HashSet::new();
            let mut current = node;
            while let Some(source) = &current.source {
                check(source)?;
                if !seen.insert(source) {
                    return Err(WorkflowError::validation("cyclic definition source"));
                }
                current = index[source];
            }
        }
        ensure_targets_in_children(&nodes)?;
        ensure_lifetimes_on_sessions(&nodes)?;
        ensure_prompts_fixed(&nodes, prompts_fixed)?;
        Ok(Self {
            loaded: Arc::new(LoadedDefinitions {
                name,
                description,
                schemas,
                nodes,
                prompts_fixed,
            }),
            entry,
            items: None,
        })
    }

    /// Session の定義が使う provider を、どれも起動できることを確かめる。
    ///
    /// 起動できない provider があれば、その provider と Session の表示名を示して失敗する。
    /// 確かめるのは、読み込みで作った Session の定義の全部である。`main` から届かない Session の定義も、
    /// 届く定義と同じに確かめる。届かない宣言が届く宣言と違うのは、実行されないことだけだからである。
    pub fn ensure_providers_available(
        &self,
        is_available: &dyn Fn(ProviderKind) -> bool,
    ) -> Result<(), WorkflowError> {
        for node in &self.loaded.nodes {
            if let Some(session) = node.session() {
                if !is_available(session.provider) {
                    return Err(WorkflowError::validation(format!(
                        "provider {} is unavailable for node '{}'",
                        session.provider.display_name(),
                        node.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// 単独の Session の実行木が従う定義を作る。Node は `id` を持つ Session 1 つである。
    /// Session は `prompts` にファイルを持たない。固定する本文は無く、`prompts_fixed` は true である。
    pub fn single_session(id: NodeDefinitionId, provider: ProviderKind) -> Self {
        let name = "session".to_string();
        let node = ResolvedNodeDefinition {
            id: id.clone(),
            name: name.clone(),
            source: None,
            kind: ResolvedNodeKind::Session {
                spec: SessionSpec {
                    provider,
                    model: None,
                    permission: None,
                    prompts: Default::default(),
                },
                artifact: None,
            },
            input: Vec::new(),
        };
        Self {
            loaded: Arc::new(LoadedDefinitions {
                name,
                description: String::new(),
                schemas: BTreeMap::new(),
                nodes: vec![node],
                prompts_fixed: true,
            }),
            entry: id,
            items: None,
        }
    }

    pub fn name(&self) -> &str {
        &self.loaded.name
    }

    pub fn description(&self) -> &str {
        &self.loaded.description
    }

    pub fn schemas(&self) -> &BTreeMap<String, SchemaDef> {
        &self.loaded.schemas
    }

    /// 開始時に `prompts` のファイルの本文を固定した実行の定義かを返す。記録に使う。
    pub fn prompts_fixed(&self) -> bool {
        self.loaded.prompts_fixed
    }

    /// 読み込みで作った Session の定義が `prompts` に書いたファイルのパスの集合を返す。
    /// `system` と `user` の両方を含む。
    ///
    /// パスの書き方に合わない指定は含めない。item ごとの定義は、元にした定義と同じパスを持つので、
    /// 集合は変わらない。
    pub fn referenced_prompts(&self) -> BTreeSet<PromptPath> {
        referenced_prompts(&self.loaded.nodes)
    }

    /// Node の定義を、作られた順に返す。item ごとの定義を含む。
    pub fn nodes(&self) -> Vec<&ResolvedNodeDefinition> {
        let mut layers = Vec::new();
        let mut layer = self.items.as_deref();
        while let Some(current) = layer {
            layers.push(current);
            layer = current.previous.as_deref();
        }
        self.loaded
            .nodes
            .iter()
            .chain(
                layers
                    .into_iter()
                    .rev()
                    .flat_map(|layer| &layer.definitions),
            )
            .collect()
    }

    /// 実行を始める Node の定義の ID。
    pub fn entry(&self) -> &NodeDefinitionId {
        &self.entry
    }

    /// 同じ Node の定義を持ち、実行を始める Node だけを `entry` に替えた定義を返す。
    ///
    /// Node の定義は共有するので、複製しない。`entry` の定義が無いときは失敗する。
    pub fn with_entry(&self, entry: &NodeDefinitionId) -> Result<Self, WorkflowError> {
        let definition = Self {
            entry: entry.clone(),
            ..self.clone()
        };
        definition.entry_node().ok_or_else(|| {
            WorkflowError::validation(format!("unknown entry definition {entry}"))
        })?;
        Ok(definition)
    }

    /// 提出された contract が、定義が宣言した Artifact の contract と一致するかを決める。
    ///
    /// 合わないときは `WorkflowError::Validation` で失敗する。`<名前>` は定義の表示名である。
    /// - contract が空: 「contract must not be empty」
    /// - 定義が Artifact の contract を宣言していない:
    ///   「node '<名前>' does not declare an Artifact contract」
    /// - 宣言と違う: 「contract mismatch: node '<名前>' expects '<宣言>', got '<contract>'」
    pub fn check_artifact_contract(
        &self,
        definition: &NodeDefinitionId,
        contract: &str,
    ) -> Result<(), WorkflowError> {
        if contract.trim().is_empty() {
            return Err(WorkflowError::validation("contract must not be empty"));
        }
        let node = self
            .node(definition)
            .ok_or_else(|| WorkflowError::validation(format!("unknown definition {definition}")))?;
        let name = &node.name;
        match node.artifact() {
            Some(expected) if expected == contract => Ok(()),
            Some(expected) => Err(WorkflowError::validation(format!(
                "contract mismatch: node '{name}' expects '{expected}', got '{contract}'"
            ))),
            None => Err(WorkflowError::validation(format!(
                "node '{name}' does not declare an Artifact contract"
            ))),
        }
    }

    /// ID で Node の定義を引く。item ごとの定義も引ける。
    pub fn node(&self, id: &NodeDefinitionId) -> Option<&ResolvedNodeDefinition> {
        let mut layer = self.items.as_deref();
        while let Some(current) = layer {
            if let Some(node) = current.definitions.iter().find(|node| &node.id == id) {
                return Some(node);
            }
            layer = current.previous.as_deref();
        }
        self.loaded.nodes.iter().find(|node| &node.id == id)
    }

    /// 実行を始める Node の定義。
    pub fn entry_node(&self) -> Option<&ResolvedNodeDefinition> {
        self.node(&self.entry)
    }

    /// その表示名を持つ定義の ID を、作られた順に返す。
    ///
    /// `each` を書いた子を持つ Fanout が再び実行されると、同じ表示名の定義が増える。
    pub fn ids_by_display_name(&self, display_name: &str) -> Vec<NodeDefinitionId> {
        self.nodes()
            .into_iter()
            .filter(|n| n.name == display_name)
            .map(|n| n.id.clone())
            .collect()
    }

    /// Fanout の実行 1 回のために、item ごとの定義を作って加えた定義を返す。
    ///
    /// `item_counts` は、Fanout の children の順に並べた、子ごとの item の数である。`each` を書いた子は
    /// その回の配列の要素の数、`each` を書かない子は None を渡す。children と数が合わないとき、
    /// `each` の有無と合わないときは失敗する。
    /// 定義を作る対象は、`each` を書いた子が指す定義と、その下にある定義の全部である。
    /// Sequence の children と辺の行き先、入れ子の Fanout とその children を含む。
    /// `each` を書かない子の定義は作らず、読み込みで作った定義をそのまま使う。
    /// 定義は、`each` を書いた子ごと、item ごとに作る。`each` を書いた 2 つの子が、下に同じ定義
    /// （両方の子の下に置いた Node）を持つときは、子ごとに別の定義を作る。
    /// 1 つの子の下で、同じ定義が複数の Sequence と Fanout の子であるときは、item ごとに定義を 1 つだけ作る。
    /// その定義を、item ごとに作った複数の親の要素が指す。
    /// item ごとの定義は、新しい ID と、表示名 `<元の定義の表示名>#<item の位置>` と、
    /// 元にした定義を指す `source` を持つ。
    /// item ごとの定義の中の参照は、同じ子の同じ item のために作った定義の ID を指す。
    /// 返すのは、加えた後の定義と、作った定義の記録である。この値は変わらない。
    pub fn with_item_definitions(
        &self,
        fanout: &NodeDefinitionId,
        item_counts: &[Option<usize>],
        new_id: &mut dyn FnMut() -> NodeDefinitionId,
    ) -> Result<(Self, Vec<ItemDefinitionRecord>), WorkflowError> {
        let spec = self
            .node(fanout)
            .and_then(ResolvedNodeDefinition::fanout)
            .ok_or_else(|| WorkflowError::validation("expected fanout definition"))?;
        if spec.children.len() != item_counts.len()
            || spec
                .children
                .iter()
                .zip(item_counts)
                .any(|(child, count)| child.each.is_some() != count.is_some())
        {
            return Err(WorkflowError::validation("inconsistent fanout item counts"));
        }
        let mut records = Vec::new();
        for (child_index, (child, count)) in spec.children.iter().zip(item_counts).enumerate() {
            let Some(item_count) = *count else { continue };
            let mut sources = Vec::new();
            let mut seen = BTreeSet::new();
            let mut pending = vec![child.node.clone()];
            while let Some(id) = pending.pop() {
                if !seen.insert(id.clone()) {
                    continue;
                }
                let mut copy = self
                    .node(&id)
                    .ok_or_else(|| WorkflowError::validation(format!("unknown definition {id}")))?
                    .clone();
                copy.visit_ids(|target, owned| {
                    if owned {
                        pending.push(target.clone());
                    }
                    Ok(())
                })?;
                sources.push(id);
            }

            for item_index in 0..item_count {
                for source in &sources {
                    records.push(ItemDefinitionRecord {
                        id: new_id(),
                        source: source.clone(),
                        child_index,
                        item_index,
                    });
                }
            }
        }
        Ok((self.with_restored_item_definitions(&records)?, records))
    }

    /// 記録から item ごとの定義を作り直して加えた定義を返す。事実の再生で使う。
    ///
    /// 作り直した定義は、`with_item_definitions` が作ったものと同じである。
    /// 記録が指す元の定義が無いときは失敗する。作った定義の ID が重なるとき、子の位置と item の位置と
    /// 元の定義の組が重なるときは、`duplicate item definition` で失敗する。
    /// 作った定義は、元の定義と同じ種類で、要素の指定（[`PlacementOptions`]）と会話を引き継ぐ範囲も同じである。
    /// この値は変わらない。
    pub fn with_restored_item_definitions(
        &self,
        records: &[ItemDefinitionRecord],
    ) -> Result<Self, WorkflowError> {
        if records.is_empty() {
            return Ok(self.clone());
        }
        let mut ids = std::collections::HashSet::new();
        let mut by_source = BTreeMap::new();
        for record in records {
            if self.node(&record.id).is_some()
                || !ids.insert(&record.id)
                || by_source
                    .insert(
                        (record.child_index, record.item_index, &record.source),
                        &record.id,
                    )
                    .is_some()
            {
                return Err(WorkflowError::validation("duplicate item definition"));
            }
        }
        let mut definitions = Vec::new();
        for record in records {
            let mut node = self
                .node(&record.source)
                .ok_or_else(|| {
                    WorkflowError::validation(format!("unknown definition {}", record.source))
                })?
                .clone();
            node.name = format!("{}#{}", node.name, record.item_index);
            node.source = Some(record.source.clone());
            node.id = record.id.clone();
            node.visit_ids(|id, owned| {
                if let Some(new) = by_source.get(&(record.child_index, record.item_index, &*id)) {
                    *id = (*new).clone();
                } else if owned {
                    return Err(WorkflowError::validation(format!(
                        "missing item definition for {id}"
                    )));
                }
                Ok(())
            })?;
            definitions.push(node);
        }
        Ok(Self {
            items: Some(Arc::new(ItemDefinitionLayer {
                definitions,
                previous: self.items.clone(),
            })),
            ..self.clone()
        })
    }
}

/// Fanout の実行 1 回が、`each` を書いた子の item 1 つのために作った定義の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDefinitionRecord {
    /// 作った定義の ID。
    pub id: NodeDefinitionId,
    /// 元にした定義の ID。入れ子の Fanout では、外側の Fanout が作った定義を指す。
    pub source: NodeDefinitionId,
    /// この定義を作る元になった、Fanout の children の中の子の位置。0 から始まる。
    pub child_index: usize,
    /// item の位置。0 から始まる。
    pub item_index: usize,
}

/// ID を持つ Node の定義。
///
/// 実行に使う。実行木・事実・配線はこの定義を ID で指し、名前で書いた `NodeDefinition` を指さない。
/// 1 つの定義を、複数の Sequence と Fanout の子の要素が指せる。定義が持つのは、置き場所によらない内容
/// （表示名、種類ごとの設定、`input`）だけである。承認を待つか、新しい worktree で動くか、会話を引き継ぐ範囲は、
/// 定義を指す要素が持つ（[`CallPlacement`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedNodeDefinition {
    pub id: NodeDefinitionId,
    /// 表示名。workflow 定義に付いている名前か、item ごとの定義の `<名前>#<item の位置>`。
    /// 定義を識別するのは `id` であり、表示名は同じものが複数あり得る。
    pub name: String,
    /// item ごとの定義なら、元にした定義の ID。読み込みで作った定義では None。
    /// 入れ子の Fanout では、外側の Fanout が作った定義を指す。
    pub source: Option<NodeDefinitionId>,
    pub kind: ResolvedNodeKind,
    pub input: Vec<InputParam>,
}

impl ResolvedNodeDefinition {
    fn visit_ids(
        &mut self,
        mut visit: impl FnMut(&mut NodeDefinitionId, bool) -> Result<(), WorkflowError>,
    ) -> Result<(), WorkflowError> {
        fn visit_inputs(
            inputs: &mut [(String, ResolvedInputSource)],
            visit: &mut impl FnMut(&mut NodeDefinitionId, bool) -> Result<(), WorkflowError>,
        ) -> Result<(), WorkflowError> {
            for (_, source) in inputs {
                if let ResolvedInputSource::NodeArtifact { node, .. } = source {
                    visit(node, false)?;
                }
            }
            Ok(())
        }
        fn visit_target(
            target: &mut ResolvedTarget,
            visit: &mut impl FnMut(&mut NodeDefinitionId, bool) -> Result<(), WorkflowError>,
        ) -> Result<(), WorkflowError> {
            match target {
                ResolvedTarget::Node(id) => visit(id, true),
                ResolvedTarget::Exit => Ok(()),
            }
        }
        match &mut self.kind {
            ResolvedNodeKind::Sequence(spec) => {
                for child in &mut spec.children {
                    visit(&mut child.node, true)?;
                    visit_inputs(&mut child.inputs, &mut visit)?;
                    visit_sequence_targets!(child, |target| visit_target(target, &mut visit));
                }
            }
            ResolvedNodeKind::Fanout(spec) => {
                for child in &mut spec.children {
                    visit(&mut child.node, true)?;
                    visit_inputs(&mut child.inputs, &mut visit)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// この定義が宣言した Artifact の Contract 名を返す。
    ///
    /// 宣言できるのは Session と Command だけである。Sequence と Fanout は None を返す。
    pub fn artifact(&self) -> Option<&str> {
        match &self.kind {
            ResolvedNodeKind::Command { artifact, .. }
            | ResolvedNodeKind::Session { artifact, .. } => artifact.as_deref(),
            ResolvedNodeKind::Sequence(_) | ResolvedNodeKind::Fanout(_) => None,
        }
    }

    pub fn kind_name(&self) -> NodeKindName {
        match self.kind {
            ResolvedNodeKind::Session { .. } => NodeKindName::Session,
            ResolvedNodeKind::Command { .. } => NodeKindName::Command,
            ResolvedNodeKind::Sequence(_) => NodeKindName::Sequence,
            ResolvedNodeKind::Fanout(_) => NodeKindName::Fanout,
        }
    }

    /// この定義（Sequence か Fanout）の下で始める、定義 `child` の呼び出しの、置き場所が決める扱いを返す。
    ///
    /// `slot` は、Fanout の子の呼び出しの座標である。
    /// - Sequence: `child` の ID を指す子の要素（[`ResolvedSequenceSpec::child`]）の扱い
    ///   （[`ResolvedSequenceChild::placement`]）を返す。`slot` は見ない。
    /// - Fanout: children の `slot` の子の位置の要素が `child` の置き場所のときに、その要素の指定
    ///   （[`ResolvedFanoutChild::options`]）と、`lifetime` の `Transient` を組にして返す。Fanout の子の呼び出しは、
    ///   会話を引き継がない。要素が `child` の置き場所であるのは、要素が指す定義が、`child` か、`child` の
    ///   元にした定義（`child` の `source`）のときである。`each` を書いた子の呼び出しは、item ごとの定義を持ち、
    ///   その `source` が、要素が指す定義である。
    ///
    /// Session と Command の定義、`child` を指す要素が無い Sequence、`slot` が無いか children に無い位置を指す
    /// Fanout、`slot` の位置の要素が `child` の置き場所でない Fanout は None を返す。
    /// 子の位置と定義が食い違う呼び出しに、別の子の要素の扱いを返すことは無い。
    /// 要素が持つ値は、変えずに返す。
    pub fn child_placement(
        &self,
        child: &ResolvedNodeDefinition,
        slot: Option<super::FanoutSlot>,
    ) -> Option<CallPlacement> {
        if let Some(seq) = self.sequence() {
            return seq.child(&child.id).map(|c| c.placement);
        }
        let entry = self.fanout()?.children.get(slot?.child_index)?;
        (entry.node == child.id || child.source.as_ref() == Some(&entry.node)).then_some(
            CallPlacement {
                options: entry.options,
                ..Default::default()
            },
        )
    }

    /// 合成子か。規則は `NodeKindName::is_composite_kind` にある。
    pub fn is_composite(&self) -> bool {
        self.kind_name().is_composite_kind()
    }

    pub fn is_session(&self) -> bool {
        matches!(self.kind, ResolvedNodeKind::Session { .. })
    }

    /// 動かす回数が実行のたびに決まる子を持つ Fanout か。`each` を書いた子が 1 つでもあれば真である。
    pub fn is_dynamic_fanout(&self) -> bool {
        self.fanout()
            .is_some_and(|fanout| fanout.children.iter().any(|child| child.each.is_some()))
    }

    pub fn command_spec(&self) -> Option<&CommandSpec> {
        match &self.kind {
            ResolvedNodeKind::Command { spec, .. } => Some(spec),
            _ => None,
        }
    }

    pub fn session(&self) -> Option<&SessionSpec> {
        match &self.kind {
            ResolvedNodeKind::Session { spec, .. } => Some(spec),
            _ => None,
        }
    }

    /// 宣言済みの input パラメータ `name`。
    pub fn input_parameter(&self, name: &str) -> Option<&InputParam> {
        self.input.iter().find(|param| param.name == name)
    }

    pub fn fanout(&self) -> Option<&ResolvedFanoutSpec> {
        match &self.kind {
            ResolvedNodeKind::Fanout(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn sequence(&self) -> Option<&ResolvedSequenceSpec> {
        match &self.kind {
            ResolvedNodeKind::Sequence(spec) => Some(spec),
            _ => None,
        }
    }
}

/// 解決済みの Node の種類と、種類ごとの設定。
///
/// Artifact の Contract（`artifact`）を宣言できるのは、Session と Command だけである。
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedNodeKind {
    Command {
        spec: CommandSpec,
        /// stdout を読む Artifact の Contract 名。
        artifact: Option<String>,
    },
    Session {
        spec: SessionSpec,
        /// Submit に添付する Artifact の Contract 名。
        artifact: Option<String>,
    },
    Fanout(ResolvedFanoutSpec),
    Sequence(ResolvedSequenceSpec),
}

/// Fanout の定義。children は ID で定義を指す。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedFanoutSpec {
    pub children: Vec<ResolvedFanoutChild>,
}

impl ResolvedFanoutSpec {
    /// この Fanout の Artifact のキーの規則。
    pub fn artifact_keys(&self) -> FanoutArtifactKeys<'_> {
        FanoutArtifactKeys::new(
            self.children
                .iter()
                .map(|child| (child.name.as_str(), child.each.is_some())),
        )
    }

    /// 座標 `slot` の子がその回に受け取る要素を、Fanout 自身の input の値 `parameters` から返す。
    ///
    /// 要素は、その子の `each` の指す input の値（field path があれば、その先の値）の配列の、
    /// `slot` の要素の番号の位置の値である。`each` を書かない子の座標、children に無い位置の座標、
    /// 指す値が無いか配列でないとき、範囲の外の番号は None である。
    pub fn item<'a>(
        &self,
        slot: super::FanoutSlot,
        parameters: &'a [(String, super::WorkflowValue)],
    ) -> Option<&'a super::WorkflowValue> {
        self.children
            .get(slot.child_index)?
            .each
            .as_ref()?
            .array(parameters)?
            .get(slot.item_index?)
    }
}

/// Fanout の子の要素。Node の定義の置き場所である。
///
/// 複数の要素が、同じ定義を指せる。1 つの Fanout の children の中では、同じ定義を指す要素は 1 つである。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedFanoutChild {
    /// この子が指す Node の定義。
    pub node: NodeDefinitionId,
    /// 定義に書いた子の名前。Fanout の Artifact のキーになる。item ごとの定義でも、item の位置を含まない。
    pub name: String,
    /// `<パラメータ名>` と供給元の組。書かれた順である。
    pub inputs: Vec<(String, ResolvedInputSource)>,
    /// 要素ごとに動かす配列。Fanout 自身の input か、その field を指す。
    /// 書いた子は配列の要素の数だけ動き、書かない子は 1 回動く。
    pub each: Option<InputParameterRef>,
    /// この要素に書いた、承認と隔離の指定。Fanout の子の要素は、会話を引き継ぐ範囲を持たない。
    pub options: PlacementOptions,
}

/// 子の要素に書く、承認と隔離の指定。置く Node の種類によらない。
///
/// Sequence の子の要素と Fanout の子の要素の、どちらにも書ける。[`Default`] の値は、どちらも書いていない
/// 要素の値（承認を待たず、新しい worktree を作らない）である。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlacementOptions {
    /// 本来の完了条件を満たした後に、人の承認を待つか。
    pub approval: bool,
    /// その呼び出しのために作る新しい worktree で動くか。新しい worktree は、親の実行の worktree の HEAD から
    /// 作る。
    pub isolated: bool,
}

/// 呼び出しの置き場所が決める、呼び出しの扱い。
///
/// 置き場所は、Node の定義を指す Sequence か Fanout の子の要素である。同じ定義の呼び出しでも、置き場所が
/// 違えば、扱いが違う。
/// 要素を持たない呼び出しの扱いは、[`Default`] の値（承認を待たず、新しい worktree を作らず、会話を
/// 引き継がない）である。実行を始める Node（`main`、単独の Session）の呼び出しが当たる。
/// Sequence の子の要素は、呼び出しの扱いをそのまま持つ（[`ResolvedSequenceChild::placement`]）。Fanout の子の
/// 要素は、承認と隔離の指定だけを持つ（[`ResolvedFanoutChild::options`]）。Fanout の子の呼び出しの `lifetime` は
/// `Transient` である。呼び出しを始めるときは、親の定義から引く
/// （[`ResolvedNodeDefinition::child_placement`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallPlacement {
    /// 要素に書いた、承認と隔離の指定。
    pub options: PlacementOptions,
    /// 前の呼び出しの会話を引き継ぐ範囲。Session でない定義の呼び出しと、Fanout の子の呼び出しは `Transient` で
    /// ある。
    pub lifetime: crate::domain::workflow::SessionLifetime,
}

/// Sequence の定義。常に children の先頭の子から始まる。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSequenceSpec {
    pub children: Vec<ResolvedSequenceChild>,
}

impl ResolvedSequenceSpec {
    /// 最初に動かす子。children の先頭である。
    pub fn first(&self) -> Option<&ResolvedSequenceChild> {
        self.children.first()
    }

    /// 定義の ID から、子を引く。
    pub fn child(&self, node: &NodeDefinitionId) -> Option<&ResolvedSequenceChild> {
        self.children.iter().find(|child| &child.node == node)
    }

    /// 子 `from_child` が完了した後に、この Sequence が進む先を決める。
    ///
    /// `artifact` は、`from_child` の最新の実行の Artifact である。`started` は、この Sequence の 1 回の
    /// 実行の中で、子の定義ごとに、すでに始めた回数である。
    /// 1. `from_child` の `next` が、行き先を決める（[`ResolvedNext::decide`]）。
    /// 2. 行き先が Node で、その子の `loop_guard` が上限に達していれば
    ///    （[`ResolvedLoopGuard::is_exhausted`]）、その子の代わりに `on_exhausted` を行き先にして、
    ///    2 を繰り返す。
    /// 3. 行き先が `exit` なら [`RouteDecision::Completed`]、Node なら [`RouteDecision::TransitionTo`] を返す。
    ///
    /// 行き先の Node は、どれもこの Sequence の子である。workflow 定義を作るときに確かめてある
    /// （`ResolvedWorkflowDefinition::restore`）。
    /// `from_child` が、この Sequence の子でないときは、`WorkflowError::InvalidState`
    /// （`definition <定義の ID> is not a child of the sequence`）で失敗する。
    /// `on_exhausted` を辿って同じ子に戻ったときは、`WorkflowError::Validation`
    /// （`loop_guard on_exhausted chain depth exceeded`）で失敗する。
    pub fn route(
        &self,
        from_child: &NodeDefinitionId,
        artifact: Option<&super::WorkflowValue>,
        started: &std::collections::HashMap<NodeDefinitionId, u32>,
    ) -> Result<RouteDecision, WorkflowError> {
        let Some(child) = self.child(from_child) else {
            return Err(WorkflowError::invalid_state(format!(
                "definition {from_child} is not a child of the sequence"
            )));
        };
        let mut target = child.next.decide(artifact);
        let mut seen = BTreeSet::new();
        while let ResolvedTarget::Node(id) = target {
            let Some(guard) = self
                .child(id)
                .and_then(|c| c.loop_guard.as_ref())
                .filter(|guard| guard.is_exhausted(started.get(id).copied().unwrap_or_default()))
            else {
                return Ok(RouteDecision::TransitionTo(id.clone()));
            };
            if !seen.insert(id) {
                return Err(WorkflowError::validation(
                    "loop_guard on_exhausted chain depth exceeded",
                ));
            }
            target = &guard.on_exhausted;
        }
        Ok(RouteDecision::Completed)
    }
}

/// Sequence の子が完了した後の、Sequence の進み方。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteDecision {
    /// Sequence を終える。その Sequence の Node は、本来の完了条件を満たす。
    Completed,
    /// この定義の Node を始める。同じ Sequence の子である。
    TransitionTo(NodeDefinitionId),
}

/// Sequence の子の要素。Node の定義の置き場所である。
///
/// 複数の要素が、同じ定義を指せる。1 つの Sequence の children の中では、同じ定義を指す要素は 1 つである。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSequenceChild {
    /// この子が指す Node の定義。
    pub node: NodeDefinitionId,
    /// 定義に書いた子の名前。Sequence の Artifact のキーになる。item ごとの定義でも、item の位置を含まない。
    pub name: String,
    /// `<パラメータ名>` と供給元の組。書かれた順である。
    pub inputs: Vec<(String, ResolvedInputSource)>,
    /// この子が完了した後の行き先の決め方。
    pub next: ResolvedNext,
    /// この子を始められる回数の上限。
    pub loop_guard: Option<ResolvedLoopGuard>,
    /// この要素の呼び出しの扱い。Session を指す要素だけが、`Transient` でない `lifetime` を持てる
    /// （`ResolvedWorkflowDefinition::restore` が確かめる）。
    pub placement: CallPlacement,
}

/// 辺の行き先。定義の ID か、Sequence の終わりである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedTarget {
    /// 同じ Sequence の子の定義。子であることは、workflow 定義を作るときに確かめる
    /// （`ResolvedWorkflowDefinition::restore`）。
    Node(NodeDefinitionId),
    /// Sequence を終え、その Sequence の Node を完了させる。
    Exit,
}

/// Sequence の子が完了した後の行き先の決め方。参照は、その子の Node の Artifact からの field path である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedNext {
    /// 決まった行き先へ進む。
    To(ResolvedTarget),
    /// boolean の分岐。`field` の値が true なら `pass`、false か値が無ければ `fail` へ進む。
    Check {
        field: FieldPath,
        pass: ResolvedTarget,
        fail: ResolvedTarget,
    },
    /// enum の分岐。`field` の値に合う case があればその行き先、無いか値が無ければ `default` へ進む。
    Match {
        field: FieldPath,
        cases: BTreeMap<String, ResolvedTarget>,
        default: ResolvedTarget,
    },
}

impl ResolvedNext {
    /// この子の Node の Artifact `artifact` から、行き先を決める。
    ///
    /// - `To`: その行き先。
    /// - `Check`: `field` の値が boolean の true なら `pass`。false のとき、値が無いとき、
    ///   boolean でないとき、Artifact が無いときは `fail`。
    /// - `Match`: `field` の値が文字列で、`cases` にあればその行き先。`cases` に無いとき、値が無いとき、
    ///   文字列でないとき、Artifact が無いときは `default`。
    ///
    /// 行き先を決められずに失敗することは無い。`loop_guard` は、ここでは見ない。
    pub fn decide(&self, artifact: Option<&super::WorkflowValue>) -> &ResolvedTarget {
        let value = |field: &FieldPath| {
            crate::domain::workflow::services::reference::resolve_value_at_path(artifact?, field)
        };
        match self {
            Self::To(target) => target,
            Self::Check { field, pass, fail } => {
                if value(field).and_then(super::WorkflowValue::as_bool) == Some(true) {
                    pass
                } else {
                    fail
                }
            }
            Self::Match {
                field,
                cases,
                default,
            } => value(field)
                .and_then(super::WorkflowValue::as_str)
                .and_then(|key| cases.get(key))
                .unwrap_or(default),
        }
    }
}

/// Sequence の子を始められる回数の上限と、上限に達したときの行き先。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLoopGuard {
    pub max_iterations: std::num::NonZeroU32,
    pub on_exhausted: ResolvedTarget,
}

impl ResolvedLoopGuard {
    /// この子を、もう始められないかを決める。
    ///
    /// `started` は、その Sequence の 1 回の実行の中で、この子をすでに始めた回数である。
    /// `started` が `max_iterations` 以上なら真を返す。真のとき、進行はこの子の代わりに
    /// `on_exhausted` へ進む。
    pub fn is_exhausted(&self, started: u32) -> bool {
        started >= self.max_iterations.get()
    }
}

/// `inputs` の供給元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedInputSource {
    /// 実行の開始時に渡された request。
    Request { field_path: FieldPath },
    /// `each` を書いた Fanout の子の、その回の要素。定義では `item` と書く。
    Item { field_path: FieldPath },
    /// 親の input パラメータ。children エントリの `inputs` では親の合成子の input パラメータである。
    ParentParameter {
        parameter: String,
        field_path: FieldPath,
    },
    /// Node が出した Artifact。children エントリの `inputs` では同じ Sequence の中の Node が
    /// 出した Artifact である。
    NodeArtifact {
        node: NodeDefinitionId,
        field_path: FieldPath,
    },
}

#[cfg(test)]
#[path = "resolved_definition_test.rs"]
mod resolved_definition_tests;
