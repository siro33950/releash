use std::collections::{BTreeMap, BTreeSet};

use crate::domain::provider_lifecycle::ProviderKind;

use super::{FanoutSlot, FieldPath, Predicate, WorkflowValue};

pub const MAX_NODES_PER_WORKFLOW: usize = 256;
pub const MAX_FANOUT_CHILDREN: usize = 64;

/// root node の規約名。YAML に entry フィールドは持たず、loader が設定する。
pub const MAIN_ENTRY_NODE_NAME: &str = "main";

/// node 名として使用禁止の予約語（kind 名とフィールド名）。
pub const RESERVED_NODE_NAMES: [&str; 14] = [
    "command",
    "session",
    "fanout",
    "sequence",
    "input",
    "artifact",
    "completion",
    "env",
    "worktree",
    "inputs",
    "rules",
    "items",
    "entry",
    "children",
];

pub fn is_reserved_node_name(name: &str) -> bool {
    RESERVED_NODE_NAMES.contains(&name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvironmentVariableNameError {
    Invalid(String),
    Reserved(String),
}

impl std::fmt::Display for EnvironmentVariableNameError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(name) => write!(
                formatter,
                "environment variable name '{name}' must match [A-Za-z_][A-Za-z0-9_]*"
            ),
            Self::Reserved(name) => write!(
                formatter,
                "environment variable name '{name}' is reserved for the workflow engine"
            ),
        }
    }
}

impl std::error::Error for EnvironmentVariableNameError {}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnvironmentVariableName(String);

impl EnvironmentVariableName {
    pub fn new(name: impl Into<String>) -> Result<Self, EnvironmentVariableNameError> {
        let name = name.into();
        let mut characters = name.chars();
        let valid = characters
            .next()
            .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
            && characters.all(|character| character == '_' || character.is_ascii_alphanumeric());
        if !valid {
            return Err(EnvironmentVariableNameError::Invalid(name));
        }
        if name.starts_with("RELEASH_") {
            return Err(EnvironmentVariableNameError::Reserved(name));
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputParameterRef {
    parameter: String,
    field_path: FieldPath,
}

impl InputParameterRef {
    pub fn new(reference: impl AsRef<str>) -> Result<Self, String> {
        let reference = reference.as_ref();
        let Ok((parameter, field_path)) = FieldPath::from_reference(reference) else {
            return Err(format!(
                "input parameter reference '{reference}' must be `<parameter>` or `<parameter>.<field>...`"
            ));
        };
        Ok(Self {
            parameter,
            field_path,
        })
    }

    pub fn parameter(&self) -> &str {
        &self.parameter
    }

    pub fn field_path(&self) -> &FieldPath {
        &self.field_path
    }

    pub fn as_string(&self) -> String {
        self.field_path
            .to_reference(&self.parameter)
            .expect("InputParameterRef parameter is validated at construction")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeNamespaceError {
    Duplicate(String),
    Reserved(String),
}

impl std::fmt::Display for NodeNamespaceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Duplicate(name) => write!(formatter, "node name '{name}' is duplicated"),
            Self::Reserved(name) => write!(formatter, "node name '{name}' is reserved"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NodeNamespace {
    names: BTreeSet<String>,
}

impl NodeNamespace {
    const SYNTHESIZED_SEPARATOR: char = '#';

    pub fn is_synthesized(name: &str) -> bool {
        name.contains(Self::SYNTHESIZED_SEPARATOR)
    }

    pub fn register(&mut self, name: impl Into<String>) -> Result<String, NodeNamespaceError> {
        let name = name.into();
        if !self.names.insert(name.clone()) {
            return Err(NodeNamespaceError::Duplicate(name));
        }
        Ok(name)
    }

    pub fn register_explicit(
        &mut self,
        name: impl Into<String>,
    ) -> Result<String, NodeNamespaceError> {
        let name = name.into();
        if is_reserved_node_name(&name) {
            return Err(NodeNamespaceError::Reserved(name));
        }
        self.register(name)
    }

    pub fn register_synthesized(
        &mut self,
        owner: &str,
        child_index: usize,
    ) -> Result<String, NodeNamespaceError> {
        self.register(format!(
            "{owner}{}{child_index}",
            Self::SYNTHESIZED_SEPARATOR
        ))
    }

    #[cfg(test)]
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}

fn default_entry_node() -> String {
    MAIN_ENTRY_NODE_NAME.to_string()
}

#[derive(Debug, Clone, PartialEq)]
/// 解釈済みの workflow 定義の内容。Node の定義どうしは名前で参照する。
///
/// 定義の書式と検査に使う。実行には `load` で作る `ResolvedWorkflowDefinition` を使う。
pub struct WorkflowDefinitionContent {
    pub name: String,
    pub description: String,
    pub schemas: BTreeMap<String, SchemaDef>,
    pub nodes: Vec<NodeDefinition>,
    /// root node 名。YAML には露出せず、YAML から読んだ定義では常に `main`。
    pub entry: String,
}

impl Default for WorkflowDefinitionContent {
    fn default() -> Self {
        Self {
            name: String::new(),
            description: String::new(),
            schemas: BTreeMap::new(),
            nodes: Vec::new(),
            entry: default_entry_node(),
        }
    }
}

impl WorkflowDefinitionContent {
    pub fn entry_node(&self) -> Option<&NodeDefinition> {
        self.entry_index().map(|index| &self.nodes[index])
    }

    pub fn entry_index(&self) -> Option<usize> {
        self.nodes.iter().position(|node| node.name == self.entry)
    }

    pub fn node_by_name(&self, name: &str) -> Option<&NodeDefinition> {
        self.nodes.iter().find(|node| node.name == name)
    }

    /// root node が sequence の場合の children（テスト用の互換入口）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn root_sequence(&self) -> Option<&SequenceSpec> {
        self.entry_node().and_then(NodeDefinition::sequence)
    }

    /// 実行開始 node。root が sequence なら実効 entry（entry 指定 or children
    /// 先頭）の子、それ以外は root 自身。
    #[cfg(any(test, feature = "test-support"))]
    pub fn initial_execution_node_index(&self) -> Option<usize> {
        let entry_index = self.entry_index()?;
        match self.nodes[entry_index].sequence() {
            Some(sequence) => {
                let name = sequence.entry_child_name()?;
                self.nodes.iter().position(|node| node.name == name)
            }
            None => Some(entry_index),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn initial_execution_node(&self) -> Option<&NodeDefinition> {
        self.initial_execution_node_index()
            .map(|index| &self.nodes[index])
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SchemaDef {
    Object {
        properties: BTreeMap<String, SchemaDef>,
        required: BTreeSet<String>,
    },
    Array {
        items: String,
    },
    String {
        r#enum: Option<Vec<String>>,
    },
    Boolean,
    Integer,
    Number,
}

impl SchemaDef {
    /// 名前で指した Contract を要素の schema とする配列の schema を作る。
    /// 名前が空か空白だけのときは、どの Contract も指さないため作らない。
    pub fn array_of(contract: &str) -> Option<Self> {
        (!contract.trim().is_empty()).then(|| Self::Array {
            items: contract.to_string(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NodeKindName {
    Command,
    #[default]
    Session,
    Fanout,
    Sequence,
}

impl NodeKindName {
    pub fn is_composite_kind(self) -> bool {
        matches!(self, Self::Fanout | Self::Sequence)
    }

    /// この種別の Node が、自分の下に NodeExecution を持つかを決める。
    /// 合成子と、delegate を持つ Session が当たる。
    pub fn has_child_executions(self, has_delegate: bool) -> bool {
        self.is_composite_kind() || (self == Self::Session && has_delegate)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Command(CommandSpec),
    Session(SessionSpec),
    Fanout(FanoutSpec),
    Sequence(SequenceSpec),
}

#[cfg(any(test, feature = "test-support"))]
impl Default for NodeKind {
    fn default() -> Self {
        Self::Session(SessionSpec::default())
    }
}

impl NodeKind {
    pub fn name(&self) -> NodeKindName {
        match self {
            Self::Command(_) => NodeKindName::Command,
            Self::Session(_) => NodeKindName::Session,
            Self::Fanout(_) => NodeKindName::Fanout,
            Self::Sequence(_) => NodeKindName::Sequence,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    pub command: String,
    pub env: BTreeMap<EnvironmentVariableName, InputParameterRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionRequirement {
    Approval,
}

impl CompletionRequirement {
    /// 完了に対する要求 `require` が、承認を要するかを決める。
    pub fn requires_approval(require: Option<Self>) -> bool {
        require == Some(Self::Approval)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeCompletion {
    pub require: Option<CompletionRequirement>,
    pub delegate: Option<SessionDelegate>,
}

#[derive(Debug, Clone, Eq)]
pub struct SessionDelegate {
    pub child: String,
    pub inputs: Vec<(String, InputSourceRef)>,
    pub when: super::Predicate<String>,
    pub max_iterations: u32,
}

impl PartialEq for SessionDelegate {
    fn eq(&self, other: &Self) -> bool {
        let mut inputs = self
            .inputs
            .iter()
            .map(|(name, source)| (name.as_str(), source.raw(), source.synthesized_node))
            .collect::<Vec<_>>();
        let mut other_inputs = other
            .inputs
            .iter()
            .map(|(name, source)| (name.as_str(), source.raw(), source.synthesized_node))
            .collect::<Vec<_>>();
        inputs.sort_unstable();
        other_inputs.sort_unstable();
        self.child == other.child
            && inputs == other_inputs
            && self.when == other.when
            && self.max_iterations == other.max_iterations
    }
}

impl SessionDelegate {
    pub fn child_entry(&self) -> ChildEntry {
        ChildEntry {
            inputs: self.inputs.clone(),
            ..ChildEntry::reference(&self.child)
        }
    }
}

impl NodeCompletion {
    pub fn require_approval() -> Self {
        Self {
            require: Some(CompletionRequirement::Approval),
            delegate: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.require.is_none() && self.delegate.is_none()
    }

    pub fn requires_approval(&self) -> bool {
        CompletionRequirement::requires_approval(self.require)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FacetRefs {
    pub policy: Option<String>,
    pub knowledge: Vec<String>,
    pub instruction: Option<String>,
}

impl FacetRefs {
    pub fn is_empty(&self) -> bool {
        self.policy.is_none() && self.knowledge.is_empty() && self.instruction.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionPermission {
    Manual,
    Auto,
    Bypass,
    ReadOnly,
}

impl SessionPermission {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Auto => "auto",
            Self::Bypass => "bypass",
            Self::ReadOnly => "read-only",
        }
    }
}

impl std::fmt::Display for SessionPermission {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for SessionPermission {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "manual" => Ok(Self::Manual),
            "auto" => Ok(Self::Auto),
            "bypass" => Ok(Self::Bypass),
            "read-only" => Ok(Self::ReadOnly),
            _ => Err(format!(
                "invalid session permission '{value}'; expected one of: manual, auto, bypass, read-only"
            )),
        }
    }
}

/// Session の定義が、同じ実行木の中の呼び出しの間で、会話を再利用するかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SessionLifetime {
    /// 呼び出しのたびに、新しい会話で始まる。Node が終わると、プロセスを止める。
    #[default]
    Transient,
    /// 同じ定義の呼び出しの間で、1 つの会話と作業場所を使い続ける。Node が終わると、プロセスを止める。
    /// 再び呼ばれたときにプロセスが居なければ、同じ会話でプロセスを起こす。利用者が Terminal を開いて
    /// 起こしたプロセスが居れば、そのプロセスに今回の指示を渡す。
    Singleton,
}

impl SessionLifetime {
    /// 定義に書く値。
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::Singleton => "singleton",
        }
    }
}

impl std::fmt::Display for SessionLifetime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 定義の `lifetime` に、`transient` と `singleton` 以外の値が書かれている。持つのは、書かれていた値である。
///
/// 文言は `invalid session lifetime '<値>'; expected one of: transient, singleton` である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSessionLifetime(pub String);

impl std::fmt::Display for InvalidSessionLifetime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "invalid session lifetime '{}'; expected one of: transient, singleton",
            self.0
        )
    }
}

impl std::error::Error for InvalidSessionLifetime {}

impl std::str::FromStr for SessionLifetime {
    type Err = InvalidSessionLifetime;

    /// 定義に書かれた値 `value` を読む。
    ///
    /// `transient` と `singleton` 以外は、[`InvalidSessionLifetime`] で失敗する。
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "transient" => Ok(Self::Transient),
            "singleton" => Ok(Self::Singleton),
            _ => Err(InvalidSessionLifetime(value.to_owned())),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSpec {
    pub provider: ProviderKind,
    /// provider CLI へそのまま渡す model 指定。値域は provider CLI が定める。
    pub model: Option<String>,
    pub permission: Option<SessionPermission>,
    /// 会話を呼び出しの間で再利用するかどうか。定義に書かれていなければ `Transient` である。
    pub lifetime: SessionLifetime,
    pub facets: FacetRefs,
}

impl SessionSpec {
    /// Facet を参照しているか。
    pub fn has_facet_refs(&self) -> bool {
        !self.facets.is_empty()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Default for SessionSpec {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Claude,
            model: None,
            permission: None,
            lifetime: SessionLifetime::default(),
            facets: FacetRefs::default(),
        }
    }
}

/// fanout 合成子。children は sequence と同形式の children エントリのリスト。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FanoutSpec {
    pub children: Vec<ChildEntry>,
    pub items: Option<ItemsSource>,
}

impl FanoutSpec {
    /// この Fanout の Artifact のキーの規則。
    pub fn artifact_keys(&self) -> FanoutArtifactKeys<'_> {
        FanoutArtifactKeys::new(
            self.children.iter().map(|child| child.name.as_str()),
            self.items.is_some(),
        )
    }
}

/// Fanout の Artifact のキーの規則。
///
/// `items` のある Fanout のキーは、`item_index * children の数 + child_index` を 10 進で書いた
/// 文字列である。`items` の無い Fanout のキーは、children エントリ名である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanoutArtifactKeys<'a> {
    entry_names: Vec<&'a str>,
    has_items: bool,
}

impl<'a> FanoutArtifactKeys<'a> {
    pub fn new(entry_names: impl Iterator<Item = &'a str>, has_items: bool) -> Self {
        Self {
            entry_names: entry_names.collect(),
            has_items,
        }
    }

    /// 展開の座標から、キーを決める。
    pub fn key(&self, slot: FanoutSlot) -> Option<String> {
        let name = self.entry_names.get(slot.child_index)?;
        if self.has_items {
            slot.item_index?
                .checked_mul(self.entry_names.len())?
                .checked_add(slot.child_index)
                .map(|index| index.to_string())
        } else {
            Some((*name).to_string())
        }
    }

    /// キーから、children エントリの位置を決める。
    pub fn child_index(&self, key: &str) -> Option<usize> {
        if self.has_items {
            let index = key.parse::<usize>().ok()?;
            if index.to_string() != key {
                return None;
            }
            index.checked_rem(self.entry_names.len())
        } else {
            self.entry_names.iter().position(|name| *name == key)
        }
    }
}

/// sequence 合成子。children エントリの並びが隣接辺（rules 省略時の既定辺）を定める。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SequenceSpec {
    /// 開始 node（children のエントリ名）。省略時はリスト先頭。
    pub entry: Option<String>,
    pub children: Vec<ChildEntry>,
}

/// children エントリの実効辺。
#[derive(Debug, Clone, PartialEq)]
pub enum EffectiveRules<'a> {
    /// エントリに明示された rules（空スライス = 明示終端）。
    Rules(&'a [Rule]),
    /// rules 省略時の隣接辺（リストの次のエントリへ）。
    AdjacentNext(&'a str),
    /// リスト末尾（隣接辺なし）、または children に載らない node。
    Terminal,
}

impl SequenceSpec {
    /// 実効 entry（entry 指定 or children 先頭）。
    pub fn entry_child_name(&self) -> Option<&str> {
        self.entry
            .as_deref()
            .or_else(|| self.children.first().map(|child| child.name.as_str()))
    }

    pub fn child_entry(&self, name: &str) -> Option<&ChildEntry> {
        self.children.iter().find(|child| child.name == name)
    }

    /// エントリの実効辺。rules 明示があればそれ（空 = 終端）、無ければ隣接辺、
    /// 末尾・children 外は終端。
    pub fn effective_rules(&self, name: &str) -> EffectiveRules<'_> {
        let Some(index) = self.children.iter().position(|child| child.name == name) else {
            return EffectiveRules::Terminal;
        };
        match &self.children[index].rules {
            Some(rules) => EffectiveRules::Rules(rules),
            None => match self.children.get(index + 1) {
                Some(next) => EffectiveRules::AdjacentNext(next.name.as_str()),
                None => EffectiveRules::Terminal,
            },
        }
    }
}

/// 合成子（sequence / fanout）の children エントリ（正規化後）。
/// インライン宣言・無名エントリは load 時にカタログへ登録され、エントリは常に
/// カタログ参照名を持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct ChildEntry {
    /// カタログ参照名。無名エントリは合成内部名（`<合成子名>#<index>`）。
    pub name: String,
    /// `<パラメータ名>: <供給元>`。YAML の記述順を保持する。
    pub inputs: Vec<(String, InputSourceRef)>,
    /// None = 隣接辺 auto（リストの次へ、末尾は終端）。Some(空) = 明示終端。
    pub rules: Option<Vec<Rule>>,
}

impl ChildEntry {
    pub fn reference(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            inputs: Vec::new(),
            rules: None,
        }
    }

    /// inputs か rules を持つかを返す。
    pub fn has_treatment(&self) -> bool {
        !self.inputs.is_empty() || self.rules.is_some()
    }
}

/// children エントリの inputs 供給元。分類（request / items / 兄弟 / 自パラメータ）
/// はスコープ文脈が要るため検証・束縛時に行う。生成名への内部参照は文字列の供給元と区別する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSourceRef {
    raw: String,
    synthesized_node: bool,
}

impl InputSourceRef {
    pub fn new(raw: impl Into<String>) -> Self {
        Self {
            raw: raw.into(),
            synthesized_node: false,
        }
    }

    /// 定義に書かれた供給元を受け付ける。空の供給元は受け付けない。
    pub fn parse(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        if raw.trim().is_empty() {
            return Err("inputs source must not be empty".to_string());
        }
        Ok(Self::new(raw))
    }

    pub fn node_artifact(raw: impl Into<String>) -> Self {
        let mut source = Self::new(raw);
        source.synthesized_node = NodeNamespace::is_synthesized(source.root());
        source
    }

    pub fn is_synthesized_node_artifact(&self) -> bool {
        self.synthesized_node
    }

    pub fn field_path(&self) -> Option<FieldPath> {
        let generated_reference;
        let reference = if self.synthesized_node {
            generated_reference = format!("source{}", &self.raw[self.root().len()..]);
            &generated_reference
        } else {
            &self.raw
        };
        FieldPath::from_reference(reference)
            .ok()
            .map(|(_, path)| path)
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// 最初の `.` より前（field パスなしなら全体）。
    pub fn root(&self) -> &str {
        self.raw.split('.').next().unwrap_or(&self.raw)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemsSource {
    Literal(Vec<WorkflowValue>),
    ArtifactField { node: String, field_path: FieldPath },
}

impl ItemsSource {
    /// `<node>.<field>` の Artifact 参照から供給元を作る。field の無い参照は受け付けない。
    pub fn artifact_field(reference: &str) -> Result<Self, String> {
        match FieldPath::from_reference(reference) {
            Ok((node, field_path)) if !field_path.is_empty() => {
                Ok(Self::ArtifactField { node, field_path })
            }
            _ => Err(
                "fanout.items must be a literal array or a <node>.<field> Artifact reference"
                    .to_string(),
            ),
        }
    }
}

/// Node の Interface パラメータ。文字列（型なし）または `名前: Contract`（型あり）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputParam {
    pub name: String,
    pub contract: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorktreeMode {
    #[default]
    Shared,
    Isolated,
}

/// 名前で書いた Node の定義。
///
/// 定義の書式と検査に使う。実行には `ResolvedNodeDefinition` を使う。
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(any(test, feature = "test-support"), derive(Default))]
pub struct NodeDefinition {
    pub name: String,
    pub kind: NodeKind,
    pub artifact: Option<String>,
    pub input: Vec<InputParam>,
    pub completion: NodeCompletion,
    pub worktree: Option<WorktreeMode>,
}

impl WorktreeMode {
    pub fn is_isolated(self) -> bool {
        self == Self::Isolated
    }
}

impl NodeDefinition {
    /// Node が専用の worktree で実行されるか。規則は `WorktreeMode::is_isolated` にある。
    pub fn is_isolated(&self) -> bool {
        super::WorktreeInheritance::new(self.worktree).is_isolated()
    }

    pub fn has_facet_refs(&self) -> bool {
        self.session().is_some_and(SessionSpec::has_facet_refs)
    }

    pub fn kind_name(&self) -> NodeKindName {
        self.kind.name()
    }

    pub fn is_command(&self) -> bool {
        matches!(self.kind, NodeKind::Command(_))
    }

    pub fn is_session(&self) -> bool {
        matches!(self.kind, NodeKind::Session(_))
    }

    pub fn is_fanout(&self) -> bool {
        matches!(self.kind, NodeKind::Fanout(_))
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self.kind, NodeKind::Sequence(_))
    }

    /// 合成子か。規則は `NodeKindName::is_composite_kind` にある。
    pub fn is_composite(&self) -> bool {
        self.kind_name().is_composite_kind()
    }

    pub fn has_child_executions(&self) -> bool {
        self.kind_name()
            .has_child_executions(self.completion.delegate.is_some())
    }

    pub fn command(&self) -> Option<&str> {
        self.command_spec().map(|spec| spec.command.as_str())
    }

    pub fn command_spec(&self) -> Option<&CommandSpec> {
        match &self.kind {
            NodeKind::Command(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn session(&self) -> Option<&SessionSpec> {
        match &self.kind {
            NodeKind::Session(spec) => Some(spec),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn session_mut(&mut self) -> Option<&mut SessionSpec> {
        match &mut self.kind {
            NodeKind::Session(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn fanout(&self) -> Option<&FanoutSpec> {
        match &self.kind {
            NodeKind::Fanout(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn sequence(&self) -> Option<&SequenceSpec> {
        match &self.kind {
            NodeKind::Sequence(spec) => Some(spec),
            _ => None,
        }
    }

    /// 宣言済み input パラメータ名の一覧。
    pub fn input_parameter_names(&self) -> impl Iterator<Item = &str> {
        self.input.iter().map(|param| param.name.as_str())
    }

    pub fn input_parameter(&self, name: &str) -> Option<&InputParam> {
        self.input.iter().find(|param| param.name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    When {
        on: Predicate<String>,
        then: String,
        next: String,
    },
    Switch {
        on: String,
        cases: BTreeMap<String, String>,
        next: Option<String>,
    },
    LoopGuard {
        max_iterations: u32,
        on_exhausted: String,
    },
    Next(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowSourceFormat {
    #[default]
    Yaml,
    Lua,
}

#[cfg(test)]
#[path = "definition_test.rs"]
mod definition_tests;
