use std::collections::{BTreeMap, HashMap, HashSet};

use super::contract_schema;

use crate::domain::workflow::{
    EnvironmentVariableName, FieldPath, InputParameterRef, NodeDefinition, NodeDefinitionId,
    NodeKind, NodeKindName, ResolvedChildEntry, ResolvedNodeDefinition, SchemaDef,
    WorkflowDefinitionContent, WorkflowValue,
};

pub const REQUEST_ARTIFACT: &str = "request";
/// fanout の展開要素を子パラメータへ配線する予約供給元名。
pub const ITEMS_SOURCE: &str = "items";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceResolveError {
    ReservedNodeName {
        name: String,
    },
    /// 本文（command / facet）の `{{ ... }}` が宣言済み input パラメータ名でない。
    UnknownParameter {
        name: String,
    },
    UnknownField {
        reference: String,
        field: String,
    },
    InvalidInputRef {
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEnvironmentReferenceError {
    pub node: String,
    pub variable: String,
    pub reference: String,
    pub source: ReferenceResolveError,
}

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

pub fn extract_template_references(content: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let mut start = 0;
    while let Some(open) = content[start..].find("{{") {
        let abs_open = start + open + 2;
        if let Some(close) = content[abs_open..].find("}}") {
            let reference = content[abs_open..abs_open + close].trim();
            if !reference.is_empty() {
                refs.push(reference.to_string());
            }
            start = abs_open + close + 2;
        } else {
            break;
        }
    }
    refs
}

pub(crate) fn validate_workflow_reference_diagnostics(
    workflow: &WorkflowDefinitionContent,
) -> Vec<ReferenceResolveError> {
    let mut errors = Vec::new();

    for node in &workflow.nodes {
        if is_reserved_artifact_name(&node.name) {
            errors.push(ReferenceResolveError::ReservedNodeName {
                name: node.name.clone(),
            });
        }
        if let Some(command) = node.command() {
            validate_node_template_content(&node.input, &workflow.schemas, command, &mut errors);
        }
    }

    errors
}

pub(crate) fn validate_workflow_command_environment_references(
    workflow: &WorkflowDefinitionContent,
) -> Vec<CommandEnvironmentReferenceError> {
    let mut errors = Vec::new();
    for node in &workflow.nodes {
        let Some(command) = node.command_spec() else {
            continue;
        };
        for (variable, input_reference) in &command.env {
            if let Some(source) = validate_input_parameter_reference(
                &node.input,
                &workflow.schemas,
                input_reference.parameter(),
                input_reference.field_path(),
            ) {
                errors.push(CommandEnvironmentReferenceError {
                    node: node.name.clone(),
                    variable: variable.as_str().to_string(),
                    reference: input_reference.as_string(),
                    source,
                });
            }
        }
    }
    errors
}

/// 本文（command / facet）の `{{ ... }}` を、その node の input パラメータ宣言と
/// 突合して検証する。参照できるのはパラメータ名（+ field パス）のみ。
pub fn validate_template_references_for_node(
    node: &NodeDefinition,
    schemas: &BTreeMap<String, SchemaDef>,
    content: &str,
) -> Vec<ReferenceResolveError> {
    let mut errors = Vec::new();
    validate_node_template_content(&node.input, schemas, content, &mut errors);
    errors
}

pub(super) fn validate_node_template_content(
    inputs: &[crate::domain::workflow::InputParam],
    schemas: &BTreeMap<String, SchemaDef>,
    content: &str,
    errors: &mut Vec<ReferenceResolveError>,
) {
    for reference in extract_template_references(content) {
        let Some((root, field_path)) = split_reference(&reference) else {
            errors.push(ReferenceResolveError::InvalidInputRef { value: reference });
            continue;
        };
        if let Some(error) = validate_input_parameter_reference(inputs, schemas, root, &field_path)
        {
            errors.push(error);
        }
    }
}

fn validate_input_parameter_reference(
    inputs: &[crate::domain::workflow::InputParam],
    schemas: &BTreeMap<String, SchemaDef>,
    root: &str,
    field_path: &FieldPath,
) -> Option<ReferenceResolveError> {
    let Some(parameter) = inputs.iter().find(|parameter| parameter.name == root) else {
        return Some(ReferenceResolveError::UnknownParameter {
            name: root.to_string(),
        });
    };
    if field_path.is_empty() {
        return None;
    }
    // 型あり（Contract 付き）パラメータの field パスは Contract に対して検証する。
    // 型なしパラメータは供給元の形が実行時に決まるため検証しない。
    if let Some(contract) = parameter.contract.as_deref() {
        let resolved = schemas.get(contract).and_then(|schema| {
            crate::domain::workflow::services::contract_schema::resolve_field_path(
                schema, field_path,
            )
            .ok()
        });
        if resolved.is_none() {
            return Some(ReferenceResolveError::UnknownField {
                reference: root.to_string(),
                field: field_path.as_string(),
            });
        }
    }
    None
}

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

pub(crate) fn resolve_node_field_path(
    workflow: &WorkflowDefinitionContent,
    node: &NodeDefinition,
    field_path: &FieldPath,
) -> Result<ResolvedNodeField, NodeFieldPathError> {
    let mut current = node;
    let mut position = 0;
    let mut visited = HashSet::from([node.name.as_str()]);
    loop {
        let delegated_child = field_path
            .segments()
            .get(position)
            .is_some_and(|segment| segment == "child" && current.completion.delegate.is_some());
        if !current.is_composite() && !delegated_child {
            break;
        }
        if current.is_isolated()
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
        let child = artifact_child_name(current, segment)
            .and_then(|name| workflow.node_by_name(name))
            .filter(|child| node_has_artifact(child))
            .filter(|child| visited.insert(child.name.as_str()))
            .ok_or_else(|| missing_node_field(position, segment))?;
        current = child;
        position += 1;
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

fn artifact_child_name<'a>(node: &'a NodeDefinition, key: &str) -> Option<&'a str> {
    if key == "child" {
        if let Some(delegate) = &node.completion.delegate {
            return Some(&delegate.child);
        }
    }
    match &node.kind {
        NodeKind::Sequence(sequence) => sequence.child_entry(key),
        NodeKind::Fanout(fanout) => fanout
            .artifact_keys()
            .child_index(key)
            .and_then(|index| fanout.children.get(index)),
        _ => None,
    }
    .map(|child| child.name.as_str())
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
        if node.is_isolated() && error == NodeFieldPathError::NoReferenceableArtifact {
            Ok(SchemaDef::Object {
                properties: Default::default(),
                required: Default::default(),
            })
        } else {
            Err(error)
        }
    })?;
    if node.is_isolated() {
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

/// fanout items（`<node>.<field>...`）の終端 schema を解決する。
/// 参照先は Artifact を産出するカタログ node（fanout の子は親の map へ集約される
/// ため参照不可）。
pub(crate) fn artifact_field_schema(
    workflow: &WorkflowDefinitionContent,
    node_name: &str,
    field_path: &FieldPath,
) -> Result<ResolvedNodeField, String> {
    if workflow
        .nodes
        .iter()
        .filter_map(NodeDefinition::fanout)
        .flat_map(|fanout| fanout.children.iter())
        .any(|entry| entry.name == node_name)
    {
        return Err(format!(
            "node '{node_name}' is a fanout child and its Artifact is not referenceable"
        ));
    }
    let Some(node) = workflow.node_by_name(node_name) else {
        return Err(format!("unknown Artifact-producing node '{node_name}'"));
    };
    if !node_has_artifact(node) {
        return Err(format!("node '{node_name}' does not produce an Artifact"));
    }
    resolve_node_field_path(workflow, node, field_path).map_err(|error| match error {
        NodeFieldPathError::ArtifactNotObject => {
            format!("node '{node_name}' Artifact Contract is not an object")
        }
        NodeFieldPathError::NoReferenceableArtifact => {
            format!("node '{node_name}' has no Artifact field path '{field_path}'")
        }
        NodeFieldPathError::Segment(error) => match error.kind {
            contract_schema::FieldPathResolutionErrorKind::NonObject => format!(
                "node '{node_name}' Artifact cannot resolve segment {} ('{}') from a non-object value",
                error.position + 1,
                error.segment
            ),
            contract_schema::FieldPathResolutionErrorKind::MissingProperty => format!(
                "node '{node_name}' Artifact does not declare segment {} ('{}')",
                error.position + 1,
                error.segment
            ),
        },
    })
}

/// sequence の children エントリの inputs から、node 起動時のパラメータ束縛を解決する。
///
/// 供給元: 同じ Sequence の中の定義が出した Artifact（`artifacts` は定義の ID がキー）/
/// `request` / 親の合成子の input パラメータ（`parameters`）。
/// 解決できない供給元は束縛から除かれる（テンプレートは未解決のまま残る）。
pub fn resolve_entry_bindings(
    entry: Option<&ResolvedChildEntry>,
    request: &WorkflowValue,
    parameters: &HashMap<String, WorkflowValue>,
    artifacts: &HashMap<NodeDefinitionId, WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    use crate::domain::workflow::ResolvedInputSource as Source;
    entry
        .into_iter()
        .flat_map(|entry| &entry.inputs)
        .filter_map(|(name, source)| {
            let (value, path) = match source {
                Source::Request { field_path } => (request, field_path),
                Source::ParentParameter {
                    parameter,
                    field_path,
                } => (parameters.get(parameter)?, field_path),
                Source::NodeArtifact { node, field_path } => (artifacts.get(node)?, field_path),
                Source::Item { .. } => return None,
            };
            Some((name.clone(), resolve_value_at_path(value, path)?.clone()))
        })
        .collect()
}

/// fanout の children エントリの inputs から、子 node 起動時のパラメータ束縛を
/// 解決する。
///
/// 供給元は自 fanout の input パラメータ（`parent_parameters`）/ `request` /
/// `items`（展開の各要素 = `item` 引数）に閉じる。兄弟や他 node の直接参照は
/// 存在しない（fanout の子は並走し、Artifact は親の map へ集約されるため）。
///
/// 自動束縛: entry が items を明示配線せず、node のパラメータがちょうど1つで
/// 未配線なら、そのパラメータへ item を束縛する。
pub fn resolve_fanout_child_bindings(
    entry: Option<&ResolvedChildEntry>,
    node: &ResolvedNodeDefinition,
    parent_parameters: &HashMap<String, WorkflowValue>,
    request: Option<&WorkflowValue>,
    item: Option<&WorkflowValue>,
) -> Vec<(String, WorkflowValue)> {
    use crate::domain::workflow::ResolvedInputSource as Source;
    let mut explicit_item = false;
    let mut bindings: Vec<_> = entry
        .into_iter()
        .flat_map(|entry| &entry.inputs)
        .filter_map(|(name, source)| {
            let (value, path) = match source {
                Source::Request { field_path } => (request?, field_path),
                Source::ParentParameter {
                    parameter,
                    field_path,
                } => (parent_parameters.get(parameter)?, field_path),
                Source::Item { field_path } => {
                    explicit_item = true;
                    (item?, field_path)
                }
                Source::NodeArtifact { .. } => return None,
            };
            Some((name.clone(), resolve_value_at_path(value, path)?.clone()))
        })
        .collect();
    if let ([param], Some(item)) = (node.input.as_slice(), item) {
        if !explicit_item && !bindings.iter().any(|(name, _)| name == &param.name) {
            bindings.push((param.name.clone(), item.clone()));
        }
    }
    bindings
}

/// 束縛済みパラメータ値から `{{ root(.field) }}` を解決する。
pub fn resolve_template_value<'a>(
    root: &str,
    field_path: &FieldPath,
    values: &'a HashMap<String, WorkflowValue>,
) -> Option<&'a WorkflowValue> {
    let value = values.get(root)?;
    resolve_value_at_path(value, field_path)
}

pub fn resolve_command_environment(
    env: &BTreeMap<EnvironmentVariableName, InputParameterRef>,
    bindings: &[(String, WorkflowValue)],
) -> Result<Vec<(String, String)>, CommandEnvironmentResolutionError> {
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
            Ok((variable.as_str().to_string(), value))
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

pub(crate) fn is_reserved_artifact_name(value: &str) -> bool {
    value == REQUEST_ARTIFACT
}

pub(crate) fn node_has_artifact(node: &NodeDefinition) -> bool {
    match node.kind_name() {
        NodeKindName::Command | NodeKindName::Fanout | NodeKindName::Sequence => true,
        NodeKindName::Session => node.artifact.is_some() || node.is_isolated(),
    }
}

#[cfg(test)]
#[path = "reference_test.rs"]
mod reference_tests;
