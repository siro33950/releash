//! workflow 定義の YAML の形と、domain の定義の型との変換。

use std::collections::{BTreeMap, BTreeSet};

use serde::de;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::fact_codec::{workflow_value_from_json, workflow_value_to_json};
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::value_objects::{
    is_reserved_node_name, ChildEntry, CommandSpec, EnvironmentVariableName, FacetRefs, FanoutSpec,
    InputParam, InputParameterRef, InputSourceRef, ItemsSource, NodeCompletion, NodeDefinition,
    NodeKind, NodeNamespace, Predicate, Rule, SchemaDef, SequenceSpec, SessionLifetime,
    SessionPermission, SessionSpec, WorkflowDefinitionContent, WorktreeMode, MAIN_ENTRY_NODE_NAME,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub failure: Option<crate::domain::failure::WorkFailure>,
    pub name: String,
    pub description: String,
    pub builtin: bool,
    pub is_running: bool,
    pub source_format: crate::domain::workflow::WorkflowSourceFormat,
}

/// workflow 定義の YAML の形。
#[derive(Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    rename = "WorkflowDefinitionContent",
    expecting = "struct WorkflowDefinitionContent"
)]
pub struct WorkflowDefinitionYaml {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub schemas: BTreeMap<String, SchemaDef>,
    #[serde(
        deserialize_with = "deserialize_node_catalog",
        serialize_with = "serialize_node_catalog"
    )]
    pub nodes: Vec<NodeDefinition>,
}

impl WorkflowDefinitionYaml {
    /// 読んだ定義を domain の定義の型にする。root node 名は `main` である。
    pub fn into_content(self) -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
            name: self.name,
            description: self.description,
            schemas: self.schemas,
            nodes: self.nodes,
            entry: MAIN_ENTRY_NODE_NAME.to_string(),
        }
    }
}

macro_rules! remote_serde {
    ($target:ty, $shadow:ident) => {
        impl Serialize for $target {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                $shadow::serialize(self, serializer)
            }
        }
        impl<'de> Deserialize<'de> for $target {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $shadow::deserialize(deserializer)
            }
        }
    };
}

macro_rules! remote_serialize {
    ($target:ty, $shadow:ident) => {
        impl Serialize for $target {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                $shadow::serialize(self, serializer)
            }
        }
    };
}

impl Serialize for EnvironmentVariableName {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for EnvironmentVariableName {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::new(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

impl Serialize for InputParameterRef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.as_string())
    }
}

impl<'de> Deserialize<'de> for InputParameterRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::new(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

impl Serialize for SchemaDef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        schema_def_to_json(self).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SchemaDef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        schema_def_from_json(&Value::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

/// `schemas:` に書いた schema の値を `SchemaDef` にする。
///
/// scalar の `"string"` は enum を持たない String の schema になる。
/// それ以外は `type` を持つ Object で、type ごとに使える keyword だけを受け付ける。
/// 受け付けない形のときは、理由の文言を `Err` で返す。
pub(crate) fn schema_def_from_json(value: &Value) -> Result<SchemaDef, String> {
    if let Some(scalar) = value.as_str() {
        if scalar == "string" {
            return Ok(SchemaDef::String { r#enum: None });
        }
        return Err(format!(
            "scalar schema supports only 'string', got '{scalar}'"
        ));
    }

    let object = value
        .as_object()
        .ok_or_else(|| "schema must be an object or scalar 'string'".to_string())?;
    let schema_type = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "schema.type must be a string".to_string())?;

    match schema_type {
        "object" => {
            reject_schema_keywords(
                object,
                &["type", "properties", "required"],
                "object schema supports only properties and required",
            )?;
            let properties = match object.get("properties") {
                Some(value) => value
                    .as_object()
                    .ok_or_else(|| "properties must be an object".to_string())?
                    .iter()
                    .map(|(field, schema)| {
                        schema_def_from_json(schema)
                            .map(|schema| (field.clone(), schema))
                            .map_err(|reason| format!("properties.{field}: {reason}"))
                    })
                    .collect::<Result<BTreeMap<_, _>, _>>()?,
                None => BTreeMap::new(),
            };
            let required = match object.get("required") {
                Some(value) => parse_string_array(value, "required")?.into_iter().collect(),
                None => BTreeSet::new(),
            };
            Ok(SchemaDef::Object {
                properties,
                required,
            })
        }
        "array" => {
            reject_schema_keywords(
                object,
                &["type", "items"],
                "array schema supports only items",
            )?;
            object
                .get("items")
                .and_then(Value::as_str)
                .and_then(SchemaDef::array_of)
                .ok_or_else(|| "array.items must be a non-empty Contract name".to_string())
        }
        "string" => {
            reject_schema_keywords(
                object,
                &["type", "enum"],
                "string schema supports only enum",
            )?;
            let r#enum = object
                .get("enum")
                .map(|value| parse_string_array(value, "enum"))
                .transpose()?;
            Ok(SchemaDef::String { r#enum })
        }
        "boolean" | "integer" | "number" => {
            reject_schema_keywords(
                object,
                &["type"],
                "boolean, integer, and number schemas do not support extra keywords",
            )?;
            Ok(match schema_type {
                "boolean" => SchemaDef::Boolean,
                "integer" => SchemaDef::Integer,
                _ => SchemaDef::Number,
            })
        }
        other => Err(format!("unsupported schema type '{other}'")),
    }
}

/// `SchemaDef` を、`schemas:` に書く schema の値にする。`schema_def_from_json` の逆である。
///
/// enum を持たない String は scalar の `"string"` にする。
/// Object の `properties` と `required` は空のとき書かない。
fn schema_def_to_json(schema: &SchemaDef) -> Value {
    match schema {
        SchemaDef::Object {
            properties,
            required,
        } => {
            let mut object = serde_json::Map::new();
            object.insert("type".to_string(), Value::String("object".to_string()));
            if !properties.is_empty() {
                object.insert(
                    "properties".to_string(),
                    Value::Object(
                        properties
                            .iter()
                            .map(|(field, schema)| (field.clone(), schema_def_to_json(schema)))
                            .collect(),
                    ),
                );
            }
            if !required.is_empty() {
                object.insert(
                    "required".to_string(),
                    Value::Array(required.iter().cloned().map(Value::String).collect()),
                );
            }
            Value::Object(object)
        }
        SchemaDef::Array { items } => serde_json::json!({ "type": "array", "items": items }),
        SchemaDef::String { r#enum: None } => Value::String("string".to_string()),
        SchemaDef::String {
            r#enum: Some(values),
        } => serde_json::json!({ "type": "string", "enum": values }),
        SchemaDef::Boolean => serde_json::json!({ "type": "boolean" }),
        SchemaDef::Integer => serde_json::json!({ "type": "integer" }),
        SchemaDef::Number => serde_json::json!({ "type": "number" }),
    }
}

fn reject_schema_keywords(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    message: &str,
) -> Result<(), String> {
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(message.to_string());
    }
    Ok(())
}

fn parse_string_array(value: &Value, field: &str) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{field} must be an array"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(ToOwned::to_owned)
                .ok_or_else(|| format!("{field} entries must be strings"))
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "CommandSpec", rename = "CommandSpec", deny_unknown_fields)]
struct CommandSpecDef {
    command: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<EnvironmentVariableName, InputParameterRef>,
}
remote_serde!(CommandSpec, CommandSpecDef);

#[derive(Serialize, Deserialize)]
#[serde(remote = "FacetRefs", rename = "FacetRefs", deny_unknown_fields)]
struct FacetRefsDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    policy: Option<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_one_or_many_strings",
        serialize_with = "serialize_one_or_many_strings",
        skip_serializing_if = "Vec::is_empty"
    )]
    knowledge: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instruction: Option<String>,
}
remote_serde!(FacetRefs, FacetRefsDef);

impl Serialize for SessionPermission {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SessionPermission {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer)?
            .parse()
            .map_err(de::Error::custom)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionSpec", rename = "SessionSpec", deny_unknown_fields)]
struct SessionSpecDef {
    #[serde(
        deserialize_with = "deserialize_provider_kind",
        serialize_with = "serialize_provider_kind"
    )]
    provider: ProviderKind,
    /// provider CLI へそのまま渡す model 指定。値域は provider CLI が定める。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission: Option<SessionPermission>,
    #[serde(
        default,
        skip_serializing_if = "transient_session",
        deserialize_with = "deserialize_session_lifetime",
        serialize_with = "serialize_session_lifetime"
    )]
    lifetime: SessionLifetime,
    #[serde(default, skip_serializing_if = "FacetRefs::is_empty")]
    facets: FacetRefs,
}
remote_serde!(SessionSpec, SessionSpecDef);

fn transient_session(value: &SessionLifetime) -> bool {
    *value == SessionLifetime::Transient
}

fn deserialize_session_lifetime<'de, D>(deserializer: D) -> Result<SessionLifetime, D::Error>
where
    D: Deserializer<'de>,
{
    String::deserialize(deserializer)?
        .parse()
        .map_err(serde::de::Error::custom)
}

fn serialize_session_lifetime<S>(
    lifetime: &SessionLifetime,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(lifetime.as_str())
}

fn deserialize_provider_kind<'de, D>(deserializer: D) -> Result<ProviderKind, D::Error>
where
    D: Deserializer<'de>,
{
    match String::deserialize(deserializer)?.as_str() {
        "claude" => Ok(ProviderKind::Claude),
        "codex" => Ok(ProviderKind::Codex),
        value => Err(de::Error::unknown_variant(value, &["claude", "codex"])),
    }
}

fn serialize_provider_kind<S>(provider: &ProviderKind, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    serializer.serialize_str(match provider {
        ProviderKind::Claude => "claude",
        ProviderKind::Codex => "codex",
    })
}

/// fanout 合成子。children は sequence と同形式の children エントリのリスト。
#[derive(Serialize)]
#[serde(remote = "FanoutSpec", rename = "FanoutSpec")]
struct FanoutSpecDef {
    children: Vec<ChildEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<ItemsSource>,
}
remote_serialize!(FanoutSpec, FanoutSpecDef);

/// sequence 合成子。children エントリの並びが隣接辺（rules 省略時の既定辺）を定める。
#[derive(Serialize)]
#[serde(remote = "SequenceSpec", rename = "SequenceSpec")]
struct SequenceSpecDef {
    /// 開始 node（children のエントリ名）。省略時はリスト先頭。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entry: Option<String>,
    children: Vec<ChildEntry>,
}
remote_serialize!(SequenceSpec, SequenceSpecDef);

impl Serialize for ChildEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if !self.has_treatment() {
            return serializer.serialize_str(&self.name);
        }
        struct Treatment<'a>(&'a ChildEntry);
        impl Serialize for Treatment<'_> {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: Serializer,
            {
                let mut map = serializer.serialize_map(None)?;
                if !self.0.inputs.is_empty() {
                    map.serialize_entry("inputs", &InputsMap(&self.0.inputs))?;
                }
                if let Some(rules) = &self.0.rules {
                    map.serialize_entry("rules", rules)?;
                }
                map.end()
            }
        }
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(&self.name, &Treatment(self))?;
        map.end()
    }
}

pub(super) struct InputsMap<'a>(pub(super) &'a [(String, InputSourceRef)]);

impl Serialize for InputsMap<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (parameter, source) in self.0 {
            map.serialize_entry(parameter, source)?;
        }
        map.end()
    }
}

impl Serialize for InputSourceRef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if self.is_synthesized_node_artifact() {
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_entry("node_artifact", self.raw())?;
            map.end()
        } else {
            serializer.serialize_str(self.raw())
        }
    }
}

impl<'de> Deserialize<'de> for InputSourceRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::parse(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawOneOrManyStrings {
    One(String),
    Many(Vec<String>),
}

fn deserialize_one_or_many_strings<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    match RawOneOrManyStrings::deserialize(deserializer)? {
        RawOneOrManyStrings::One(value) => Ok(vec![value]),
        RawOneOrManyStrings::Many(values) => Ok(values),
    }
}

fn serialize_one_or_many_strings<S>(values: &[String], serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    match values {
        [value] => serializer.serialize_str(value),
        values => values.serialize(serializer),
    }
}

impl<'de> Deserialize<'de> for ItemsSource {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawItemsSource {
            Literal(Vec<Value>),
            ArtifactField(String),
        }

        match RawItemsSource::deserialize(deserializer)? {
            RawItemsSource::Literal(items) => Ok(Self::Literal(
                items.into_iter().map(workflow_value_from_json).collect(),
            )),
            RawItemsSource::ArtifactField(value) => {
                Self::artifact_field(&value).map_err(de::Error::custom)
            }
        }
    }
}

impl Serialize for ItemsSource {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Literal(items) => items
                .iter()
                .map(workflow_value_to_json)
                .collect::<Vec<_>>()
                .serialize(serializer),
            Self::ArtifactField { node, field_path } => {
                serializer.serialize_str(&format!("{node}.{}", field_path.as_string()))
            }
        }
    }
}

impl<'de> Deserialize<'de> for InputParam {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawInputParam {
            Name(String),
            Typed(BTreeMap<String, String>),
        }

        match RawInputParam::deserialize(deserializer)? {
            RawInputParam::Name(name) => Ok(Self {
                name,
                contract: None,
            }),
            RawInputParam::Typed(map) => {
                let mut entries = map.into_iter();
                match (entries.next(), entries.next()) {
                    (Some((name, contract)), None) => Ok(Self {
                        name,
                        contract: Some(contract),
                    }),
                    _ => Err(de::Error::custom(
                        "input entry must be a parameter name or a single `<name>: <Contract>` pair",
                    )),
                }
            }
        }
    }
}

impl Serialize for InputParam {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match &self.contract {
            None => serializer.serialize_str(&self.name),
            Some(contract) => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(&self.name, contract)?;
                map.end()
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    remote = "WorktreeMode",
    rename = "WorktreeMode",
    rename_all = "snake_case"
)]
enum WorktreeModeDef {
    Shared,
    Isolated,
}
remote_serde!(WorktreeMode, WorktreeModeDef);

/// nodes マップの値（node 名は親マップのキー）。配線（inputs / rules）は持たない。
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNodeBody {
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    env: Option<BTreeMap<EnvironmentVariableName, InputParameterRef>>,
    #[serde(default)]
    session: Option<SessionSpec>,
    #[serde(default)]
    fanout: Option<RawFanoutSpec>,
    #[serde(default)]
    sequence: Option<RawSequenceSpec>,
    #[serde(default)]
    artifact: Option<String>,
    #[serde(default)]
    input: Vec<InputParam>,
    #[serde(default)]
    completion: NodeCompletion,
    #[serde(default, deserialize_with = "deserialize_worktree_mode")]
    worktree: Option<WorktreeMode>,
}

fn deserialize_worktree_mode<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WorktreeMode>, D::Error> {
    WorktreeMode::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFanoutSpec {
    children: Vec<RawChildElement>,
    #[serde(default)]
    items: Option<ItemsSource>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSequenceSpec {
    #[serde(default)]
    entry: Option<String>,
    children: Vec<RawChildElement>,
}

/// children リスト要素の4形式（①文字列参照 / ②名前+扱い / ③インライン宣言 / ④無名）。
#[derive(Debug, Clone)]
enum RawChildElement {
    Reference(String),
    Entry {
        name: Option<String>,
        body: Box<RawChildBody>,
    },
}

/// children エントリの本体。node 系フィールド（カタログへ分配）と
/// 扱い系フィールド（inputs / rules。エントリに残る）を併せて受ける。
#[derive(Debug, Clone, Default)]
struct RawChildBody {
    node: RawNodeBody,
    inputs: Option<Vec<(String, InputSourceRef)>>,
    rules: Option<Vec<Rule>>,
    // input / completion は RawNodeBody 側の既定値と区別できないため、
    // 重複キー検出は観測フラグで行う（serde_json 直接経路では上流に
    // 重複キー拒否が無く、この関数が唯一の防御になる）。
    input_seen: bool,
    completion_seen: bool,
}

impl RawChildBody {
    fn has_kind(&self) -> bool {
        self.node.command.is_some()
            || self.node.session.is_some()
            || self.node.fanout.is_some()
            || self.node.sequence.is_some()
    }

    fn has_node_fields(&self) -> bool {
        self.node.env.is_some()
            || self.node.artifact.is_some()
            || !self.node.input.is_empty()
            || self.node.completion != NodeCompletion::default()
            || self.node.worktree.is_some()
    }
}

fn apply_child_body_field<'de, A>(
    body: &mut RawChildBody,
    key: &str,
    map: &mut A,
) -> Result<(), A::Error>
where
    A: de::MapAccess<'de>,
{
    fn set_once<'de, A, T>(map: &mut A, slot: &mut Option<T>, key: &str) -> Result<(), A::Error>
    where
        A: de::MapAccess<'de>,
        T: Deserialize<'de>,
    {
        if slot.is_some() {
            return Err(de::Error::custom(format!("duplicate field `{key}`")));
        }
        *slot = Some(map.next_value()?);
        Ok(())
    }

    match key {
        "command" => set_once(map, &mut body.node.command, key),
        "env" => set_once(map, &mut body.node.env, key),
        "session" => set_once(map, &mut body.node.session, key),
        "fanout" => set_once(map, &mut body.node.fanout, key),
        "sequence" => set_once(map, &mut body.node.sequence, key),
        "artifact" => set_once(map, &mut body.node.artifact, key),
        "worktree" => set_once(map, &mut body.node.worktree, key),
        "input" => {
            if body.input_seen {
                return Err(de::Error::custom("duplicate field `input`"));
            }
            body.input_seen = true;
            body.node.input = map.next_value()?;
            Ok(())
        }
        "completion" => {
            if body.completion_seen {
                return Err(de::Error::custom("duplicate field `completion`"));
            }
            body.completion_seen = true;
            body.node.completion = map.next_value()?;
            Ok(())
        }
        "inputs" => {
            if body.inputs.is_some() {
                return Err(de::Error::custom("duplicate field `inputs`"));
            }
            body.inputs = Some(map.next_value_seed(InputsMapSeed::Source)?);
            Ok(())
        }
        "rules" => set_once(map, &mut body.rules, key),
        unknown => Err(de::Error::custom(format!(
            "unknown field `{unknown}` in children entry"
        ))),
    }
}

pub(super) enum InputsMapSeed {
    Source,
    DelegateSnapshot,
}

impl<'de> de::DeserializeSeed<'de> for InputsMapSeed {
    type Value = Vec<(String, InputSourceRef)>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct InputsVisitor(InputsMapSeed);

        impl<'de> de::Visitor<'de> for InputsVisitor {
            type Value = Vec<(String, InputSourceRef)>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a mapping of parameter name to input source")
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut entries: Vec<(String, InputSourceRef)> = Vec::new();
                while let Some(parameter) = access.next_key::<String>()? {
                    let source = match self.0 {
                        InputsMapSeed::Source => access.next_value::<InputSourceRef>()?,
                        InputsMapSeed::DelegateSnapshot => {
                            let value = access.next_value::<Value>()?;
                            if let Some(map) = value.as_object() {
                                let raw = map
                                    .get("node_artifact")
                                    .and_then(Value::as_str)
                                    .filter(|_| map.len() == 1)
                                    .ok_or_else(|| {
                                        de::Error::custom("invalid node Artifact source snapshot")
                                    })?;
                                let source = InputSourceRef::node_artifact(raw);
                                if !source.is_synthesized_node_artifact()
                                    || source.field_path().is_none()
                                {
                                    return Err(de::Error::custom(
                                        "invalid synthesized node Artifact source snapshot",
                                    ));
                                }
                                source
                            } else {
                                InputSourceRef::deserialize(value).map_err(de::Error::custom)?
                            }
                        }
                    };
                    if entries.iter().any(|(existing, _)| *existing == parameter) {
                        return Err(de::Error::custom(format!(
                            "inputs parameter '{parameter}' is duplicated"
                        )));
                    }
                    entries.push((parameter, source));
                }
                Ok(entries)
            }
        }

        deserializer.deserialize_map(InputsVisitor(self))
    }
}

impl<'de> Deserialize<'de> for RawChildBody {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BodyVisitor;

        impl<'de> de::Visitor<'de> for BodyVisitor {
            type Value = RawChildBody;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a children entry body mapping")
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let mut body = RawChildBody::default();
                while let Some(key) = access.next_key::<String>()? {
                    apply_child_body_field(&mut body, &key, &mut access)?;
                }
                Ok(body)
            }
        }

        deserializer.deserialize_map(BodyVisitor)
    }
}

impl<'de> Deserialize<'de> for RawChildElement {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ElementVisitor;

        impl<'de> de::Visitor<'de> for ElementVisitor {
            type Value = RawChildElement;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a node name or a children entry mapping")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Ok(RawChildElement::Reference(value.to_string()))
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: de::MapAccess<'de>,
            {
                let Some(first_key) = access.next_key::<String>()? else {
                    return Err(de::Error::custom("children entry must not be empty"));
                };
                if is_reserved_node_name(&first_key) {
                    // ④ 無名エントリ: 予約語キー始まりのマップ全体が本体。
                    let mut body = RawChildBody::default();
                    apply_child_body_field(&mut body, &first_key, &mut access)?;
                    while let Some(key) = access.next_key::<String>()? {
                        apply_child_body_field(&mut body, &key, &mut access)?;
                    }
                    Ok(RawChildElement::Entry {
                        name: None,
                        body: Box::new(body),
                    })
                } else {
                    // ②③ 名前付きエントリ: 単一の名前キーの値が本体。
                    let body = access.next_value::<RawChildBody>()?;
                    if access.next_key::<de::IgnoredAny>()?.is_some() {
                        return Err(de::Error::custom(format!(
                            "children entry '{first_key}' must be the only key in its mapping"
                        )));
                    }
                    Ok(RawChildElement::Entry {
                        name: Some(first_key),
                        body: Box::new(body),
                    })
                }
            }
        }

        deserializer.deserialize_any(ElementVisitor)
    }
}

/// 正規化の作業状態。単一名前空間の登録簿と、カタログへ追記するインライン宣言。
struct CatalogNormalizer {
    namespace: NodeNamespace,
    inline_nodes: Vec<NodeDefinition>,
}

impl CatalogNormalizer {
    fn register<E>(&mut self, name: &str) -> Result<(), E>
    where
        E: de::Error,
    {
        self.namespace.register(name).map(|_| ()).map_err(E::custom)
    }

    fn normalize_children<E>(
        &mut self,
        owner: &str,
        elements: Vec<RawChildElement>,
    ) -> Result<Vec<ChildEntry>, E>
    where
        E: de::Error,
    {
        let mut children = Vec::with_capacity(elements.len());
        for (index, element) in elements.into_iter().enumerate() {
            match element {
                RawChildElement::Reference(name) => children.push(ChildEntry::reference(name)),
                RawChildElement::Entry { name, body } => {
                    let has_kind = body.has_kind();
                    let RawChildBody {
                        node,
                        inputs,
                        rules,
                        ..
                    } = *body;
                    let entry_name = match (&name, has_kind) {
                        // ② 参照 + 扱い: node 系フィールドは書けない。
                        (Some(reference_name), false) => {
                            let placeholder = RawChildBody {
                                node: node.clone(),
                                ..RawChildBody::default()
                            };
                            if placeholder.has_node_fields() {
                                return Err(E::custom(format!(
                                    "children entry '{reference_name}' without a kind block can only declare inputs and rules"
                                )));
                            }
                            reference_name.clone()
                        }
                        // ③ インライン宣言: 単一名前空間へ登録し参照へ正規化。
                        (Some(inline_name), true) => {
                            self.register(inline_name)?;
                            let node_definition =
                                self.raw_body_to_node(inline_name.clone(), node)?;
                            self.inline_nodes.push(node_definition);
                            inline_name.clone()
                        }
                        // ④ 無名エントリ: 合成内部名を生成して登録。
                        (None, true) => {
                            let synthesized = self
                                .namespace
                                .register_synthesized(owner, index)
                                .map_err(E::custom)?;
                            let node_definition =
                                self.raw_body_to_node(synthesized.clone(), node)?;
                            self.inline_nodes.push(node_definition);
                            synthesized
                        }
                        (None, false) => {
                            return Err(E::custom(format!(
                                "children entry of '{owner}' must contain a kind block or reference a catalog node by name"
                            )));
                        }
                    };
                    children.push(ChildEntry {
                        name: entry_name,
                        inputs: inputs.unwrap_or_default(),
                        rules,
                    });
                }
            }
        }
        Ok(children)
    }

    fn raw_body_to_node<E>(&mut self, name: String, body: RawNodeBody) -> Result<NodeDefinition, E>
    where
        E: de::Error,
    {
        let kind_count = body.command.is_some() as usize
            + body.session.is_some() as usize
            + body.fanout.is_some() as usize
            + body.sequence.is_some() as usize;
        if kind_count != 1 {
            return Err(E::custom(format!(
                "node '{name}' must contain exactly one kind block: command, session, fanout, or sequence"
            )));
        }
        let kind = if let Some(command) = body.command {
            NodeKind::Command(CommandSpec {
                command,
                env: body.env.unwrap_or_default(),
            })
        } else if let Some(session) = body.session {
            if body.env.is_some() {
                return Err(E::custom("env can only be declared by command nodes"));
            }
            NodeKind::Session(session)
        } else if let Some(fanout) = body.fanout {
            if body.env.is_some() {
                return Err(E::custom("env can only be declared by command nodes"));
            }
            NodeKind::Fanout(FanoutSpec {
                children: self.normalize_children(&name, fanout.children)?,
                items: fanout.items,
            })
        } else if let Some(sequence) = body.sequence {
            if body.env.is_some() {
                return Err(E::custom("env can only be declared by command nodes"));
            }
            NodeKind::Sequence(SequenceSpec {
                entry: sequence.entry,
                children: self.normalize_children(&name, sequence.children)?,
            })
        } else {
            unreachable!("kind_count checked above")
        };
        Ok(NodeDefinition {
            name,
            kind,
            artifact: body.artifact,
            input: body.input,
            completion: body.completion,
            worktree: body.worktree,
        })
    }
}

fn deserialize_node_catalog<'de, D>(deserializer: D) -> Result<Vec<NodeDefinition>, D::Error>
where
    D: Deserializer<'de>,
{
    struct CatalogVisitor;

    impl<'de> de::Visitor<'de> for CatalogVisitor {
        type Value = Vec<NodeDefinition>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a mapping of node name to node definition")
        }

        fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
        where
            A: de::MapAccess<'de>,
        {
            let mut raw_nodes: Vec<(String, RawNodeBody)> = Vec::new();
            let mut namespace = NodeNamespace::default();
            while let Some((name, body)) = access.next_entry::<String, RawNodeBody>()? {
                namespace
                    .register(name.clone())
                    .map_err(de::Error::custom)?;
                raw_nodes.push((name, body));
            }

            // 正規化: カタログ + 参照へ。インライン宣言・無名エントリは
            // 単一名前空間へ登録され、宣言順にカタログ末尾へ並ぶ。
            let mut normalizer = CatalogNormalizer {
                namespace,
                inline_nodes: Vec::new(),
            };
            let mut nodes = Vec::with_capacity(raw_nodes.len());
            for (name, body) in raw_nodes {
                nodes.push(normalizer.raw_body_to_node(name, body)?);
            }
            nodes.extend(normalizer.inline_nodes);
            Ok(nodes)
        }
    }

    deserializer.deserialize_map(CatalogVisitor)
}

fn serialize_node_catalog<S>(nodes: &[NodeDefinition], serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    let mut map = serializer.serialize_map(Some(nodes.len()))?;
    for node in nodes {
        map.serialize_entry(&node.name, node)?;
    }
    map.end()
}

impl Serialize for NodeDefinition {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        match &self.kind {
            NodeKind::Command(spec) => {
                map.serialize_entry("command", &spec.command)?;
                if !spec.env.is_empty() {
                    map.serialize_entry("env", &spec.env)?;
                }
            }
            NodeKind::Session(spec) => map.serialize_entry("session", spec)?,
            NodeKind::Fanout(spec) => map.serialize_entry("fanout", spec)?,
            NodeKind::Sequence(spec) => map.serialize_entry("sequence", spec)?,
        }
        if !self.input.is_empty() {
            map.serialize_entry("input", &self.input)?;
        }
        serialize_option(&mut map, "artifact", &self.artifact)?;
        if !self.completion.is_empty() {
            map.serialize_entry("completion", &self.completion)?;
        }
        serialize_option(&mut map, "worktree", &self.worktree)?;
        map.end()
    }
}

fn serialize_option<M, T>(map: &mut M, key: &'static str, value: &Option<T>) -> Result<(), M::Error>
where
    M: SerializeMap,
    T: Serialize,
{
    if let Some(value) = value {
        map.serialize_entry(key, value)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct WhenRule {
    on: Predicate<String>,
    then: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SwitchRule {
    on: String,
    cases: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct LoopGuardRule {
    max_iterations: u32,
    on_exhausted: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    #[serde(default)]
    when: Option<WhenRule>,
    #[serde(default)]
    switch: Option<SwitchRule>,
    #[serde(default)]
    loop_guard: Option<LoopGuardRule>,
    #[serde(default)]
    next: Option<String>,
}

impl<'de> Deserialize<'de> for Rule {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawRule::deserialize(deserializer)?;
        let discriminator_count = raw.when.is_some() as usize
            + raw.switch.is_some() as usize
            + raw.loop_guard.is_some() as usize;
        match (raw.when, raw.switch, raw.loop_guard, raw.next) {
            (Some(when), None, None, Some(next)) => Ok(Self::When {
                on: when.on,
                then: when.then,
                next,
            }),
            (Some(_), None, None, None) => {
                Err(de::Error::custom("when rule requires sibling next"))
            }
            (None, Some(switch), None, next) => Ok(Self::Switch {
                on: switch.on,
                cases: switch.cases,
                next,
            }),
            (None, None, Some(loop_guard), None) => Ok(Self::LoopGuard {
                max_iterations: loop_guard.max_iterations,
                on_exhausted: loop_guard.on_exhausted,
            }),
            (None, None, None, Some(next)) => Ok(Self::Next(next)),
            (None, None, Some(_), Some(_)) => {
                Err(de::Error::custom("loop_guard rule cannot include next"))
            }
            (None, None, None, None) => Err(de::Error::custom(
                "rule must contain one of when, switch, loop_guard, or next",
            )),
            _ if discriminator_count > 1 => Err(de::Error::custom(
                "rule discriminator keys when, switch, and loop_guard are mutually exclusive",
            )),
            _ => Err(de::Error::custom("invalid rule shape")),
        }
    }
}

impl Serialize for Rule {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = serializer.serialize_map(None)?;
        match self {
            Self::When { on, then, next } => {
                map.serialize_entry(
                    "when",
                    &WhenRule {
                        on: on.clone(),
                        then: then.clone(),
                    },
                )?;
                map.serialize_entry("next", next)?;
            }
            Self::Switch { on, cases, next } => {
                map.serialize_entry(
                    "switch",
                    &SwitchRule {
                        on: on.clone(),
                        cases: cases.clone(),
                    },
                )?;
                serialize_option(&mut map, "next", next)?;
            }
            Self::LoopGuard {
                max_iterations,
                on_exhausted,
            } => {
                map.serialize_entry(
                    "loop_guard",
                    &LoopGuardRule {
                        max_iterations: *max_iterations,
                        on_exhausted: on_exhausted.clone(),
                    },
                )?;
            }
            Self::Next(next) => {
                map.serialize_entry("next", next)?;
            }
        }
        map.end()
    }
}

#[cfg(test)]
#[path = "schema_test.rs"]
mod schema_tests;
