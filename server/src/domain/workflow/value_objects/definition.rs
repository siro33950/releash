use std::collections::{BTreeMap, BTreeSet};

use crate::domain::provider_lifecycle::ProviderKind;

use super::prompt::PromptKind;
use super::{FanoutSlot, FieldPath};

pub const MAX_NODES_PER_WORKFLOW: usize = 256;
pub const MAX_FANOUT_CHILDREN: usize = 64;

/// root node の規約名。YAML に entry フィールドは持たず、loader が設定する。
pub const MAIN_ENTRY_NODE_NAME: &str = "main";

/// 定義の中で名前を書く場所。場所ごとに、使えない語が違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSite {
    /// workflow 名。定義ファイルの、拡張子を除いたファイル名である。
    Workflow,
    /// `nodes` の直下に書く Node 名。
    Node,
    /// Node の `input` に書くパラメータ名。
    InputParameter,
    /// `schemas` の直下に書く Contract 名。
    Contract,
    /// Contract の object に書く property 名。
    ContractProperty,
    /// 参照（配線、`env`、`each`、`check`、`match`）の field path の 1 段。
    FieldPathSegment,
}

/// 名前が、書いた場所の規則に合わない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameViolation {
    /// 識別子の規則（先頭が ASCII 英数字、以降が ASCII 英数字・`-`・`_`）に合わない。
    NotIdentifier,
    /// その場所で使えない語である。
    Reserved,
}

impl NameSite {
    /// 名前 `name` をこの場所に書けるかを決める。
    ///
    /// どの場所でも、識別子の規則に合わない名前は [`NameViolation::NotIdentifier`] で失敗する。
    /// 規則に合う名前のうち、次の語は [`NameViolation::Reserved`] で失敗する。
    /// - `Node`: kind の名前（`command`、`session`、`fanout`、`sequence`）、Node の共通 field の名前
    ///   （`input`、`artifact`）、`children` と children の要素の field の名前
    ///   （`inputs`、`next`、`loop_guard`、`each`、`approval`、`isolated`）、engine が用意する名前
    ///   （`exit`、`request`、`worktree`）。
    ///   `request` は起動時の依頼文を指す供給元の名前で、配線の `request` は常に依頼文を指す。
    ///   `worktree` は隔離した呼び出しの Artifact の予約キーで、Sequence と Fanout の Artifact では
    ///   子の名前と同じ階層に入る。kind block の中と、`next`、`loop_guard`、`prompts` の中にだけ書く
    ///   field の名前（`run`、`env`、`check`、`default`、`system` など）は、予約語ではない。
    /// - `InputParameter`: `request`、`item`。
    /// - `Contract`: `request`。
    /// - `Workflow`、`ContractProperty`、`FieldPathSegment`: 予約語は無い。
    ///
    /// 定義の中の名前の規則は、ここだけが決める。
    pub fn check(self, name: &str) -> Result<(), NameViolation> {
        let mut chars = name.bytes();
        if !chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
            || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(NameViolation::NotIdentifier);
        }
        let reserved = match self {
            Self::Node => matches!(
                name,
                "command"
                    | "session"
                    | "fanout"
                    | "sequence"
                    | "input"
                    | "artifact"
                    | "approval"
                    | "isolated"
                    | "children"
                    | "inputs"
                    | "next"
                    | "loop_guard"
                    | "each"
                    | "exit"
                    | "request"
                    | "worktree"
            ),
            Self::InputParameter => matches!(name, "request" | "item"),
            Self::Contract => name == "request",
            _ => false,
        };
        if reserved {
            Err(NameViolation::Reserved)
        } else {
            Ok(())
        }
    }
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
    pub(super) fn array<'a>(
        &self,
        parameters: &'a [(String, super::WorkflowValue)],
    ) -> Option<&'a [super::WorkflowValue]> {
        let (_, value) = parameters.iter().find(|(key, _)| key == self.parameter())?;
        crate::domain::workflow::services::reference::resolve_value_at_path(
            value,
            self.field_path(),
        )?
        .as_list()
    }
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

/// 1 つの定義の中で、Node に割り当て済みの名前。Lua の定義の Node に、重ならない名前を割り当てる。
#[derive(Debug, Clone, Default)]
pub struct NodeNamespace {
    names: BTreeSet<String>,
    next_suffix: BTreeMap<String, usize>,
}

impl NodeNamespace {
    /// ラベルを Node の名前として登録し、登録した名前を返す。
    /// 同じ名前が登録済みなら、登録済みのどの名前とも違う名前を割り当てて登録する。
    /// ラベルが Node の名前に使える形なら、割り当てる名前も使える形にする。
    /// ラベルが予約語かどうかは決めない。
    pub fn register_distinct(&mut self, label: impl Into<String>) -> String {
        let label = label.into();
        if self.names.insert(label.clone()) {
            return label;
        }
        let suffix = self.next_suffix.entry(label.clone()).or_insert(2);
        loop {
            let candidate = format!("{label}-{suffix}");
            *suffix += 1;
            if self.names.insert(candidate.clone()) {
                return candidate;
            }
        }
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

    /// 実行開始 node。root が sequence なら children の先頭の子、それ以外は root 自身。
    #[cfg(any(test, feature = "test-support"))]
    pub fn initial_execution_node_index(&self) -> Option<usize> {
        let entry_index = self.entry_index()?;
        match self.nodes[entry_index].sequence() {
            Some(sequence) => {
                let name = sequence.first_child_name()?;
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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
}

/// Node の種類と、種類ごとの設定。
///
/// Artifact の Contract（`artifact`）を宣言できるのは、Session と Command だけである。Sequence と Fanout の
/// Artifact は子から決まるので、宣言を持たない。
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Command {
        spec: CommandSpec,
        /// stdout を読む Artifact の Contract 名。kind block の外の `artifact` に書く。
        artifact: Option<String>,
    },
    Session {
        spec: SessionSpec,
        /// Submit に添付する Artifact の Contract 名。kind block の外の `artifact` に書く。
        artifact: Option<String>,
    },
    Fanout(FanoutSpec),
    Sequence(SequenceSpec),
}

#[cfg(any(test, feature = "test-support"))]
impl Default for NodeKind {
    fn default() -> Self {
        Self::Session {
            spec: SessionSpec::default(),
            artifact: None,
        }
    }
}

impl NodeKind {
    pub fn name(&self) -> NodeKindName {
        match self {
            Self::Command { .. } => NodeKindName::Command,
            Self::Session { .. } => NodeKindName::Session,
            Self::Fanout(_) => NodeKindName::Fanout,
            Self::Sequence(_) => NodeKindName::Sequence,
        }
    }
}

/// Command の設定。YAML の kind block `command` に書く内容である。
#[derive(Debug, Clone, PartialEq)]
pub struct CommandSpec {
    /// shell で実行する文字列。書いたとおりに渡り、値の埋め込みは行わない。
    pub run: String,
    /// 環境変数の名前と、その値にする input の参照。
    pub env: BTreeMap<EnvironmentVariableName, InputParameterRef>,
}

/// Session に渡すファイルのパス。定義の `prompts` に書いたとおりの値を、種類ごとに書いた順で持つ。
///
/// どちらも空にできる。どちらも空の Session は誤りではない。
/// パスの書き方（[`super::prompt::PromptPath`]）は、ここでは確かめない。検査が確かめる。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionPrompts {
    /// 本文を provider の system prompt に足すファイル。
    pub system: Vec<String>,
    /// 本文を最初の指示の本文にするファイル。
    pub user: Vec<String>,
}

impl SessionPrompts {
    /// パスを 1 つも書いていないか。
    pub fn is_empty(&self) -> bool {
        self.system.is_empty() && self.user.is_empty()
    }

    /// 種類 `kind` に書いたパスを、書いた順に返す。
    pub fn of_kind(&self, kind: PromptKind) -> &[String] {
        match kind {
            PromptKind::System => &self.system,
            PromptKind::User => &self.user,
        }
    }

    /// 書いたパスを、種類とパスの組で全件返す。
    ///
    /// 順序は `system`、`user` の順にし、それぞれの中では書いた順にする。
    pub(in crate::domain::workflow) fn specs(&self) -> impl Iterator<Item = (PromptKind, &str)> {
        PromptKind::ALL.into_iter().flat_map(move |kind| {
            self.of_kind(kind)
                .iter()
                .map(move |spec| (kind, spec.as_str()))
        })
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

/// Sequence の子の要素が呼ぶ Session が、同じ実行木の中の前の呼び出しの会話を引き継ぐ範囲。
///
/// Sequence の子の要素に書く（[`SequenceChild::lifetime`]）。Session の宣言には書かない。
/// 同じ Session を複数の Sequence に置いた定義では、呼び出しごとに、その呼び出しの要素の値に従う。
/// 要素に `lifetime` を書けない呼び出しは、`Transient` として扱う。Fanout の子の Session と、単独の Session が
/// 当たる。
/// どの値でも、Node が終わるとプロセスを止める。会話を引き継ぐ呼び出しが始まったときにプロセスが
/// 居なければ、引き継ぐ会話でプロセスを起こす。
/// 作業場所は、この値では変わらない。会話を引き継ぐ呼び出しも、引き継がない呼び出しと同じ決め方の
/// 作業場所で動き、前の呼び出しの worktree は使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SessionLifetime {
    /// 呼び出しのたびに、新しい会話で始まる。
    #[default]
    Transient,
    /// 要素を持つ Sequence の同じ実行の中の、前の呼び出しの会話を引き継ぐ。その Sequence が実行し直されると、
    /// その実行の中の最初の呼び出しは、新しい会話で始まる。
    Scoped,
    /// 同じ実行木の中で、同じ Session を `Singleton` の要素から呼んだ、前の呼び出しの会話を引き継ぐ。
    /// 前の呼び出しの置き場所は問わない。親の Sequence が実行し直された後でも、別の Sequence に置いた
    /// 要素の呼び出しの後でも引き継ぐ。`Transient` か `Scoped` の要素の呼び出しの会話は引き継がない。
    Singleton,
}

impl SessionLifetime {
    /// 定義に書く値。
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::Scoped => "scoped",
            Self::Singleton => "singleton",
        }
    }

    /// この lifetime の要素の呼び出しが会話を引き継ぐ範囲に、同じ Session の定義の前の呼び出しが入るかを返す。
    ///
    /// `previous` は、前の呼び出しの要素の lifetime である。`same_sequence_execution` は、前の呼び出しが、
    /// 今回の呼び出しと同じ Sequence の同じ実行の中で始まったかである。
    /// - `Transient` は、どの呼び出しも範囲に入れない。
    /// - `Scoped` は、同じ Sequence の同じ実行の中の呼び出しだけを入れる。`previous` は見ない。1 つの
    ///   `children` に同じ名前は 1 回だけ書けるので、その呼び出しは今回と同じ要素の呼び出しである。
    /// - `Singleton` は、`previous` が `Singleton` の呼び出しだけを入れる。前の呼び出しの置き場所は問わず、
    ///   `same_sequence_execution` は見ない。`Transient` か `Scoped` の要素の呼び出しは、同じ Sequence の
    ///   同じ実行の中で始まっていても入れない。
    ///
    /// 会話を引き継ぐ範囲の規則は、ここだけが持つ。前の呼び出しがあるときに、その呼び出しについて呼ぶ。
    /// 会話を引き継ぐ lifetime かどうかは、[`Self::reuses_conversation`] が決める。
    pub fn inherits_from(self, previous: Self, same_sequence_execution: bool) -> bool {
        match self {
            Self::Transient => false,
            Self::Scoped => same_sequence_execution,
            Self::Singleton => previous == Self::Singleton,
        }
    }
}

impl SessionLifetime {
    /// この lifetime の要素の呼び出しが、会話を引き継ぐ呼び出しかを返す。
    ///
    /// `Scoped` と `Singleton` は真、`Transient` は偽である。前の呼び出しが範囲に入るか
    /// （[`Self::inherits_from`]）は表さない。真の lifetime でも、範囲に入る前の呼び出しが無ければ、
    /// 新しい会話で始まる。
    /// 呼び出しの NodeExecution の始まり方（`ConversationInheritance::for_call`、
    /// `ConversationInheritance::conforms_to`）と、引き継ぐ相手を探すか
    /// （`ExecutionTree::conversation_source`）と、解決済みの定義で範囲を持てる要素の検査が、この値で
    /// 分かれる。`ConversationInheritance::reuses_conversation` は、同じことを、始まった NodeExecution に
    /// ついて答える。
    pub fn reuses_conversation(self) -> bool {
        matches!(self, Self::Scoped | Self::Singleton)
    }
}

impl std::fmt::Display for SessionLifetime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 定義の `lifetime` に、`transient`、`scoped`、`singleton` のどれでもない値が書かれている。
/// 持つのは、書かれていた値である。
///
/// 文言は `invalid session lifetime '<値>'; expected one of: transient, scoped, singleton` である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSessionLifetime(pub String);

impl std::fmt::Display for InvalidSessionLifetime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "invalid session lifetime '{}'; expected one of: transient, scoped, singleton",
            self.0
        )
    }
}

impl std::error::Error for InvalidSessionLifetime {}

impl std::str::FromStr for SessionLifetime {
    type Err = InvalidSessionLifetime;

    /// 定義に書かれた値 `value` を読む。
    ///
    /// `transient`、`scoped`、`singleton` のどれでもない値は、[`InvalidSessionLifetime`] で失敗する。
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "transient" => Ok(Self::Transient),
            "scoped" => Ok(Self::Scoped),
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
    pub prompts: SessionPrompts,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for SessionSpec {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Claude,
            model: None,
            permission: None,
            prompts: SessionPrompts::default(),
        }
    }
}

/// Fanout の設定。kind block に書くのは `children` だけである。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FanoutSpec {
    pub children: Vec<FanoutChild>,
}

impl FanoutSpec {
    /// この Fanout の Artifact のキーの規則。
    pub fn artifact_keys(&self) -> FanoutArtifactKeys<'_> {
        FanoutArtifactKeys::new(
            self.children
                .iter()
                .map(|child| (child.name.as_str(), child.each.is_some())),
        )
    }

    pub fn child(&self, name: &str) -> Option<&FanoutChild> {
        self.children.iter().find(|child| child.name == name)
    }
}

/// Fanout の Artifact のキーの規則。
///
/// Fanout の Artifact は、子の Artifact を、`each` の有無によらず子の名前をキーにして持つ。
/// `each` を書いた子は、その下に、0 から始まる要素の番号を 10 進で書いた文字列をキーにして、
/// 回ごとの Artifact を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanoutArtifactKeys<'a> {
    children: Vec<(&'a str, bool)>,
}

impl<'a> FanoutArtifactKeys<'a> {
    /// 子の名前と、その子が `each` を書いたかの組を、children の順に受け取る。
    pub fn new(children: impl Iterator<Item = (&'a str, bool)>) -> Self {
        Self {
            children: children.collect(),
        }
    }

    /// 子の実行ごとの Artifact `artifacts` を集めて、Fanout の Artifact を作る。
    ///
    /// `artifacts` は、展開の座標と、その座標の実行の Artifact の組である。Artifact を出さなかった実行は
    /// None を渡し、その場所には null を置く。
    /// - `each` を書かない子は、子の名前のキーに、その子の Artifact を置く。
    /// - `each` を書いた子は、子の名前のキーに object を置き、その中に、要素の番号のキーで回ごとの
    ///   Artifact を置く。要素が 0 個の子は、空の object になる。
    ///
    /// children に無い位置の座標、`each` を書いた子の要素の番号を持たない座標、`each` を書かない子の
    /// 要素の番号を持つ座標が 1 つでもあれば None を返す。
    /// 予約キー `worktree` は、ここでは足さない。
    pub fn assemble(
        &self,
        artifacts: impl Iterator<Item = (FanoutSlot, Option<super::WorkflowValue>)>,
    ) -> Option<super::WorkflowValue> {
        use super::WorkflowValue as V;
        let mut fields = BTreeMap::new();
        for &(name, each) in &self.children {
            if each {
                fields.insert(name.to_owned(), V::Object(BTreeMap::new()));
            }
        }
        for (slot, value) in artifacts {
            let each = self.expands(slot.child_index)?;
            let name = self.children[slot.child_index].0;
            let value = value.unwrap_or(V::Null);
            match (each, slot.item_index) {
                (false, None) => {
                    fields.insert(name.to_owned(), value);
                }
                (true, Some(i)) => {
                    let V::Object(items) = fields.get_mut(name)? else {
                        return None;
                    };
                    items.insert(i.to_string(), value);
                }
                _ => return None,
            }
        }
        Some(V::Object(fields))
    }

    /// 子の名前のキー `key` から、children の中の位置を決める。子の名前でないキーは None を返す。
    pub fn child_index(&self, key: &str) -> Option<usize> {
        self.children.iter().position(|(name, _)| *name == key)
    }

    /// 位置 `child_index` の子が `each` を書いたかを返す。children に無い位置は None を返す。
    pub fn expands(&self, child_index: usize) -> Option<bool> {
        self.children.get(child_index).map(|(_, each)| *each)
    }
}

/// Fanout の子。`nodes` の Node への参照に、配線、要素ごとの指定、承認と隔離を付けたものである。
///
/// Node の置き場所である。同じ Node の名前を、複数の Sequence と Fanout の子に書ける。1 つの Fanout の
/// `children` には、同じ名前を 1 回だけ書ける。
#[derive(Debug, Clone, PartialEq)]
pub struct FanoutChild {
    /// 子にする Node の名前。
    pub name: String,
    /// `<パラメータ名>: <供給元>`。書いた順を保つ。
    pub inputs: Vec<(String, ValueRef)>,
    /// 要素ごとに動かす配列の参照。Fanout 自身の input か、その field を指す。
    /// 書いた子は配列の要素の数だけ動き、書かない子は 1 回動く。
    pub each: Option<ValueRef>,
    /// この要素の呼び出しが、本来の完了条件を満たした後に、人の承認を待つか。書いていなければ false である。
    pub approval: bool,
    /// この要素の呼び出しが、その呼び出しのために作る新しい worktree で動くか。書いていなければ false である。
    /// `each` を書いた子では、要素ごとの呼び出しが、それぞれ別の worktree で動く。
    pub isolated: bool,
}

impl FanoutChild {
    /// 配線も `each` も持たず、承認を待たず、親の実行の worktree で動く子を作る。
    pub fn reference(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            inputs: Vec::new(),
            each: None,
            approval: false,
            isolated: false,
        }
    }
}

/// Sequence の設定。常に children の先頭の子から始まる。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SequenceSpec {
    pub children: Vec<SequenceChild>,
}

impl SequenceSpec {
    /// 最初に動く子の名前。children の先頭である。
    pub fn first_child_name(&self) -> Option<&str> {
        self.children.first().map(|child| child.name.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&SequenceChild> {
        self.children.iter().find(|child| child.name == name)
    }
}

/// Sequence の子。`nodes` の Node への参照に、配線、辺、ループの上限、会話を引き継ぐ範囲、承認と隔離を
/// 付けたものである。
///
/// Node の置き場所である。同じ Node の名前を、複数の Sequence と Fanout の子に書ける。1 つの Sequence の
/// `children` には、同じ名前を 1 回だけ書ける。
#[derive(Debug, Clone, PartialEq)]
pub struct SequenceChild {
    /// 子にする Node の名前。
    pub name: String,
    /// `<パラメータ名>: <供給元>`。書いた順を保つ。
    pub inputs: Vec<(String, ValueRef)>,
    /// この子が完了した後の行き先の決め方。
    pub next: Next,
    /// この子を始められる回数の上限。
    pub loop_guard: Option<LoopGuard>,
    /// この要素が呼ぶ Session が、前の呼び出しの会話を引き継ぐ範囲。要素に書いていなければ None で、
    /// `Transient` と同じ範囲になる。
    /// 書けるのは、Session を指す要素だけである。Session でない Node を指す要素に書いた定義は、値が
    /// `transient` でも誤りになる（`validation::validate_all`）。書いたかどうかを検査で見分けるために、
    /// 書いていないことを None で表す。
    pub lifetime: Option<SessionLifetime>,
    /// この要素の呼び出しが、本来の完了条件を満たした後に、人の承認を待つか。書いていなければ false である。
    pub approval: bool,
    /// この要素の呼び出しが、その呼び出しのために作る新しい worktree で動くか。書いていなければ false である。
    pub isolated: bool,
}

/// 辺の行き先。Node か、Sequence の終わりである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// 行き先の Node の名前。その辺を書いた要素と同じ `children` に名前がある Node を指す。
    /// 同じ `children` に名前が無い Node を書いた定義は、検査で誤りになる（`validation::validate_all`）。
    Node(String),
    /// `exit`。Sequence を終え、その Sequence の Node を完了させる。
    Exit,
}

impl Target {
    /// 行き先が Node なら、その名前を返す。
    pub fn node(&self) -> Option<&str> {
        match self {
            Self::Node(name) => Some(name),
            Self::Exit => None,
        }
    }
}

/// Sequence の子が完了した後の行き先の決め方。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// 決まった行き先へ進む。
    To(Target),
    /// boolean の分岐。`check` の指す値が true なら `pass`、false か値が無ければ `fail` へ進む。
    Check {
        /// `<Node>.<field>` の参照。その子の Node の Artifact の boolean の field を指す。
        check: ValueRef,
        pass: Target,
        fail: Target,
    },
    /// enum の分岐。`on` の指す値に合う case があればその行き先、無いか値が無ければ `default` へ進む。
    Match {
        /// `match` に書いた `<Node>.<field>` の参照。その子の Node の Artifact の enum の field を指す。
        on: ValueRef,
        cases: BTreeMap<String, Target>,
        default: Target,
    },
}

impl Next {
    /// この辺が選びうる行き先を全件返す。順序は、`To` はその 1 つ、`Check` は `pass`、`fail`、
    /// `Match` は `cases` のキーの昇順の後に `default` である。
    pub fn targets(&self) -> Vec<&Target> {
        match self {
            Self::To(target) => vec![target],
            Self::Check { pass, fail, .. } => vec![pass, fail],
            Self::Match { cases, default, .. } => {
                cases.values().chain(std::iter::once(default)).collect()
            }
        }
    }
}

/// Sequence の子を始められる回数の上限と、上限に達したときの行き先。
///
/// その Sequence の 1 回の実行の中で、子の開始の回数が `max_iterations` に達していると、進行は
/// その子の代わりに `on_exhausted` へ進む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopGuard {
    pub max_iterations: std::num::NonZeroU32,
    pub on_exhausted: Target,
}

/// 定義に書いた、値への参照。`<名前>` か `<名前>.<field>...` の形の文字列を、書いたとおりに持つ。
///
/// 配線の供給元、`each`、`check`、`match` に使う。何を指すか（`request`、`item`、兄弟の Node の
/// Artifact、親のパラメータ）は、書いた場所で決まるので、検査と束縛のときに決める。
/// field path の段が識別子の規則に合うかも、検査のときに確かめる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueRef {
    raw: String,
}

impl ValueRef {
    pub fn new(raw: impl Into<String>) -> Self {
        Self { raw: raw.into() }
    }

    /// 定義に書かれた参照を受け付ける。空の参照は受け付けない。
    pub fn parse(raw: impl Into<String>) -> Result<Self, String> {
        let raw = raw.into();
        if raw.trim().is_empty() {
            return Err("reference must not be empty".to_string());
        }
        Ok(Self::new(raw))
    }

    pub fn field_path(&self) -> Option<FieldPath> {
        FieldPath::from_reference(&self.raw)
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

/// Node の Interface パラメータ。文字列（型なし）または `名前: Contract`（型あり）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputParam {
    pub name: String,
    pub contract: Option<String>,
}

/// 名前で書いた Node の定義。`nodes` に 1 回宣言する。
///
/// 持つのは、Node の Interface（`input`、`artifact`）と、種類ごとの設定である。承認を待つかと、新しい
/// worktree で動くかは持たない。どちらも、この Node を置いた要素（[`SequenceChild`]、[`FanoutChild`]）が
/// 持つ。1 つの定義を、複数の Sequence と Fanout の子に置ける。
/// 定義の書式と検査に使う。実行には `ResolvedNodeDefinition` を使う。
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(any(test, feature = "test-support"), derive(Default))]
pub struct NodeDefinition {
    pub name: String,
    pub kind: NodeKind,
    pub input: Vec<InputParam>,
}

impl NodeDefinition {
    /// この Node が宣言した Artifact の Contract 名を返す。
    ///
    /// 宣言できるのは Session と Command だけである。Sequence と Fanout は None を返す。
    pub fn artifact(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Command { artifact, .. } | NodeKind::Session { artifact, .. } => {
                artifact.as_deref()
            }
            NodeKind::Sequence(_) | NodeKind::Fanout(_) => None,
        }
    }

    pub fn kind_name(&self) -> NodeKindName {
        self.kind.name()
    }

    pub fn is_command(&self) -> bool {
        matches!(self.kind, NodeKind::Command { .. })
    }

    pub fn is_session(&self) -> bool {
        matches!(self.kind, NodeKind::Session { .. })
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

    /// Command が shell で実行する文字列。
    pub fn run(&self) -> Option<&str> {
        self.command_spec().map(|spec| spec.run.as_str())
    }

    pub fn command_spec(&self) -> Option<&CommandSpec> {
        match &self.kind {
            NodeKind::Command { spec, .. } => Some(spec),
            _ => None,
        }
    }

    pub fn session(&self) -> Option<&SessionSpec> {
        match &self.kind {
            NodeKind::Session { spec, .. } => Some(spec),
            _ => None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn session_mut(&mut self) -> Option<&mut SessionSpec> {
        match &mut self.kind {
            NodeKind::Session { spec, .. } => Some(spec),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkflowSourceFormat {
    #[default]
    Yaml,
    Lua,
}

#[cfg(test)]
#[path = "definition_test.rs"]
mod definition_tests;
