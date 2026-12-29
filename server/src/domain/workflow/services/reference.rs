use std::collections::{BTreeMap, HashMap};

use super::contract_schema;

use crate::domain::workflow::{
    EnvironmentVariableName, FanoutArtifactKeys, FieldPath, InputParameterRef, NodeDefinition,
    NodeDefinitionId, NodeKind, NodeKindName, ResolvedFanoutChild, ResolvedSequenceChild,
    SchemaDef, WorkflowDefinitionContent, WorkflowValue,
};

/// 実行の開始時に渡された request を指す、予約された供給元の名前。
pub const REQUEST_ARTIFACT: &str = "request";
/// `each` を書いた Fanout の子が、その回の要素を受け取る、予約された供給元の名前。
pub const ITEM_SOURCE: &str = "item";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandEnvironmentResolutionError {
    MissingParameter { reference: String },
    MissingField { reference: String },
}

impl std::fmt::Display for CommandEnvironmentResolutionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingParameter { reference } => write!(
                formatter,
                "command environment reference '{reference}' has no runtime input binding"
            ),
            Self::MissingField { reference } => write!(
                formatter,
                "command environment reference '{reference}' has no runtime field value"
            ),
        }
    }
}

impl std::error::Error for CommandEnvironmentResolutionError {}

/// `root` / `root.field...` の分解。
pub(crate) fn split_reference(value: &str) -> Option<(&str, FieldPath)> {
    let (_, field_path) = FieldPath::from_reference(value).ok()?;
    Some((value.split('.').next()?, field_path))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResolvedNodeField {
    Leaf { schema: SchemaDef, required: bool },
    Map,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NodeFieldPathError {
    ArtifactNotObject,
    NoReferenceableArtifact,
    Segment(contract_schema::FieldPathResolutionError),
}

/// Node `node` の Artifact の中の、field path `field_path` の指す値の型を決める。
///
/// Session と Command では、Artifact の Contract（Command は `ok` などの予約 field を足したもの）から辿る。
/// `isolated: true` の Node では、予約キー `worktree`（`branch` と `path`）を足して辿る。
/// Sequence と Fanout の Artifact は、子の名前をキーにして子の Artifact を持つので、先頭の段を子の名前として
/// 子の Artifact へ進む。Fanout の `each` を書いた子では、子の名前の次の段を要素の番号（0 から始まる
/// 10 進の数）として読み、その次の段から、その子の Artifact の中を辿る。番号でない段は辿れない。
/// 子の途中で終わる field path は、子の Artifact をまとめた map を指す（[`ResolvedNodeField::Map`]）。
pub(crate) fn resolve_node_field_path(
    workflow: &WorkflowDefinitionContent,
    node: &NodeDefinition,
    field_path: &FieldPath,
) -> Result<ResolvedNodeField, NodeFieldPathError> {
    use std::collections::HashSet;
    let mut current = node;
    let mut position = 0;
    let mut visited = HashSet::from([node.name.as_str()]);
    loop {
        if current.is_session() || current.is_command() {
            break;
        }
        if current.isolated
            && field_path
                .segments()
                .get(position)
                .is_some_and(|segment| segment == "worktree")
        {
            break;
        }
        let Some(segment) = field_path.segments().get(position) else {
            return Ok(ResolvedNodeField::Map);
        };
        let each = match &current.kind {
            NodeKind::Sequence(s) if s.child(segment).is_some() => false,
            NodeKind::Fanout(f) => f
                .child(segment)
                .ok_or_else(|| missing_node_field(position, segment))?
                .each
                .is_some(),
            _ => return Err(missing_node_field(position, segment)),
        };
        let child = workflow
            .node_by_name(segment)
            .filter(|child| node_has_artifact(child))
            .filter(|child| !child.is_composite() || visited.insert(child.name.as_str()))
            .ok_or_else(|| missing_node_field(position, segment))?;
        current = child;
        position += 1;
        if each {
            let Some(index) = field_path.segments().get(position) else {
                return Ok(ResolvedNodeField::Map);
            };
            if !FanoutArtifactKeys::is_item_key(index) {
                return Err(missing_node_field(position, index));
            }
            position += 1;
        }
    }
    let schema = node_reference_schema(workflow, current).map_err(|error| match error {
        NodeFieldPathError::NoReferenceableArtifact if position > 0 => {
            missing_node_field(position - 1, &field_path.segments()[position - 1])
        }
        NodeFieldPathError::ArtifactNotObject if position > 0 => {
            NodeFieldPathError::Segment(contract_schema::FieldPathResolutionError {
                position: position - 1,
                segment: field_path.segments()[position - 1].clone(),
                kind: contract_schema::FieldPathResolutionErrorKind::NonObject,
            })
        }
        _ => error,
    })?;
    let remaining = FieldPath::new(field_path.segments()[position..].iter().cloned());
    let resolved =
        contract_schema::resolve_field_path(&schema, &remaining).map_err(|mut error| {
            error.position += position;
            NodeFieldPathError::Segment(error)
        })?;
    Ok(ResolvedNodeField::Leaf {
        schema: resolved.schema.clone(),
        required: resolved.required,
    })
}

impl FanoutArtifactKeys<'_> {
    fn is_item_key(key: &str) -> bool {
        key.parse::<usize>()
            .is_ok_and(|index| index.to_string() == key)
    }
}

fn missing_node_field(position: usize, segment: &str) -> NodeFieldPathError {
    NodeFieldPathError::Segment(contract_schema::FieldPathResolutionError {
        position,
        segment: segment.to_string(),
        kind: contract_schema::FieldPathResolutionErrorKind::MissingProperty,
    })
}

fn node_reference_schema(
    workflow: &WorkflowDefinitionContent,
    node: &NodeDefinition,
) -> Result<SchemaDef, NodeFieldPathError> {
    let artifact_schema = node
        .artifact
        .as_deref()
        .and_then(|contract| workflow.schemas.get(contract));
    let mut schema = match &node.kind {
        NodeKind::Command(_) => contract_schema::command_reference_schema(artifact_schema)
            .map_err(|_| NodeFieldPathError::ArtifactNotObject),
        NodeKind::Session(_) => artifact_schema
            .cloned()
            .ok_or(NodeFieldPathError::NoReferenceableArtifact),
        _ => Err(NodeFieldPathError::NoReferenceableArtifact),
    }
    .or_else(|error| {
        if node.isolated && error == NodeFieldPathError::NoReferenceableArtifact {
            Ok(SchemaDef::Object {
                properties: Default::default(),
                required: Default::default(),
            })
        } else {
            Err(error)
        }
    })?;
    if node.isolated {
        if let SchemaDef::Object {
            properties,
            required,
        } = &mut schema
        {
            properties.insert(
                "worktree".to_string(),
                SchemaDef::Object {
                    properties: ["branch", "path"]
                        .into_iter()
                        .map(|key| (key.to_string(), SchemaDef::String { r#enum: None }))
                        .collect(),
                    required: ["branch".to_string(), "path".to_string()]
                        .into_iter()
                        .collect(),
                },
            );
            required.insert("worktree".to_string());
        }
    }
    Ok(schema)
}

/// Sequence の子の `inputs` から、子の Node を始めるときのパラメータの値を決める。
///
/// 供給元は、同じ Sequence の中の定義が出した Artifact（`artifacts` は定義の ID がキー）、
/// `request`、親の Sequence の input パラメータ（`parameters`）である。
/// 値を引けない供給元のパラメータは、結果に入らない。
pub fn resolve_entry_bindings(
    entry: Option<&ResolvedSequenceChild>,
    request: &WorkflowValue,
    parameters: &HashMap<String, WorkflowValue>,
    artifacts: &HashMap<NodeDefinitionId, WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    sequence_bindings(
        entry.into_iter().flat_map(|entry| &entry.inputs),
        request,
        parameters,
        |node| artifacts.get(node),
    )
}

pub(super) fn sequence_bindings<'a, 'v>(
    inputs: impl Iterator<Item = &'a (String, crate::domain::workflow::ResolvedInputSource)>,
    request: &WorkflowValue,
    parameters: &HashMap<String, WorkflowValue>,
    artifact: impl Fn(&NodeDefinitionId) -> Option<&'v WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    use crate::domain::workflow::ResolvedInputSource as Source;
    inputs
        .filter_map(|(name, source)| {
            let (value, path) = match source {
                Source::Request { field_path } => (request, field_path),
                Source::ParentParameter {
                    parameter,
                    field_path,
                } => (parameters.get(parameter)?, field_path),
                Source::NodeArtifact { node, field_path } => (artifact(node)?, field_path),
                Source::Item { .. } => return None,
            };
            Some((name.clone(), resolve_value_at_path(value, path)?.clone()))
        })
        .collect()
}

/// Fanout の子の `inputs` から、子の Node を始めるときのパラメータの値を決める。
///
/// 供給元は、Fanout 自身の input パラメータ（`parent_parameters`）、`request`、`item`
/// （`each` を書いた子の、その回の要素 = `item` 引数）である。兄弟やほかの Node の Artifact は
/// 供給元にならない。
/// 値を決めるのは、`inputs` に書いた配線だけである。配線の無い input に、item を代わりに渡すことは無い。
/// 値を引けない供給元のパラメータは、結果に入らない。
pub fn resolve_fanout_child_bindings(
    entry: Option<&ResolvedFanoutChild>,
    parent_parameters: &HashMap<String, WorkflowValue>,
    request: Option<&WorkflowValue>,
    item: Option<&WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    fanout_bindings(
        entry.into_iter().flat_map(|entry| &entry.inputs),
        |name| parent_parameters.get(name),
        request,
        item,
    )
}

pub(super) fn fanout_bindings<'a, 'v>(
    inputs: impl Iterator<Item = &'a (String, crate::domain::workflow::ResolvedInputSource)>,
    parent_parameter: impl Fn(&str) -> Option<&'v WorkflowValue>,
    request: Option<&WorkflowValue>,
    item: Option<&WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    use crate::domain::workflow::ResolvedInputSource as Source;
    inputs
        .filter_map(|(name, source)| {
            let (value, path) = match source {
                Source::Request { field_path } => (request?, field_path),
                Source::ParentParameter {
                    parameter,
                    field_path,
                } => (parent_parameter(parameter)?, field_path),
                Source::Item { field_path } => (item?, field_path),
                Source::NodeArtifact { .. } => return None,
            };
            Some((name.clone(), resolve_value_at_path(value, path)?.clone()))
        })
        .collect()
}

pub fn resolve_command_environment(
    env: &BTreeMap<EnvironmentVariableName, InputParameterRef>,
    bindings: &[(String, WorkflowValue)],
) -> Result<BTreeMap<EnvironmentVariableName, String>, CommandEnvironmentResolutionError> {
    let values: HashMap<&str, &WorkflowValue> = bindings
        .iter()
        .map(|(parameter, value)| (parameter.as_str(), value))
        .collect();
    env.iter()
        .map(|(variable, input_reference)| {
            let value = values.get(input_reference.parameter()).ok_or_else(|| {
                CommandEnvironmentResolutionError::MissingParameter {
                    reference: input_reference.as_string(),
                }
            })?;
            let value =
                resolve_value_at_path(value, input_reference.field_path()).ok_or_else(|| {
                    CommandEnvironmentResolutionError::MissingField {
                        reference: input_reference.as_string(),
                    }
                })?;
            let value = value.to_reference_text();
            Ok((variable.clone(), value))
        })
        .collect()
}

pub fn resolve_value_at_path<'a>(
    value: &'a WorkflowValue,
    field_path: &FieldPath,
) -> Option<&'a WorkflowValue> {
    let mut current = value;
    for segment in field_path.segments() {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

pub(crate) fn node_has_artifact(node: &NodeDefinition) -> bool {
    match node.kind_name() {
        NodeKindName::Command | NodeKindName::Fanout | NodeKindName::Sequence => true,
        NodeKindName::Session => node.artifact.is_some() || node.isolated,
    }
}

#[cfg(test)]
#[path = "reference_test.rs"]
mod reference_tests;
