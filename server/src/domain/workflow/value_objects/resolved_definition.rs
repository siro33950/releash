use std::collections::BTreeMap;
use std::sync::Arc;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::{FanoutArtifactKeys, WorkflowError};

use super::{
    CommandSpec, CompletionRequirement, FieldPath, InputParam, NodeDefinitionId, NodeKindName,
    Predicate, SchemaDef, SessionSpec, WorkflowDefinitionContent, WorktreeMode,
};

/// 実行が従う workflow 定義。
///
/// 利用者が名前で書いた定義（`WorkflowDefinitionContent`）を読み込んで作る。
/// Node の定義はどれも ID を持ち、定義どうしの参照はすべて ID である。
/// 名前で書いた定義は書式と検査に使い、実行にはこちらを使う。実行木・事実・配線が指すのはこちらだけである。
/// `items` のある Fanout が実行されるたびに、item ごとの定義が加わる。
///
/// ID は定義の中で重複せず、`entry` と定義どうしの参照は、必ずこの定義の中の Node を指す。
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
}

/// `items` のある Fanout の実行 1 回が加えた item ごとの定義の段。前の段を共有して指す。
#[derive(Debug, PartialEq)]
struct ItemDefinitionLayer {
    definitions: Vec<ResolvedNodeDefinition>,
    previous: Option<Arc<ItemDefinitionLayer>>,
}

impl WorkflowDefinitionContent {
    /// 名前で書いた workflow 定義を読み込む。
    ///
    /// Node の定義ごとに `new_id` で ID を振り、名前の参照（children、`rules` の行き先、
    /// `inputs` の供給元、`items` の供給元、delegate の child）をすべて ID に解決する。
    /// 表示名は、定義に付いている名前である。
    /// children エントリの辺は、`SequenceSpec::effective_rules` が決めた辺を ID に解決して持たせる。
    /// 検査を通っていない定義を渡して、存在しない名前への参照が残っていたら失敗する。
    pub fn load(
        &self,
        new_id: &mut dyn FnMut() -> NodeDefinitionId,
    ) -> Result<ResolvedWorkflowDefinition, WorkflowError> {
        use super::{ChildEntry, EffectiveRules, InputSourceRef, ItemsSource, NodeKind, Rule};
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
        let rule = |rule: &Rule| -> Result<ResolvedRule, WorkflowError> {
            Ok(match rule {
                Rule::Next(name) => ResolvedRule::Next(id(name)?),
                Rule::LoopGuard {
                    max_iterations,
                    on_exhausted,
                } => ResolvedRule::LoopGuard {
                    max_iterations: *max_iterations,
                    on_exhausted: id(on_exhausted)?,
                },
                Rule::When { on, then, next } => ResolvedRule::When {
                    on: on.clone(),
                    then: id(then)?,
                    next: id(next)?,
                },
                Rule::Switch { on, cases, next } => ResolvedRule::Switch {
                    on: on.clone(),
                    cases: cases
                        .iter()
                        .map(|(k, v)| Ok((k.clone(), id(v)?)))
                        .collect::<Result<_, WorkflowError>>()?,
                    next: next.as_deref().map(id).transpose()?,
                },
            })
        };
        let mut nodes = Vec::new();
        for node in &self.nodes {
            let inputs = |entries: &[(String, InputSourceRef)]| {
                entries
                    .iter()
                    .map(|(name, source)| {
                        let field_path = source.field_path().ok_or_else(|| {
                            WorkflowError::validation(format!(
                                "invalid reference '{}'",
                                source.raw()
                            ))
                        })?;
                        let resolved = match source.root() {
                            "request" => ResolvedInputSource::Request { field_path },
                            "items" => ResolvedInputSource::Item { field_path },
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
            let entry = |child: &ChildEntry, rules| {
                Ok::<_, WorkflowError>(ResolvedChildEntry {
                    node: id(&child.name)?,
                    name: child.name.clone(),
                    inputs: inputs(&child.inputs)?,
                    rules,
                })
            };
            let kind = match &node.kind {
                NodeKind::Command(spec) => ResolvedNodeKind::Command(spec.clone()),
                NodeKind::Session(spec) => ResolvedNodeKind::Session(spec.clone()),
                NodeKind::Sequence(spec) => ResolvedNodeKind::Sequence(ResolvedSequenceSpec {
                    entry: id(spec
                        .entry_child_name()
                        .ok_or_else(|| WorkflowError::validation("sequence has no entry"))?)?,
                    children: spec
                        .children
                        .iter()
                        .map(|child| {
                            entry(
                                child,
                                match spec.effective_rules(&child.name) {
                                    EffectiveRules::Terminal => Vec::new(),
                                    EffectiveRules::AdjacentNext(name) => {
                                        vec![ResolvedRule::Next(id(name)?)]
                                    }
                                    EffectiveRules::Rules(rules) => {
                                        rules.iter().map(rule).collect::<Result<_, _>>()?
                                    }
                                },
                            )
                        })
                        .collect::<Result<_, _>>()?,
                }),
                NodeKind::Fanout(spec) => ResolvedNodeKind::Fanout(ResolvedFanoutSpec {
                    children: spec
                        .children
                        .iter()
                        .map(|child| entry(child, Vec::new()))
                        .collect::<Result<_, _>>()?,
                    items: spec
                        .items
                        .as_ref()
                        .map(|items| {
                            Ok::<_, WorkflowError>(match items {
                                ItemsSource::Literal(values) => {
                                    ResolvedItemsSource::Literal(values.clone())
                                }
                                ItemsSource::ArtifactField { node, field_path } => {
                                    ResolvedItemsSource::ArtifactField {
                                        node: id(node)?,
                                        field_path: field_path.clone(),
                                    }
                                }
                            })
                        })
                        .transpose()?,
                }),
            };
            let delegate = node
                .completion
                .delegate
                .as_ref()
                .map(|spec| {
                    let inputs = inputs(&spec.inputs)?;
                    if inputs
                        .iter()
                        .any(|(_, source)| matches!(source, ResolvedInputSource::Item { .. }))
                    {
                        return Err(WorkflowError::validation("delegate cannot reference items"));
                    }
                    Ok(ResolvedSessionDelegate {
                        child: id(&spec.child)?,
                        inputs,
                        when: spec.when.clone(),
                        max_iterations: spec.max_iterations,
                    })
                })
                .transpose()?;
            nodes.push(ResolvedNodeDefinition {
                id: id(&node.name)?,
                name: node.name.clone(),
                source: None,
                kind,
                artifact: node.artifact.clone(),
                input: node.input.clone(),
                completion: ResolvedNodeCompletion {
                    require: node.completion.require,
                    delegate,
                },
                worktree: node.worktree,
            });
        }
        ResolvedWorkflowDefinition::restore(
            self.name.clone(),
            self.description.clone(),
            self.schemas.clone(),
            nodes,
            id(&self.entry)?,
        )
    }
}

impl ResolvedWorkflowDefinition {
    /// 記録した内容から workflow 定義を作り直す。
    ///
    /// ID が重複するとき、`entry`、定義どうしの参照、`source` が指す定義が無いときは失敗する。
    /// `source` をたどった先が、`source` を持たない定義で終わらないときも失敗する。
    pub fn restore(
        name: String,
        description: String,
        schemas: BTreeMap<String, SchemaDef>,
        nodes: Vec<ResolvedNodeDefinition>,
        entry: NodeDefinitionId,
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
        Ok(Self {
            loaded: Arc::new(LoadedDefinitions {
                name,
                description,
                schemas,
                nodes,
            }),
            entry,
            items: None,
        })
    }

    /// Session の定義が使う provider を、どれも起動できることを確かめる。
    ///
    /// 起動できない provider があれば、その provider と Session の表示名を示して失敗する。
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
    pub fn single_session(id: NodeDefinitionId, provider: ProviderKind) -> Self {
        let name = "session".to_string();
        let node = ResolvedNodeDefinition {
            id: id.clone(),
            name: name.clone(),
            source: None,
            kind: ResolvedNodeKind::Session(SessionSpec {
                provider,
                model: None,
                permission: None,
                lifetime: crate::domain::workflow::SessionLifetime::Transient,
                facets: Default::default(),
            }),
            artifact: None,
            input: Vec::new(),
            completion: ResolvedNodeCompletion {
                require: None,
                delegate: None,
            },
            worktree: None,
        };
        Self {
            loaded: Arc::new(LoadedDefinitions {
                name,
                description: String::new(),
                schemas: BTreeMap::new(),
                nodes: vec![node],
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

    /// 読み込みで作った定義のうち、定義 `id` の元になったものを返す。
    ///
    /// item ごとの定義では、`ResolvedNodeDefinition::source` を、None になるまでたどる。
    /// 読み込みで作った定義では、その定義自身を返す。
    pub fn loaded_node(&self, id: &NodeDefinitionId) -> Option<&ResolvedNodeDefinition> {
        let mut node = self.node(id)?;
        while let Some(source) = &node.source {
            node = self.node(source)?;
        }
        Some(node)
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
        match &node.artifact {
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
    /// `items` のある Fanout が再び実行されると、同じ表示名の定義が増える。
    pub fn ids_by_display_name(&self, display_name: &str) -> Vec<NodeDefinitionId> {
        self.nodes()
            .into_iter()
            .filter(|n| n.name == display_name)
            .map(|n| n.id.clone())
            .collect()
    }

    /// `items` のある Fanout の実行 1 回のために、item ごとの定義を作って加えた定義を返す。
    ///
    /// 対象は、Fanout の children が指す定義と、その下にある定義の全部である。
    /// Sequence の children と `rules` の行き先、入れ子の Fanout とその children、
    /// delegate の child を含む。
    /// item ごとの定義は、新しい ID と、表示名 `<元の定義の表示名>#<item の位置>` と、
    /// 元にした定義を指す `source` を持つ。
    /// item ごとの定義の中の参照は、同じ item のために作った定義の ID を指す。
    /// 返すのは、加えた後の定義と、作った定義の記録である。この値は変わらない。
    pub fn with_item_definitions(
        &self,
        fanout: &NodeDefinitionId,
        item_count: usize,
        new_id: &mut dyn FnMut() -> NodeDefinitionId,
    ) -> Result<(Self, Vec<ItemDefinitionRecord>), WorkflowError> {
        let spec = self
            .node(fanout)
            .and_then(ResolvedNodeDefinition::fanout)
            .ok_or_else(|| WorkflowError::validation("expected fanout definition"))?;
        let mut sources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut pending = spec
            .children
            .iter()
            .rev()
            .map(|child| child.node.clone())
            .collect::<Vec<_>>();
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
        let mut records = Vec::new();
        for item_index in 0..item_count {
            for source in &sources {
                records.push(ItemDefinitionRecord {
                    id: new_id(),
                    source: source.clone(),
                    item_index,
                });
            }
        }
        Ok((self.with_restored_item_definitions(&records)?, records))
    }

    /// 記録から item ごとの定義を作り直して加えた定義を返す。事実の再生で使う。
    ///
    /// 作り直した定義は、`with_item_definitions` が作ったものと同じである。
    /// 記録が指す元の定義が無いときは失敗する。この値は変わらない。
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
                    .insert((record.item_index, record.source.clone()), &record.id)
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
                if let Some(new) = by_source.get(&(record.item_index, id.clone())) {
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

/// `items` のある Fanout の実行 1 回が、item 1 つのために作った定義の記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDefinitionRecord {
    /// 作った定義の ID。
    pub id: NodeDefinitionId,
    /// 元にした定義の ID。入れ子の Fanout では、外側の Fanout が作った定義を指す。
    pub source: NodeDefinitionId,
    /// item の位置。0 から始まる。
    pub item_index: usize,
}

/// ID を持つ Node の定義。
///
/// 実行に使う。実行木・事実・配線はこの定義を ID で指し、名前で書いた `NodeDefinition` を指さない。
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
    pub artifact: Option<String>,
    pub input: Vec<InputParam>,
    pub completion: ResolvedNodeCompletion,
    pub worktree: Option<WorktreeMode>,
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
        if let Some(delegate) = &mut self.completion.delegate {
            visit(&mut delegate.child, true)?;
            visit_inputs(&mut delegate.inputs, &mut visit)?;
        }
        let children = match &mut self.kind {
            ResolvedNodeKind::Sequence(spec) => {
                visit(&mut spec.entry, true)?;
                &mut spec.children
            }
            ResolvedNodeKind::Fanout(spec) => {
                if let Some(ResolvedItemsSource::ArtifactField { node, .. }) = &mut spec.items {
                    visit(node, false)?;
                }
                &mut spec.children
            }
            _ => return Ok(()),
        };
        for child in children {
            visit(&mut child.node, true)?;
            visit_inputs(&mut child.inputs, &mut visit)?;
            for rule in &mut child.rules {
                match rule {
                    ResolvedRule::Next(id) => visit(id, true)?,
                    ResolvedRule::LoopGuard { on_exhausted, .. } => visit(on_exhausted, true)?,
                    ResolvedRule::When { then, next, .. } => {
                        visit(then, true)?;
                        visit(next, true)?;
                    }
                    ResolvedRule::Switch { cases, next, .. } => {
                        for id in cases.values_mut() {
                            visit(id, true)?;
                        }
                        if let Some(id) = next {
                            visit(id, true)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn kind_name(&self) -> NodeKindName {
        match self.kind {
            ResolvedNodeKind::Session(_) => NodeKindName::Session,
            ResolvedNodeKind::Command(_) => NodeKindName::Command,
            ResolvedNodeKind::Sequence(_) => NodeKindName::Sequence,
            ResolvedNodeKind::Fanout(_) => NodeKindName::Fanout,
        }
    }

    /// Node が専用の worktree で実行されるか。規則は `WorktreeMode::is_isolated` にある。
    pub fn is_isolated(&self) -> bool {
        super::WorktreeInheritance::new(self.worktree).is_isolated()
    }

    /// 合成子か。規則は `NodeKindName::is_composite_kind` にある。
    pub fn is_composite(&self) -> bool {
        self.kind_name().is_composite_kind()
    }

    pub fn is_session(&self) -> bool {
        matches!(self.kind, ResolvedNodeKind::Session(_))
    }

    /// 自分の下に NodeExecution を持つか。規則は `NodeKindName::has_child_executions` にある。
    pub fn has_child_executions(&self) -> bool {
        self.kind_name()
            .has_child_executions(self.completion.delegate.is_some())
    }

    /// 完了に承認を要するか。規則は `CompletionRequirement::requires_approval` にある。
    pub fn requires_approval_completion(&self) -> bool {
        CompletionRequirement::requires_approval(self.completion.require)
    }

    /// `items` を Artifact から取る Fanout か。
    pub fn is_dynamic_fanout(&self) -> bool {
        self.fanout().is_some_and(|fanout| {
            matches!(
                fanout.items,
                Some(ResolvedItemsSource::ArtifactField { .. })
            )
        })
    }

    /// この定義が、会話を呼び出しの間で再利用するかどうかを返す。
    ///
    /// Session の定義は、定義の `lifetime` を返す。Session でない定義は、会話を持たないので
    /// `Transient` を返す。
    pub fn conversation_lifetime(&self) -> crate::domain::workflow::SessionLifetime {
        match &self.kind {
            ResolvedNodeKind::Session(spec) => spec.lifetime,
            _ => crate::domain::workflow::SessionLifetime::Transient,
        }
    }

    pub fn command_spec(&self) -> Option<&CommandSpec> {
        match &self.kind {
            ResolvedNodeKind::Command(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn session(&self) -> Option<&SessionSpec> {
        match &self.kind {
            ResolvedNodeKind::Session(spec) => Some(spec),
            _ => None,
        }
    }

    /// Session の定義で、Facet を参照しているか。規則は `SessionSpec::has_facet_refs` にある。
    pub fn has_facet_refs(&self) -> bool {
        self.session().is_some_and(SessionSpec::has_facet_refs)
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

#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedNodeKind {
    Command(CommandSpec),
    Session(SessionSpec),
    Fanout(ResolvedFanoutSpec),
    Sequence(ResolvedSequenceSpec),
}

/// Fanout の定義。children は ID で定義を指す。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedFanoutSpec {
    pub children: Vec<ResolvedChildEntry>,
    pub items: Option<ResolvedItemsSource>,
}

impl ResolvedFanoutSpec {
    /// この Fanout の Artifact のキーの規則。
    pub fn artifact_keys(&self) -> FanoutArtifactKeys<'_> {
        FanoutArtifactKeys::new(
            self.children.iter().map(|child| child.name.as_str()),
            self.items.is_some(),
        )
    }
}

/// Sequence の定義。children エントリの並びが、`rules` を省いたときの辺を定める。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSequenceSpec {
    /// 最初に実行する Node の定義。`entry` の指定が無い定義では、children の先頭である。
    pub entry: NodeDefinitionId,
    pub children: Vec<ResolvedChildEntry>,
}

impl ResolvedSequenceSpec {
    /// 定義の ID から、children エントリを引く。
    pub fn child_entry(&self, node: &NodeDefinitionId) -> Option<&ResolvedChildEntry> {
        self.children.iter().find(|entry| &entry.node == node)
    }
}

/// 合成子の children エントリ。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedChildEntry {
    /// このエントリが指す Node の定義。
    pub node: NodeDefinitionId,
    /// 利用者が書いた children エントリ名。Sequence の Artifact と、`items` の無い Fanout の
    /// Artifact のキーになる。item ごとの定義でも、item の位置を含まない。
    pub name: String,
    /// `<パラメータ名>` と供給元の組。書かれた順である。
    pub inputs: Vec<(String, ResolvedInputSource)>,
    /// この Node の実行が終わった後に使う辺。読み込みのときに決めてある。
    /// `rules` を省いたエントリでは、並びの次の Node への辺が入る。
    /// 空なら、そこで Sequence が終わる。Fanout の children エントリでは空である。
    pub rules: Vec<ResolvedRule>,
}

/// `inputs` の供給元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedInputSource {
    /// 実行の開始時に渡された request。
    Request { field_path: FieldPath },
    /// Fanout の item。
    Item { field_path: FieldPath },
    /// 親の input パラメータ。children エントリの `inputs` では親の合成子の input パラメータ、
    /// Session の delegate の `inputs` では親 Session の input パラメータである。
    ParentParameter {
        parameter: String,
        field_path: FieldPath,
    },
    /// Node が出した Artifact。children エントリの `inputs` では同じ Sequence の中の Node が
    /// 出した Artifact である。Session の delegate の `inputs` では `node` が親 Session の定義を指し、
    /// 親 Session 自身の Artifact（`child` 以下に直前の child の Artifact を含む）である。
    NodeArtifact {
        node: NodeDefinitionId,
        field_path: FieldPath,
    },
}

/// Fanout の `items` の供給元。
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedItemsSource {
    Literal(Vec<super::WorkflowValue>),
    /// 親の Sequence の中の Node が出した Artifact の field。
    ArtifactField {
        node: NodeDefinitionId,
        field_path: FieldPath,
    },
}

/// Sequence の辺。行き先は定義の ID である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedRule {
    When {
        on: Predicate<String>,
        then: NodeDefinitionId,
        next: NodeDefinitionId,
    },
    Switch {
        on: String,
        cases: BTreeMap<String, NodeDefinitionId>,
        next: Option<NodeDefinitionId>,
    },
    LoopGuard {
        max_iterations: u32,
        on_exhausted: NodeDefinitionId,
    },
    Next(NodeDefinitionId),
}

/// Node の完了に対する要求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNodeCompletion {
    pub require: Option<CompletionRequirement>,
    pub delegate: Option<ResolvedSessionDelegate>,
}

/// Session の delegate。child は定義の ID である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSessionDelegate {
    pub child: NodeDefinitionId,
    /// child の入力パラメータと、その供給元（宣言順）。供給元は `Request`、`ParentParameter`、
    /// 親 Session の定義を指す `NodeArtifact` のどれかである。`Item` は取らない。`items` を
    /// 供給元にした delegate は、読み込みの検査で失敗する。
    pub inputs: Vec<(String, ResolvedInputSource)>,
    pub when: Predicate<String>,
    pub max_iterations: u32,
}

#[cfg(test)]
#[path = "resolved_definition_test.rs"]
mod resolved_definition_tests;
