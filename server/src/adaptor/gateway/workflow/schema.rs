//! workflow 定義の YAML の形と、domain の定義の型との変換。

use std::collections::{BTreeMap, BTreeSet};

use crate::domain::workflow::{EnvironmentVariableName, EnvironmentVariableNameError};
use serde::de;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::value_objects::{
    CommandSpec, InputParam, InputParameterRef, NodeDefinition, SchemaDef, SessionLifetime,
    SessionPermission, SessionPrompts, SessionSpec, ValueRef, WorkflowDefinitionContent,
    MAIN_ENTRY_NODE_NAME,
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
    run: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    env: BTreeMap<EnvironmentVariableName, InputParameterRef>,
}
remote_serde!(CommandSpec, CommandSpecDef);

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
    #[serde(default, skip_serializing_if = "SessionPrompts::is_empty")]
    prompts: SessionPrompts,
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

pub(super) fn max_iterations(value: &Value) -> Option<std::num::NonZeroU32> {
    std::num::NonZeroU32::deserialize(value).ok()
}

struct BlockFields {
    required: &'static [&'static str],
    optional: &'static [&'static str],
}

fn block_fields(kind: &str) -> Option<BlockFields> {
    let (required, optional): (&'static [&'static str], &'static [&'static str]) = match kind {
        "session" => (
            &["provider"],
            &["model", "permission", "lifetime", "prompts"],
        ),
        "prompts" => (&[], &["system", "user"]),
        "check" => (&["check", "pass", "fail"], &[]),
        "match" => (&["match", "cases", "default"], &[]),
        "command" => (&["run"], &["env"]),
        "loop_guard" => (&["max_iterations", "on_exhausted"], &[]),
        _ => return None,
    };
    Some(BlockFields { required, optional })
}

fn is_check_branch<'a>(mut fields: impl Iterator<Item = &'a str>) -> bool {
    fields.any(|key| key == "check")
}

pub(super) fn block_field_error<'a>(
    kind: &str,
    fields: impl Iterator<Item = &'a str> + Clone,
) -> Option<(crate::domain::workflow::DefinitionErrorKind, String)> {
    use crate::domain::workflow::DefinitionErrorKind;
    let kind = match kind {
        "next" if is_check_branch(fields.clone()) => "check",
        "next" => "match",
        _ => kind,
    };
    let BlockFields { required, optional } = block_fields(kind)?;
    if let Some(key) = fields
        .clone()
        .find(|key| !required.contains(key) && !optional.contains(key))
    {
        return Some((
            DefinitionErrorKind::UnknownField,
            format!("unknown field '{key}'"),
        ));
    }
    required
        .iter()
        .find(|&&key| !fields.clone().any(|field| field == key))
        .map(|key| {
            (
                DefinitionErrorKind::MissingField,
                format!("missing required field '{key}'"),
            )
        })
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
            while let Some((name, value)) = map.next_entry::<String, T>()? {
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNode {
    command: Option<CommandSpec>,
    session: Option<SessionSpec>,
    sequence: Option<Composite>,
    fanout: Option<Composite>,
    artifact: Option<String>,
    #[serde(default)]
    input: Vec<InputParam>,
    #[serde(default)]
    approval: bool,
    #[serde(default)]
    isolated: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Composite {
    children: Vec<Child>,
}
impl<'de> Deserialize<'de> for Child {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ChildVisitor;
        impl<'de> de::Visitor<'de> for ChildVisitor {
            type Value = Child;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a child name or a single named child")
            }
            fn visit_str<E: de::Error>(self, name: &str) -> Result<Child, E> {
                Ok(Child::Name(name.into()))
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Child, A::Error> {
                let (name, fields) = map
                    .next_entry()?
                    .ok_or_else(|| de::Error::custom("expected one child"))?;
                if map.next_key::<String>()?.is_some() {
                    return Err(de::Error::custom("expected one child"));
                }
                Ok(Child::Named(name, fields))
            }
        }
        deserializer.deserialize_any(ChildVisitor)
    }
}
enum Child {
    Name(String),
    Named(String, Fields),
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Fields {
    #[serde(default, deserialize_with = "ordered")]
    inputs: Vec<(String, ValueRef)>,
    next: Option<Value>,
    each: Option<Value>,
    loop_guard: Option<Value>,
}
pub(super) fn check_child_fields<'a>(
    kind: &str,
    fields: impl Iterator<Item = &'a str>,
) -> Result<(), (crate::domain::workflow::DiagnosticKind, String)> {
    use crate::domain::workflow::{DefinitionErrorKind, DiagnosticKind};
    let mut has_next = false;
    for key in fields {
        match key {
            "inputs" => (),
            "next" if kind == "sequence" => has_next = true,
            "loop_guard" if kind == "sequence" => (),
            "each" if kind == "fanout" => (),
            _ => {
                return Err((
                    DiagnosticKind::Definition(DefinitionErrorKind::UnknownField),
                    format!("unknown field '{key}'"),
                ))
            }
        }
    }
    if kind == "sequence" && !has_next {
        return Err((
            DefinitionErrorKind::MissingField.into(),
            "missing required field 'next'".into(),
        ));
    }
    Ok(())
}

impl Child {
    fn parts(self, kind: &str) -> Result<(String, Fields), String> {
        let (name, fields) = match self {
            Self::Name(n) => (n, Fields::default()),
            Self::Named(n, fields) => (n, fields),
        };
        check_child_fields(
            kind,
            [
                ("next", fields.next.is_some()),
                ("loop_guard", fields.loop_guard.is_some()),
                ("each", fields.each.is_some()),
            ]
            .into_iter()
            .filter_map(|(name, provided)| provided.then_some(name)),
        )
        .map_err(|(_, message)| message)?;
        Ok((name, fields))
    }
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
    max_iterations: std::num::NonZeroU32,
    on_exhausted: String,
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
        .is_some_and(|fields| is_check_branch(fields.keys().map(String::as_str)))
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
        let kind = match (self.command, self.session, self.sequence, self.fanout) {
            (Some(c), None, None, None) => NodeKind::Command(c),
            (None, Some(s), None, None) => NodeKind::Session(s),
            (None, None, Some(s), None) => NodeKind::Sequence(SequenceSpec {
                children: s
                    .children
                    .into_iter()
                    .map(|c| {
                        let (name, f) = c.parts("sequence")?;
                        let next = parse_next(f.next.unwrap_or_default())?;
                        let loop_guard =
                            f.loop_guard
                                .map(decode::<Guard>)
                                .transpose()?
                                .map(|g| LoopGuard {
                                    max_iterations: g.max_iterations,
                                    on_exhausted: target(g.on_exhausted),
                                });
                        Ok(SequenceChild {
                            name,
                            inputs: f.inputs,
                            next,
                            loop_guard,
                        })
                    })
                    .collect::<Result<_, String>>()?,
            }),
            (None, None, None, Some(s)) => NodeKind::Fanout(FanoutSpec {
                children: s
                    .children
                    .into_iter()
                    .map(|c| {
                        let (name, f) = c.parts("fanout")?;
                        Ok(FanoutChild {
                            inputs: f.inputs,
                            each: f.each.map(decode).transpose()?,
                            ..FanoutChild::reference(name)
                        })
                    })
                    .collect::<Result<_, String>>()?,
            }),
            _ => return Err("expected exactly one kind block".into()),
        };
        Ok(NodeDefinition {
            name,
            kind,
            artifact: self.artifact,
            input: self.input,
            approval: self.approval,
            isolated: self.isolated,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    inputs: Option<Inputs<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    each: Option<&'a ValueRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    loop_guard: Option<Value>,
}
#[derive(Serialize)]
struct Children<'a> {
    children: Vec<BTreeMap<&'a str, ChildFields<'a>>>,
}
fn child_fields(inputs: &[(String, ValueRef)]) -> ChildFields<'_> {
    ChildFields {
        inputs: (!inputs.is_empty()).then_some(Inputs(inputs)),
        each: None,
        next: None,
        loop_guard: None,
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
        .map(|(name, raw)| raw.into_node(name).map_err(de::Error::custom))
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
            NodeKind::Command(c) => map.serialize_entry("command", c)?,
            NodeKind::Session(c) => map.serialize_entry("session", c)?,
            NodeKind::Fanout(spec) => {
                let children = spec
                    .children
                    .iter()
                    .map(|c| {
                        let fields = ChildFields {
                            each: c.each.as_ref(),
                            ..child_fields(&c.inputs)
                        };
                        BTreeMap::from([(c.name.as_str(), fields)])
                    })
                    .collect();
                map.serialize_entry("fanout", &Children { children })?
            }
            NodeKind::Sequence(spec) => {
                let children=spec.children.iter().map(|c|{
let fields=ChildFields{next:Some(next_value(&c.next)),loop_guard:c.loop_guard.as_ref().map(|g|json!({"max_iterations":g.max_iterations,"on_exhausted":target_value(&g.on_exhausted)})),..child_fields(&c.inputs)};
BTreeMap::from([(c.name.as_str(),fields)])
}).collect();
                map.serialize_entry("sequence", &Children { children })?
            }
        }
        if self.approval {
            map.serialize_entry("approval", &true)?
        }
        if self.isolated {
            map.serialize_entry("isolated", &true)?
        }
        if !self.input.is_empty() {
            map.serialize_entry("input", &self.input)?
        }
        if let Some(name) = &self.artifact {
            map.serialize_entry("artifact", name)?
        }
        map.end()
    }
}

#[cfg(test)]
#[path = "schema_test.rs"]
mod schema_tests;
