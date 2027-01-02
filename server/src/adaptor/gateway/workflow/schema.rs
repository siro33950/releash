//! workflow 定義の YAML の形と、domain の定義の型との変換。

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::workflow::{EnvironmentVariableName, EnvironmentVariableNameError};
use serde::de;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::value_objects::{
    CommandSpec, InputParam, InputParameterRef, NodeDefinition, SchemaDef, SessionPermission,
    SessionPrompts, SessionSpec, ValueRef, WorkflowDefinitionContent, MAIN_ENTRY_NODE_NAME,
};

/// workflow 定義の YAML の形。
#[derive(Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    rename = "WorkflowDefinitionContent",
    expecting = "struct WorkflowDefinitionContent"
)]
pub struct WorkflowDefinitionYaml {
    #[serde(skip)]
    pub name: String,
    #[serde(deserialize_with = "description")]
    pub description: String,
    #[serde(
        default,
        deserialize_with = "deserialize_schemas",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub schemas: BTreeMap<String, SchemaDef>,
    #[serde(
        deserialize_with = "deserialize_node_catalog",
        serialize_with = "serialize_node_catalog"
    )]
    pub nodes: Vec<NodeDefinition>,
}

fn deserialize_schemas<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<BTreeMap<String, SchemaDef>, D::Error> {
    let entries: Vec<(String, Value)> = ordered(d)?;
    entries
        .into_iter()
        .map(|(name, value)| {
            let schema = schema_def_from_json(&value).map_err(|error| {
                let (path, message) = match error {
                    SchemaError::Unknown { key, path, .. } => {
                        (path, format!("unknown field `{key}`"))
                    }
                    SchemaError::Missing { key, path } => (path, format!("missing field `{key}`")),
                    SchemaError::Invalid { path, reason } => (path, reason),
                };
                let mut field = format!("schemas.{name}");
                if !path.is_empty() {
                    field.push('.');
                    field.push_str(&path);
                }
                de::Error::custom(Location::Field(field).attach(message))
            })?;
            Ok((name, schema))
        })
        .collect()
}

fn description<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    decode(Value::deserialize(d)?).map_err(de::Error::custom)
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
        Self::new(String::deserialize(deserializer)?)
            .map_err(|e: EnvironmentVariableNameError| de::Error::custom(e))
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
        schema_def_from_json(&Value::deserialize(deserializer)?).map_err(|error| match error {
            SchemaError::Unknown { key, .. } => de::Error::unknown_field(&key, &[]),
            SchemaError::Missing { key, .. } => de::Error::missing_field(key),
            SchemaError::Invalid { reason, .. } => de::Error::custom(reason),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SchemaError {
    #[error("{message}")]
    Unknown {
        key: String,
        path: String,
        message: String,
    },
    #[error("missing field `{key}`")]
    Missing { key: &'static str, path: String },
    #[error("{reason}")]
    Invalid { path: String, reason: String },
}
impl SchemaError {
    fn invalid(path: &str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            path: path.into(),
            reason: reason.into(),
        }
    }
    fn in_property(mut self, field: &str) -> Self {
        let path = match &mut self {
            Self::Invalid { path, reason } => {
                *reason = format!("properties.{field}: {reason}");
                path
            }
            Self::Unknown { path, .. } | Self::Missing { path, .. } => path,
        };
        if path.is_empty() {
            *path = format!("properties.{field}");
        } else {
            *path = format!("properties.{field}.{path}");
        }
        self
    }
}

/// `schemas:` に書いた schema の値を `SchemaDef` にする。
///
/// scalar の `"string"` は enum を持たない String の schema になる。
/// それ以外は `type` を持つ Object で、type ごとに使える keyword だけを受け付ける。
/// 受け付けない形のときは、理由の文言を `Err` で返す。
pub(crate) fn schema_def_from_json(value: &Value) -> Result<SchemaDef, SchemaError> {
    if let Some(scalar) = value.as_str() {
        if scalar == "string" {
            return Ok(SchemaDef::String { r#enum: None });
        }
        return Err(SchemaError::invalid(
            "",
            format!("scalar schema supports only 'string', got '{scalar}'"),
        ));
    }

    let object = value
        .as_object()
        .ok_or_else(|| SchemaError::invalid("", "schema must be an object or scalar 'string'"))?;
    let schema_type = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| SchemaError::invalid("type", "schema.type must be a string"))?;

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
                    .ok_or_else(|| {
                        SchemaError::invalid("properties", "properties must be an object")
                    })?
                    .iter()
                    .map(|(field, schema)| {
                        schema_def_from_json(schema)
                            .map(|schema| (field.clone(), schema))
                            .map_err(|error| error.in_property(field))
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
                .ok_or_else(|| SchemaError::Missing {
                    key: "items",
                    path: "items".into(),
                })?
                .as_str()
                .and_then(SchemaDef::array_of)
                .ok_or_else(|| {
                    SchemaError::invalid("items", "array.items must be a non-empty Contract name")
                })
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
        other => Err(SchemaError::invalid(
            "type",
            format!("unsupported schema type '{other}'"),
        )),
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
) -> Result<(), SchemaError> {
    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(SchemaError::Unknown {
            key: key.clone(),
            path: key.clone(),
            message: message.into(),
        });
    }
    Ok(())
}

fn parse_string_array(value: &Value, field: &str) -> Result<Vec<String>, SchemaError> {
    value
        .as_array()
        .ok_or_else(|| SchemaError::invalid(field, format!("{field} must be an array")))?
        .iter()
        .map(|value| {
            value.as_str().map(ToOwned::to_owned).ok_or_else(|| {
                SchemaError::invalid(field, format!("{field} entries must be strings"))
            })
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "CommandSpec", try_from = "CommandFields")]
struct CommandSpecDef {
    run: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<EnvironmentVariableName, InputParameterRef>,
}
remote_serde!(CommandSpec, CommandSpecDef);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandFields {
    run: Value,
    #[serde(default, deserialize_with = "present")]
    env: Option<Value>,
}
impl TryFrom<CommandFields> for CommandSpec {
    type Error = String;
    fn try_from(c: CommandFields) -> Result<Self, String> {
        Ok(CommandSpec {
            run: decode(c.run)?,
            env: c.env.map(decode).transpose()?.unwrap_or_default(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    remote = "SessionPrompts",
    rename = "SessionPrompts",
    deny_unknown_fields
)]
struct SessionPromptsDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    system: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    user: Vec<String>,
}
remote_serde!(SessionPrompts, SessionPromptsDef);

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
#[serde(remote = "SessionSpec", try_from = "SessionFields")]
struct SessionSpecDef {
    #[serde(serialize_with = "serialize_provider_kind")]
    provider: ProviderKind,
    /// provider CLI へそのまま渡す model 指定。値域は provider CLI が定める。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission: Option<SessionPermission>,
    #[serde(default, skip_serializing_if = "SessionPrompts::is_empty")]
    prompts: SessionPrompts,
}
remote_serde!(SessionSpec, SessionSpecDef);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionFields {
    provider: Value,
    #[serde(default, deserialize_with = "present")]
    model: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    permission: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    prompts: Option<Value>,
}
impl TryFrom<SessionFields> for SessionSpec {
    type Error = String;
    fn try_from(s: SessionFields) -> Result<Self, String> {
        Ok(SessionSpec {
            provider: deserialize_provider_kind(s.provider).map_err(|e| e.to_string())?,
            model: s.model.map(decode).transpose()?,
            permission: s
                .permission
                .map(decode)
                .transpose()
                .map_err(|e| Location::Field("permission".into()).attach(e))?,
            prompts: s.prompts.map(decode).transpose()?.unwrap_or_default(),
        })
    }
}

const CLAUDE: &str = "claude";
const CODEX: &str = "codex";
pub(super) const PROVIDERS: [&str; 2] = [CLAUDE, CODEX];

pub(super) fn provider_kind(value: &str) -> Option<ProviderKind> {
    match value {
        CLAUDE => Some(ProviderKind::Claude),
        CODEX => Some(ProviderKind::Codex),
        _ => None,
    }
}

fn deserialize_provider_kind<'de, D>(deserializer: D) -> Result<ProviderKind, D::Error>
where
    D: Deserializer<'de>,
{
    let value = String::deserialize(deserializer)?;
    provider_kind(&value).ok_or_else(|| de::Error::unknown_variant(&value, &PROVIDERS))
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

impl Serialize for ValueRef {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.raw())
    }
}

impl<'de> Deserialize<'de> for ValueRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Self::parse(String::deserialize(deserializer)?).map_err(de::Error::custom)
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

use crate::domain::workflow::{
    FanoutChild, FanoutSpec, LoopGuard, Next, NodeKind, SequenceChild, SequenceSpec, Target,
};

#[derive(Serialize, Deserialize)]
enum Location {
    Node(String),
    Field(String),
}
impl Location {
    fn attach(self, reason: impl std::fmt::Display) -> String {
        format!(
            "{}: {reason}",
            serde_json::to_string(&self).expect("location contains a string")
        )
    }
}

pub(super) struct DecodeIssue<'a> {
    pub node: Option<String>,
    pub field: Option<String>,
    pub message: &'a str,
}
impl<'a> DecodeIssue<'a> {
    pub fn parse(mut message: &'a str) -> Self {
        let mut node = None;
        let mut field = None;
        while message.starts_with('{') {
            let mut stream = serde_json::Deserializer::from_str(message).into_iter::<Location>();
            let Some(Ok(location)) = stream.next() else {
                break;
            };
            let Some(rest) = message[stream.byte_offset()..].strip_prefix(": ") else {
                break;
            };
            match location {
                Location::Node(n) => node = Some(n),
                Location::Field(f) => field = Some(f),
            }
            message = rest;
        }
        Self {
            node,
            field,
            message,
        }
    }
}

fn ordered<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Vec<(String, T)>, D::Error> {
    struct Entries<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Entries<T> {
        type Value = Vec<(String, T)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a mapping")
        }
        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = Vec::new();
            let mut names = BTreeSet::new();
            while let Some(name) = map.next_key::<String>()? {
                let value = map
                    .next_value::<T>()
                    .map_err(|e| de::Error::custom(Location::Node(name.clone()).attach(e)))?;
                if !names.insert(name.clone()) {
                    return Err(de::Error::custom(format!("duplicate name '{name}'")));
                }
                entries.push((name, value));
            }
            Ok(entries)
        }
    }
    d.deserialize_map(Entries(std::marker::PhantomData))
}
macro_rules! node_fields {
    ($($common:ident: $ty:ty),+ ; $contract:ident) => {
        pub(super) fn is_node_field(name:&str)->bool{
            matches!(name,$(stringify!($common))|+ |stringify!($contract))
        }
        #[derive(Deserialize)]
        struct RawNode {
            #[serde(default, deserialize_with="present")]
            sequence: Option<Composite>,
            #[serde(default, deserialize_with="present")]
            fanout: Option<Composite>,
            $(#[serde(default,deserialize_with="present")]
            $common: Option<$ty>,)+
            #[serde(flatten)]
            rest:serde_json::Map<String,Value>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Leaf {
            #[serde(default,deserialize_with="present")]
            command: Option<CommandSpec>,
            #[serde(default,deserialize_with="present")]
            session: Option<SessionSpec>,
            #[serde(default,deserialize_with="present")]
            $contract: Option<String>,
        }
    }
}
node_fields!(input:Vec<InputParam>; artifact);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CompositeFields {}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Composite {
    children: Vec<Child>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Child {
    Name(String),
    Named(BTreeMap<String, Body>),
    Invalid(Value),
}
#[derive(Deserialize)]
#[serde(untagged)]
enum RawInputs {
    Map(#[serde(deserialize_with = "ordered")] Vec<(String, Value)>),
    Invalid(Value),
}
impl RawInputs {
    fn decode(self) -> Result<Vec<(String, ValueRef)>, String> {
        match self {
            Self::Map(entries) => entries
                .into_iter()
                .map(|(k, v)| {
                    let value = decode(v).map_err(|e| format!("inputs.{k}: {e}"))?;
                    Ok((k, value))
                })
                .collect(),
            Self::Invalid(value) => Err(format!("inputs: expected a mapping, got {value}")),
        }
    }
}
#[derive(Default, Deserialize)]
struct Body {
    #[serde(default, deserialize_with = "present")]
    inputs: Option<RawInputs>,
    #[serde(flatten)]
    fields: serde_json::Map<String, Value>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SequenceFields {
    #[serde(default)]
    approval: bool,
    #[serde(default)]
    isolated: bool,
    next: Value,
    #[serde(default, deserialize_with = "present")]
    loop_guard: Option<Guard>,
    #[serde(default, deserialize_with = "present")]
    lifetime: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FanoutFields {
    #[serde(default)]
    approval: bool,
    #[serde(default)]
    isolated: bool,
    #[serde(default, deserialize_with = "present")]
    each: Option<ValueRef>,
}
fn children<T: de::DeserializeOwned, U>(
    kind: &str,
    block: Composite,
    make: impl Fn(String, Vec<(String, ValueRef)>, T) -> Result<U, String>,
) -> Result<Vec<U>, String> {
    block
        .children
        .into_iter()
        .enumerate()
        .map(|(i, child)| {
            let parse = || {
                let (name, body) = match child {
                    Child::Name(name) => (name, Body::default()),
                    Child::Named(map) if map.is_empty() => {
                        return Err("missing field `node`".into())
                    }
                    Child::Named(map) if map.len() == 1 => map.into_iter().next().unwrap(),
                    Child::Invalid(Value::Object(map))
                        if map.len() == 1 && map.values().any(Value::is_object) =>
                    {
                        return Err("invalid child fields".into())
                    }
                    Child::Invalid(v) if !v.is_object() => return Err("expected one child".into()),
                    _ => return Err("unknown field in child".into()),
                };
                make(
                    name,
                    body.inputs
                        .map(RawInputs::decode)
                        .transpose()?
                        .unwrap_or_default(),
                    decode(Value::Object(body.fields))?,
                )
            };
            parse().map_err(|e| Location::Field(format!("{kind}.children[{i}]")).attach(e))
        })
        .collect()
}
fn decode<T: de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| e.to_string())
}
fn target(value: String) -> Target {
    if value == "exit" {
        Target::Exit
    } else {
        Target::Node(value)
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guard {
    max_iterations: Value,
    on_exhausted: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    check: ValueRef,
    pass: String,
    fail: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Match {
    r#match: ValueRef,
    cases: BTreeMap<String, String>,
    default: String,
}
fn parse_next(value: Value) -> Result<Next, String> {
    if let Value::String(s) = value {
        return Ok(Next::To(target(s)));
    }
    if value
        .as_object()
        .is_some_and(|fields| fields.contains_key("check"))
    {
        let c: Check = decode(value)?;
        Ok(Next::Check {
            check: c.check,
            pass: target(c.pass),
            fail: target(c.fail),
        })
    } else {
        let m: Match = decode(value)?;
        Ok(Next::Match {
            on: m.r#match,
            cases: m.cases.into_iter().map(|(k, v)| (k, target(v))).collect(),
            default: target(m.default),
        })
    }
}
impl RawNode {
    fn into_node(self, name: String) -> Result<NodeDefinition, String> {
        let fields = Value::Object(self.rest);
        let kind = match (self.sequence, self.fanout) {
            (Some(block), None) => {
                decode::<CompositeFields>(fields)?;
                let children = children("sequence", block, |name, inputs, f: SequenceFields| {
                    let loop_guard = f
                        .loop_guard
                        .map(|g| {
                            Ok::<_, String>(LoopGuard {
                                max_iterations: decode(g.max_iterations)
                                    .map_err(|_| "invalid value for 'max_iterations'")?,
                                on_exhausted: target(
                                    decode(g.on_exhausted)
                                        .map_err(|_| "invalid value for 'on_exhausted'")?,
                                ),
                            })
                        })
                        .transpose()?;
                    if f.next.is_null() {
                        return Err("missing field `next`".into());
                    }
                    Ok(SequenceChild {
                        name,
                        inputs,
                        next: parse_next(f.next)?,
                        loop_guard,
                        lifetime: f
                            .lifetime
                            .map(|value| value.parse::<crate::domain::workflow::SessionLifetime>())
                            .transpose()
                            .map_err(|e| e.to_string())?,
                        approval: f.approval,
                        isolated: f.isolated,
                    })
                })?;
                NodeKind::Sequence(SequenceSpec { children })
            }
            (None, Some(block)) => {
                decode::<CompositeFields>(fields)?;
                let children = children("fanout", block, |name, inputs, f: FanoutFields| {
                    let mut child = FanoutChild::reference(name);
                    child.inputs = inputs;
                    child.each = f.each;
                    child.approval = f.approval;
                    child.isolated = f.isolated;
                    Ok(child)
                })?;
                NodeKind::Fanout(FanoutSpec { children })
            }
            (None, None) => {
                let Leaf {
                    command,
                    session,
                    artifact,
                } = decode(fields)?;
                match (command, session) {
                    (Some(c), None) => NodeKind::Command { spec: c, artifact },
                    (None, Some(s)) => NodeKind::Session { spec: s, artifact },
                    _ => return Err("expected exactly one kind block".into()),
                }
            }
            _ => return Err("expected exactly one kind block".into()),
        };
        Ok(NodeDefinition {
            name,
            kind,
            input: self.input.unwrap_or_default(),
        })
    }
}
struct Inputs<'a>(&'a [(String, ValueRef)]);
impl Serialize for Inputs<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(name, value)| (name, value)))
    }
}
#[derive(Serialize)]
struct ChildFields<'a> {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    approval: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    isolated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    inputs: Option<Inputs<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    each: Option<&'a ValueRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    loop_guard: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lifetime: Option<&'static str>,
}
#[derive(Serialize)]
struct Children<'a> {
    children: Vec<BTreeMap<&'a str, ChildFields<'a>>>,
}
fn child_fields(approval: bool, isolated: bool, inputs: &[(String, ValueRef)]) -> ChildFields<'_> {
    ChildFields {
        approval,
        isolated,
        inputs: (!inputs.is_empty()).then_some(Inputs(inputs)),
        each: None,
        next: None,
        loop_guard: None,
        lifetime: None,
    }
}
fn target_value(t: &Target) -> &str {
    t.node().unwrap_or("exit")
}
fn next_value(n: &Next) -> Value {
    use serde_json::json;
    match n {
        Next::To(t) => json!(target_value(t)),
        Next::Check { check, pass, fail } => {
            json!({"check":check,"pass":target_value(pass),"fail":target_value(fail)})
        }
        Next::Match { on, cases, default } => {
            json!({"match":on,"cases":cases.iter().map(|(k,v)|(k,target_value(v))).collect::<BTreeMap<_,_>>(),"default":target_value(default)})
        }
    }
}
fn deserialize_node_catalog<'de, D>(deserializer: D) -> Result<Vec<NodeDefinition>, D::Error>
where
    D: Deserializer<'de>,
{
    let entries: Vec<(String, RawNode)> = ordered(deserializer)?;
    entries
        .into_iter()
        .map(|(name, raw)| {
            raw.into_node(name.clone())
                .map_err(|e| de::Error::custom(Location::Node(name).attach(e)))
        })
        .collect()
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
        use serde_json::json;
        let mut map = serializer.serialize_map(None)?;
        match &self.kind {
            NodeKind::Command { spec, .. } => map.serialize_entry("command", spec)?,
            NodeKind::Session { spec, .. } => map.serialize_entry("session", spec)?,
            NodeKind::Fanout(spec) => {
                let children = spec
                    .children
                    .iter()
                    .map(|c| {
                        let fields = ChildFields {
                            each: c.each.as_ref(),
                            ..child_fields(c.approval, c.isolated, &c.inputs)
                        };
                        BTreeMap::from([(c.name.as_str(), fields)])
                    })
                    .collect();
                map.serialize_entry("fanout", &Children { children })?
            }
            NodeKind::Sequence(spec) => {
                let children = spec
                    .children
                    .iter()
                    .map(|c| {
                        let fields = ChildFields {
                            lifetime: c.lifetime.map(|value| value.as_str()),
                            next: Some(next_value(&c.next)),
                            loop_guard: c.loop_guard.as_ref().map(|g| {
                                json!({
                                    "max_iterations": g.max_iterations,
                                    "on_exhausted": target_value(&g.on_exhausted)
                                })
                            }),
                            ..child_fields(c.approval, c.isolated, &c.inputs)
                        };
                        BTreeMap::from([(c.name.as_str(), fields)])
                    })
                    .collect();
                map.serialize_entry("sequence", &Children { children })?
            }
        }
        if !self.input.is_empty() {
            map.serialize_entry("input", &self.input)?
        }
        if let Some(name) = self.artifact() {
            map.serialize_entry("artifact", name)?
        }
        map.end()
    }
}

#[cfg(test)]
#[path = "schema_test.rs"]
mod schema_tests;
