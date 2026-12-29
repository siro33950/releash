use crate::adaptor::gateway::workflow::lua;
use crate::adaptor::gateway::workflow::schema::WorkflowDefinitionYaml;
use crate::adaptor::gateway::workflow::span_map::{child_path, YamlSpanMap};
use crate::domain::workflow::validation;
use crate::domain::workflow::value_objects::diagnostic::{
    DiagnosticItem, DiagnosticSpan, Severity,
};
use crate::domain::workflow::DefinitionErrorKind as ErrorKind;
use crate::domain::workflow::{DiagnosticKind, WorkflowDefinitionContent};
use std::collections::HashMap;
use std::path::Path;

/// 診断 DTO の構築は、外部世界（YAML parser / validation error）を診断語彙へ写す
/// gateway の責務であり、wire model 側には置かない。
impl DiagnosticSpan {
    pub(crate) fn from_location(location: serde_saphyr::Location) -> Self {
        let line = usize::try_from(location.line()).unwrap_or(usize::MAX);
        let col = usize::try_from(location.column()).unwrap_or(usize::MAX);
        Self {
            source: None,
            start_line: line,
            start_col: col,
            end_line: line,
            end_col: col.saturating_add(1),
        }
    }

    pub(crate) fn from_scan_error(error: &serde_saphyr::granit_parser::ScanError) -> Self {
        let marker = error.marker();
        Self {
            source: None,
            start_line: marker.line(),
            start_col: marker.col() + 1,
            end_line: marker.line(),
            end_col: marker.col() + 2,
        }
    }
}
impl DiagnosticItem {
    pub(crate) fn span(mut self, span: Option<DiagnosticSpan>) -> Self {
        self.span = span;
        self
    }

    pub(crate) fn workflow(mut self, name: impl Into<String>) -> Self {
        self.workflow_name = Some(name.into());
        self
    }

    pub(crate) fn node(mut self, name: impl Into<String>) -> Self {
        self.node_name = Some(name.into());
        self
    }

    pub(crate) fn field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

pub(super) type NodeSpans = HashMap<String, DiagnosticSpan>;
#[derive(Debug, Clone)]
pub struct WorkflowSourceDiagnostics {
    pub workflow: Option<WorkflowDefinitionContent>,
    pub(crate) node_spans: NodeSpans,
    pub diagnostics: Vec<DiagnosticItem>,
}

impl WorkflowSourceDiagnostics {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|item| item.severity() == Severity::Error)
    }
}

pub fn diagnose_workflow_source(
    source: &str,
    workflow_name_hint: Option<&str>,
) -> WorkflowSourceDiagnostics {
    let span_map = match YamlSpanMap::parse(source) {
        Ok(span_map) => span_map,
        Err(error) => {
            return WorkflowSourceDiagnostics {
                node_spans: Default::default(),
                workflow: None,
                diagnostics: vec![DiagnosticItem::new(
                    DiagnosticKind::Syntax,
                    format!("YAML syntax error: {error}"),
                )
                .span(Some(DiagnosticSpan::from_scan_error(&error)))
                .workflow(workflow_name_hint.unwrap_or("<unknown>"))],
            };
        }
    };

    let raw_value = serde_saphyr::from_str::<serde_json::Value>(source).ok();
    let mut diagnostics = raw_value
        .as_ref()
        .map(|value| parse_shape_diagnostics(value, &span_map, workflow_name_hint))
        .unwrap_or_default();

    if diagnostics
        .iter()
        .any(|item| item.severity() == Severity::Error)
    {
        normalize_invalid_source_workflow_name(&mut diagnostics, workflow_name_hint);
        return WorkflowSourceDiagnostics {
            node_spans: Default::default(),
            workflow: None,
            diagnostics,
        };
    }

    let workflow = match serde_saphyr::from_str::<WorkflowDefinitionYaml>(source) {
        Ok(mut workflow) => {
            workflow.name = workflow_name_hint.unwrap_or("workflow").into();
            workflow.into_content()
        }
        Err(error) => {
            diagnostics.push(deserialize_error_diagnostic(
                &error,
                &span_map,
                workflow_name_hint,
            ));
            return WorkflowSourceDiagnostics {
                node_spans: Default::default(),
                workflow: None,
                diagnostics,
            };
        }
    };

    diagnostics.extend(diagnose_workflow_definition(&workflow, Some(&span_map)));
    WorkflowSourceDiagnostics {
        node_spans: yaml_node_spans(&workflow, &span_map),
        workflow: Some(workflow),
        diagnostics,
    }
}

fn yaml_node_spans(workflow: &WorkflowDefinitionContent, spans: &YamlSpanMap) -> NodeSpans {
    workflow
        .nodes
        .iter()
        .filter_map(|node| {
            spans
                .key_span(&child_path("nodes", &node.name))
                .map(|span| (node.name.clone(), span))
        })
        .collect()
}

pub(crate) fn diagnose_workflow_definition(
    wf: &WorkflowDefinitionContent,
    span_map: Option<&YamlSpanMap>,
) -> Vec<DiagnosticItem> {
    let mut items = Vec::new();
    for error in validation::validate_all(wf) {
        items.push(validation_error_to_diagnostic(wf, &error, span_map));
    }
    items
}

pub(super) fn diagnose_rendered(
    loaded: &lua::LuaDocument,
    hint: Option<&str>,
) -> WorkflowSourceDiagnostics {
    let mut result = diagnose_workflow_source(&loaded.yaml, hint);
    if result.workflow.is_none() {
        loaded.assign_node_names(&mut result.diagnostics);
    }
    result
}

#[cfg(feature = "test-support")]
pub fn diagnose_lua_workflow_source(
    source_name: &str,
    source: &str,
    workflows_dir: &Path,
    workflow_name_hint: Option<&str>,
) -> WorkflowSourceDiagnostics {
    diagnose_layered_lua_workflow_source(
        &lua::test_origins(workflows_dir),
        source_name,
        source,
        workflows_dir,
        workflow_name_hint,
    )
}
pub(super) fn diagnose_layered_lua_workflow_source(
    origins: &crate::domain::workflow::DefinitionOrigins,
    source_name: &str,
    source: &str,
    workflows_dir: &Path,
    workflow_name_hint: Option<&str>,
) -> WorkflowSourceDiagnostics {
    let base = std::fs::canonicalize(workflows_dir).ok();
    diagnose_lua_source(
        origins,
        source_name,
        source,
        base.as_deref(),
        workflow_name_hint,
    )
}

fn diagnose_lua_source(
    origins: &crate::domain::workflow::DefinitionOrigins,
    source_name: &str,
    source: &str,
    base: Option<&Path>,
    workflow_name_hint: Option<&str>,
) -> WorkflowSourceDiagnostics {
    let loaded = match lua::render(source_name, source, origins, Default::default()) {
        Ok(loaded) => loaded,
        Err(error) => {
            let known = [
                DiagnosticKind::LuaSyntax,
                DiagnosticKind::LuaRequire,
                DiagnosticKind::LuaEvaluation,
                DiagnosticKind::Definition(ErrorKind::UnknownField),
                ErrorKind::MissingField.into(),
                ErrorKind::InvalidValue.into(),
                ErrorKind::UnresolvedReference.into(),
            ]
            .into_iter()
            .find(|kind| kind.code() == error.code);
            let (kind, message) = match known {
                Some(kind) => (kind, error.message),
                None => (
                    DiagnosticKind::LuaEvaluation,
                    format!("unrecognized Lua diagnostic: {error}"),
                ),
            };
            let mut item = DiagnosticItem::new(kind, message)
                .workflow(workflow_name_hint.unwrap_or("<unknown>"))
                .span(
                    error
                        .location
                        .as_ref()
                        .map(|loc| lua_location_span(loc, base)),
                );
            item.field = error.field;
            return WorkflowSourceDiagnostics {
                workflow: None,
                node_spans: Default::default(),
                diagnostics: vec![item],
            };
        }
    };
    let mut result = diagnose_rendered(&loaded, workflow_name_hint);
    result.node_spans = loaded
        .node_locations
        .iter()
        .map(|(node, location)| (node.clone(), lua_location_span(location, base)))
        .collect();
    for item in &mut result.diagnostics {
        item.span = item
            .node_name
            .as_ref()
            .and_then(|name| result.node_spans.get(name))
            .or_else(|| result.node_spans.get("main"))
            .cloned();
    }
    result
}
fn lua_span(source: &str, line: usize) -> DiagnosticSpan {
    DiagnosticSpan {
        source: Some(source.to_string()),
        start_line: line,
        start_col: 1,
        end_line: line,
        end_col: 2,
    }
}

fn lua_location_span(
    location: &crate::infrastructure::lua::LuaSourceLocation,
    base: Option<&Path>,
) -> DiagnosticSpan {
    let source = Path::new(&location.source);
    let display_source = if source.is_absolute() {
        base.and_then(|base| source.strip_prefix(base).ok())
            .map(|relative| relative.to_string_lossy().into_owned())
            .unwrap_or_else(|| location.source.clone())
    } else {
        location.source.clone()
    };
    lua_span(&display_source, location.line)
}

fn normalize_invalid_source_workflow_name(
    diagnostics: &mut [DiagnosticItem],
    workflow_name_hint: Option<&str>,
) {
    let Some(name) = workflow_name_hint else {
        return;
    };
    for item in diagnostics {
        item.workflow_name = Some(name.to_string());
    }
}

fn parse_shape_diagnostics(
    value: &serde_json::Value,
    span_map: &YamlSpanMap,
    workflow_name_hint: Option<&str>,
) -> Vec<DiagnosticItem> {
    let mut items = Vec::new();
    if let Some(fields) = value.as_object() {
        for key in fields
            .keys()
            .filter(|k| !matches!(k.as_str(), "description" | "schemas" | "nodes"))
        {
            items.push(
                DiagnosticItem::new(
                    DiagnosticKind::Definition(ErrorKind::UnknownField),
                    format!("unknown field '{key}'"),
                )
                .workflow(workflow_name_hint.unwrap_or("<unknown>"))
                .field(key)
                .span(span_map.key_span(key)),
            );
        }
    }
    let Some(nodes) = value.get("nodes").and_then(serde_json::Value::as_object) else {
        return items;
    };
    for (name, node) in nodes {
        let path = child_path("nodes", name);
        let mut report = |kind, field: &str, message: String| {
            items.push(
                DiagnosticItem::new(kind, message)
                    .workflow(workflow_name_hint.unwrap_or("<unknown>"))
                    .node(name)
                    .field(field)
                    .span(span_map.field_span(&child_path(&path, field))),
            )
        };
        let Some(fields) = node.as_object() else {
            continue;
        };
        for (key, value) in fields {
            match key.as_str() {
                "approval" | "isolated" if !value.is_boolean() => report(
                    ErrorKind::InvalidValue.into(),
                    key,
                    format!("field '{key}' must be boolean"),
                ),
                "command" | "session" | "sequence" | "fanout" | "input" | "approval"
                | "isolated" | "artifact" => (),
                _ => report(
                    DiagnosticKind::Definition(ErrorKind::UnknownField),
                    key,
                    format!("unknown field '{key}'"),
                ),
            }
        }
        for kind in ["session", "command"] {
            let Some(block) = node.get(kind).and_then(serde_json::Value::as_object) else {
                continue;
            };
            if let Some((error, message)) =
                super::schema::block_field_error(kind, block.keys().map(String::as_str))
            {
                report(error.into(), kind, message);
                continue;
            }
            if kind == "session"
                && block["provider"]
                    .as_str()
                    .and_then(super::schema::provider_kind)
                    .is_none()
            {
                report(
                    ErrorKind::InvalidValue.into(),
                    "session.provider",
                    format!(
                        "field 'provider' must be {}",
                        super::schema::PROVIDERS.join(" or ")
                    ),
                );
            }
            if let Some(prompts) = block.get("prompts").and_then(serde_json::Value::as_object) {
                if let Some((error, message)) =
                    super::schema::block_field_error("prompts", prompts.keys().map(String::as_str))
                {
                    report(error.into(), "session.prompts", message);
                }
            }
        }
        for kind in ["sequence", "fanout"] {
            let Some(composite) = node.get(kind).and_then(serde_json::Value::as_object) else {
                continue;
            };
            if node.get("artifact").is_some_and(serde_json::Value::is_null) {
                report(
                    ErrorKind::UnknownField.into(),
                    "artifact",
                    "unknown field 'artifact'".into(),
                );
            }
            for key in composite.keys().filter(|key| *key != "children") {
                report(
                    DiagnosticKind::Definition(ErrorKind::UnknownField),
                    kind,
                    format!("unknown field '{key}'"),
                )
            }
            let Some(children) = composite
                .get("children")
                .and_then(serde_json::Value::as_array)
            else {
                continue;
            };
            for (index, child) in children.iter().enumerate() {
                let field = format!("{kind}.children[{index}]");
                let mut body = None;
                if let Some(map) = child.as_object() {
                    if map.len() != 1
                        || map.iter().any(|(key, value)| {
                            matches!(key.as_str(), "command" | "session" | "fanout" | "sequence")
                                && !value.is_object()
                        })
                    {
                        report(
                            DiagnosticKind::Definition(ErrorKind::UnknownField),
                            &field,
                            "unknown field in child".into(),
                        );
                        continue;
                    }
                    body = map.values().next().and_then(serde_json::Value::as_object);
                }
                if let Err((kind, message)) = super::schema::check_child_fields(
                    kind,
                    body.into_iter().flat_map(|v| {
                        v.iter()
                            .filter(|(key, value)| {
                                kind != "sequence" || *key != "next" || !value.is_null()
                            })
                            .map(|(key, _)| key.as_str())
                    }),
                ) {
                    report(kind, &field, message);
                    continue;
                }
                if let Some(guard) = body
                    .and_then(|v| v.get("loop_guard"))
                    .and_then(serde_json::Value::as_object)
                {
                    if let Some((error, message)) = super::schema::block_field_error(
                        "loop_guard",
                        guard.keys().map(String::as_str),
                    ) {
                        report(error.into(), &field, message);
                    } else if super::schema::max_iterations(&guard["max_iterations"]).is_none() {
                        report(
                            ErrorKind::InvalidValue.into(),
                            &field,
                            "invalid value for 'max_iterations'".into(),
                        );
                    } else if !guard["on_exhausted"].is_string() {
                        report(
                            ErrorKind::InvalidValue.into(),
                            &field,
                            "invalid value for 'on_exhausted'".into(),
                        );
                    }
                }
                if body
                    .and_then(|b| b.get("each"))
                    .is_some_and(|v| !v.is_string())
                {
                    report(
                        ErrorKind::InvalidValue.into(),
                        &field,
                        "field 'each' must be ReleashInput".into(),
                    );
                }
                if kind == "sequence" {
                    if let Some(next) = body
                        .and_then(|v| v.get("next"))
                        .and_then(serde_json::Value::as_object)
                    {
                        if let Some((error, message)) = super::schema::block_field_error(
                            "next",
                            next.keys().map(String::as_str),
                        ) {
                            report(error.into(), &field, message);
                        } else if next.get("check").is_some_and(|v| !v.is_string()) {
                            report(
                                ErrorKind::InvalidValue.into(),
                                &field,
                                "invalid value for 'check'".into(),
                            );
                        }
                    }
                }
            }
        }
    }
    items
}

fn deserialize_error_diagnostic(
    error: &serde_saphyr::Error,
    span_map: &YamlSpanMap,
    workflow_name_hint: Option<&str>,
) -> DiagnosticItem {
    let mut options = serde_saphyr::RenderOptions::new(&UnlocatedMessage);
    options.snippets = serde_saphyr::SnippetMode::Off;
    let message = error.render_with_options(options);
    let kind = if message.contains("duplicate") {
        ErrorKind::DuplicateName.into()
    } else if message.contains("unknown field") {
        DiagnosticKind::Definition(ErrorKind::UnknownField)
    } else if message.contains("missing field") {
        ErrorKind::MissingField.into()
    } else if message.contains("input parameter reference") {
        ErrorKind::InvalidIdentifier.into()
    } else {
        ErrorKind::InvalidValue.into()
    };
    let span = error
        .location()
        .map(DiagnosticSpan::from_location)
        .or_else(|| span_map.nearest_span(""));
    DiagnosticItem::new(kind, message)
        .span(span)
        .workflow(workflow_name_hint.unwrap_or("<unknown>"))
}

struct UnlocatedMessage;

impl serde_saphyr::Localizer for UnlocatedMessage {
    fn attach_location<'a>(
        &self,
        base: std::borrow::Cow<'a, str>,
        _: serde_saphyr::Location,
    ) -> std::borrow::Cow<'a, str> {
        base
    }
}

impl serde_saphyr::MessageFormatter for UnlocatedMessage {
    fn localizer(&self) -> &dyn serde_saphyr::Localizer {
        self
    }

    fn format_message<'a>(&self, err: &'a serde_saphyr::Error) -> std::borrow::Cow<'a, str> {
        match err {
            serde_saphyr::Error::AliasError { msg, .. } => {
                static LOCATION_SUFFIX: std::sync::LazyLock<regex::Regex> =
                    std::sync::LazyLock::new(|| {
                        regex::Regex::new(
                            r"(?: at line \d+, column \d+| \(defined at line \d+, column \d+\))+$",
                        )
                        .unwrap()
                    });
                LOCATION_SUFFIX.replace(msg, "")
            }
            _ => serde_saphyr::DefaultMessageFormatter.format_message(err),
        }
    }
}

fn validation_error_to_diagnostic(
    wf: &WorkflowDefinitionContent,
    error: &validation::ValidationError,
    span_map: Option<&YamlSpanMap>,
) -> DiagnosticItem {
    let span = span_map.and_then(|map| span_for_validation_error(wf, error, map));
    let mut item = DiagnosticItem::new(error.kind.into(), error.to_string())
        .span(span)
        .workflow(wf.name.clone());
    if let Some(node) = &error.node {
        item = item.node(node.clone());
    }
    if let Some(field) = &error.field {
        item = item.field(field.clone());
    }
    item
}

fn span_for_validation_error(
    wf: &WorkflowDefinitionContent,
    error: &validation::ValidationError,
    span_map: &YamlSpanMap,
) -> Option<DiagnosticSpan> {
    let field = error.field.as_deref().unwrap_or("nodes");
    let Some(node) = error.node.as_ref().and_then(|n| wf.node_by_name(n)) else {
        return span_map.field_span(field);
    };
    let path = child_path("nodes", &node.name);
    if let Some(child) = field.strip_prefix("children.") {
        let name = child.split('.').next()?;
        let (kind, index) = if let Some(seq) = node.sequence() {
            (
                "sequence",
                seq.children.iter().position(|c| c.name == name)?,
            )
        } else {
            ("fanout", node.fanout()?.artifact_keys().child_index(name)?)
        };
        return span_map.nearest_span(&format!("{path}.{kind}.children[{index}].{child}"));
    }
    if field == "children" && (node.is_sequence() || node.is_fanout()) {
        let kind = if node.is_sequence() {
            "sequence"
        } else {
            "fanout"
        };
        return span_map.field_span(&format!("{path}.{kind}.children"));
    }
    span_map.field_span(&child_path(&path, field))
}

#[cfg(test)]
#[path = "diagnostics_test.rs"]
mod diagnostics_tests;
