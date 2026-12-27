use crate::adaptor::gateway::workflow::lua;
use crate::adaptor::gateway::workflow::schema::WorkflowDefinitionYaml;
use crate::adaptor::gateway::workflow::span_map::{child_path, index_path, YamlSpanMap};
use crate::domain::workflow::validation;
use crate::domain::workflow::validation::InvalidRuleKind;
use crate::domain::workflow::value_objects::diagnostic::{
    DiagnosticItem, DiagnosticSpan, DiagnosticStage, Severity,
};
use crate::domain::workflow::SessionPermission;
use crate::domain::workflow::{NodeKind, Rule, WorkflowDefinitionContent};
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
    pub(crate) fn new(
        code: impl Into<String>,
        severity: Severity,
        stage: DiagnosticStage,
        span: Option<DiagnosticSpan>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            severity,
            stage,
            span,
            message: message.into(),
            workflow_name: None,
            node_name: None,
            facet: None,
            field: None,
            file: None,
        }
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
            .any(|item| item.severity == Severity::Error)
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
                    "WFS001",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    Some(DiagnosticSpan::from_scan_error(&error)),
                    format!("YAML syntax error: {error}"),
                )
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
        .any(|item| item.severity == Severity::Error)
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
        node_spans: yaml_node_spans(&workflow, &span_map, raw_value.as_ref()),
        workflow: Some(workflow),
        diagnostics,
    }
}

fn yaml_node_spans(
    workflow: &WorkflowDefinitionContent,
    spans: &YamlSpanMap,
    raw: Option<&serde_json::Value>,
) -> NodeSpans {
    let nodes: HashMap<_, _> = workflow
        .nodes
        .iter()
        .map(|node| (node.name.as_str(), node))
        .collect();
    let mut pending: Vec<_> = workflow
        .nodes
        .iter()
        .filter_map(|node| {
            let path = child_path("nodes", &node.name);
            let body = raw?.get("nodes")?.get(&node.name)?;
            spans.key_span(&path).map(|span| (node, path, span, body))
        })
        .collect();
    let mut result = NodeSpans::new();
    while let Some((node, path, span, body)) = pending.pop() {
        result.insert(node.name.clone(), span);
        let (kind, children) = match &node.kind {
            NodeKind::Sequence(spec) => ("sequence", &spec.children),
            NodeKind::Fanout(spec) => ("fanout", &spec.children),
            _ => continue,
        };
        let list = format!("{path}.{kind}.children");
        for (index, entry) in children.iter().enumerate() {
            let Some(child) = nodes.get(entry.name.as_str()) else {
                continue;
            };
            let element = index_path(&list, index);
            let declaration = &body[kind]["children"][index];
            let (base, child_body) = match declaration.get(&entry.name) {
                Some(named) => (child_path(&element, &entry.name), named),
                None => (element, declaration),
            };
            let Some(child_kind) = ["session", "command", "sequence", "fanout"]
                .into_iter()
                .find(|key| child_body.get(*key).is_some())
            else {
                continue;
            };
            if let Some(span) = spans
                .key_span(&base)
                .or_else(|| spans.field_span(&child_path(&base, child_kind)))
            {
                pending.push((*child, base, span, child_body));
            }
        }
    }
    result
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
            let stage = DiagnosticStage::for_code(&error.code);
            let span = error
                .location
                .as_ref()
                .map(|location| lua_location_span(location, base));
            let mut item =
                DiagnosticItem::new(error.code, Severity::Error, stage, span, error.message)
                    .workflow(workflow_name_hint.unwrap_or("<unknown>"));
            if let Some(field) = error.field {
                item = item.field(field);
            }
            return WorkflowSourceDiagnostics {
                node_spans: Default::default(),
                workflow: None,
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
    let mut diagnostics = Vec::new();
    let workflow_name = workflow_name_hint.unwrap_or("<unknown>");
    let Some(root) = value.as_object() else {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS002",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.nearest_span(""),
                "workflow YAML must be a mapping",
            )
            .workflow(workflow_name),
        );
        return diagnostics;
    };

    check_allowed_fields(
        root,
        "",
        &["description", "schemas", "nodes"],
        span_map,
        workflow_name,
        None,
        &mut diagnostics,
    );

    let Some(nodes_value) = root.get("nodes") else {
        return diagnostics;
    };
    let Some(nodes) = nodes_value.as_object() else {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS002",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.field_span("nodes"),
                "nodes must be a mapping of node name to node definition",
            )
            .workflow(workflow_name)
            .field("nodes"),
        );
        return diagnostics;
    };
    // nodes マップの重複キーは serde-saphyr が raw parse 時点で拒否し、
    // deserialize エラー分類（WFS006）として報告される。
    for (node_name, node) in nodes {
        let node_name = node_name.as_str();
        let node_path = child_path("nodes", node_name);
        let Some(node_obj) = node.as_object() else {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS002",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&node_path),
                    "node must be a mapping",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("nodes"),
            );
            continue;
        };
        check_allowed_fields(
            node_obj,
            &node_path,
            &[
                "command",
                "session",
                "fanout",
                "sequence",
                "env",
                "artifact",
                "input",
                "completion",
                "worktree",
                // rules / inputs は下の WFS007（移設案内）で報告する。
                "inputs",
                "rules",
            ],
            span_map,
            workflow_name,
            Some(node_name),
            &mut diagnostics,
        );
        for moved_field in ["rules", "inputs"] {
            if node_obj.contains_key(moved_field) {
                diagnostics.push(
                    DiagnosticItem::new(
                        "WFS007",
                        Severity::Error,
                        DiagnosticStage::ParseShape,
                        span_map.field_span(&format!("{node_path}.{moved_field}")),
                        format!(
                            "node '{node_name}' cannot declare '{moved_field}': wiring moved to the children entries of the owning composite (sequence / fanout)"
                        ),
                    )
                    .workflow(workflow_name)
                    .node(node_name)
                    .field(moved_field),
                );
            }
        }
        let kind_count = ["command", "session", "fanout", "sequence"]
            .iter()
            .filter(|key| node_obj.contains_key(**key))
            .count();
        if kind_count != 1 {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS003",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&node_path),
                    format!(
                        "node '{node_name}' must contain exactly one kind block: command, session, fanout, or sequence"
                    ),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("kind"),
            );
        }
        check_command_env_shape(
            node_obj,
            &node_path,
            node_obj.contains_key("command"),
            span_map,
            workflow_name,
            node_name,
            &mut diagnostics,
        );
        if node_name == "request" || crate::domain::workflow::is_reserved_node_name(node_name) {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFR004",
                    Severity::Error,
                    DiagnosticStage::Resolve,
                    span_map.field_span(&node_path),
                    format!("node name '{node_name}' is reserved"),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("nodes"),
            );
        }
        if validation::validate_name(node_name).is_err() {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS006",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.field_span(&node_path),
                    format!("node name '{node_name}' is not a safe identifier"),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("nodes"),
            );
        }
        check_completion_shape(
            node_obj,
            &node_path,
            span_map,
            workflow_name,
            node_name,
            &mut diagnostics,
        );
        if let Some(input) = node_obj.get("input") {
            if !input.is_array() {
                diagnostics.push(
                    DiagnosticItem::new(
                        "WFS002",
                        Severity::Error,
                        DiagnosticStage::ParseShape,
                        span_map.field_span(&format!("{node_path}.input")),
                        format!("node '{node_name}' input must be a list of parameters"),
                    )
                    .workflow(workflow_name)
                    .node(node_name)
                    .field("input"),
                );
            }
        }
        if let Some(session) = node_obj
            .get("session")
            .and_then(serde_json::Value::as_object)
        {
            let session_path = format!("{node_path}.session");
            check_allowed_fields(
                session,
                &session_path,
                &["provider", "model", "permission", "lifetime", "facets"],
                span_map,
                workflow_name,
                Some(node_name),
                &mut diagnostics,
            );
            check_session_options(
                session,
                &session_path,
                span_map,
                workflow_name,
                node_name,
                &mut diagnostics,
            );
            if let Some(facets) = session.get("facets").and_then(serde_json::Value::as_object) {
                check_allowed_fields(
                    facets,
                    &format!("{node_path}.session.facets"),
                    &["policy", "knowledge", "instruction"],
                    span_map,
                    workflow_name,
                    Some(node_name),
                    &mut diagnostics,
                );
            }
        }
        check_composite_shape(
            node_obj,
            &node_path,
            span_map,
            workflow_name,
            node_name,
            &mut diagnostics,
        );
    }

    diagnostics
}

/// 合成子（sequence / fanout）ブロックと children エントリ（4形式）の形状を
/// span 付き多エラーで検査する。意味判定（供給元解決・ネスト検出等）は
/// domain の validate_all が担う。
fn check_composite_shape(
    node_obj: &serde_json::Map<String, serde_json::Value>,
    node_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    if let Some(sequence) = node_obj
        .get("sequence")
        .and_then(serde_json::Value::as_object)
    {
        let sequence_path = format!("{node_path}.sequence");
        check_allowed_fields(
            sequence,
            &sequence_path,
            &["entry", "children"],
            span_map,
            workflow_name,
            Some(node_name),
            diagnostics,
        );
        check_children_shape(
            sequence.get("children"),
            &sequence_path,
            span_map,
            workflow_name,
            node_name,
            diagnostics,
        );
    }
    if let Some(fanout) = node_obj
        .get("fanout")
        .and_then(serde_json::Value::as_object)
    {
        let fanout_path = format!("{node_path}.fanout");
        check_allowed_fields(
            fanout,
            &fanout_path,
            &["children", "items"],
            span_map,
            workflow_name,
            Some(node_name),
            diagnostics,
        );
        check_children_shape(
            fanout.get("children"),
            &fanout_path,
            span_map,
            workflow_name,
            node_name,
            diagnostics,
        );
    }
}

const CHILD_ENTRY_BODY_FIELDS: &[&str] = &[
    "command",
    "session",
    "fanout",
    "sequence",
    "env",
    "artifact",
    "input",
    "completion",
    "worktree",
    "inputs",
    "rules",
];

fn check_children_shape(
    children: Option<&serde_json::Value>,
    owner_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    let Some(children) = children else {
        return;
    };
    let Some(elements) = children.as_array() else {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS008",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.field_span(&format!("{owner_path}.children")),
                "children must be a list of entries",
            )
            .workflow(workflow_name)
            .node(node_name)
            .field("children"),
        );
        return;
    };
    for (index, element) in elements.iter().enumerate() {
        let element_path = index_path(&format!("{owner_path}.children"), index);
        if element.is_string() {
            continue;
        }
        let Some(element_obj) = element.as_object() else {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&element_path),
                    "children entry must be a node name or a mapping",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("children"),
            );
            continue;
        };
        if element_obj.is_empty() {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&element_path),
                    "children entry must not be empty",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("children"),
            );
            continue;
        }
        // 4形式の判別はキー集合で行う: 全キーが予約語なら④（無名エントリ）、
        // 非予約語キーがちょうど1つだけならそれが名前（②③）。
        let non_reserved: Vec<&String> = element_obj
            .keys()
            .filter(|key| !crate::domain::workflow::is_reserved_node_name(key))
            .collect();
        if non_reserved.is_empty() {
            // ④ 無名エントリ: 要素マップ全体が本体。
            check_child_body_shape(
                element_obj,
                &element_path,
                span_map,
                workflow_name,
                node_name,
                diagnostics,
            );
            continue;
        }
        let [first_key] = non_reserved.as_slice() else {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&element_path),
                    "children entry must be a single named key or an unnamed entry of reserved fields",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("children"),
            );
            continue;
        };
        let first_key = first_key.as_str();
        // ②③ 名前付きエントリ: 単一の名前キーの値が本体。
        if element_obj.len() != 1 {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&element_path),
                    format!("children entry '{first_key}' must be the only key in its mapping"),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("children"),
            );
            continue;
        }
        let entry_path = child_path(&element_path, first_key);
        let Some(body) = element_obj
            .get(first_key)
            .and_then(serde_json::Value::as_object)
        else {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&entry_path),
                    format!("children entry '{first_key}' must map to an entry body"),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("children"),
            );
            continue;
        };
        check_child_body_shape(
            body,
            &entry_path,
            span_map,
            workflow_name,
            node_name,
            diagnostics,
        );
    }
}

fn check_child_body_shape(
    body: &serde_json::Map<String, serde_json::Value>,
    body_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    check_completion_shape(
        body,
        body_path,
        span_map,
        workflow_name,
        node_name,
        diagnostics,
    );
    check_allowed_fields(
        body,
        body_path,
        CHILD_ENTRY_BODY_FIELDS,
        span_map,
        workflow_name,
        Some(node_name),
        diagnostics,
    );
    check_command_env_shape(
        body,
        body_path,
        body.contains_key("command"),
        span_map,
        workflow_name,
        node_name,
        diagnostics,
    );
    if let Some(rules) = body.get("rules").and_then(serde_json::Value::as_array) {
        check_rules_shape(
            rules,
            body_path,
            span_map,
            workflow_name,
            node_name,
            diagnostics,
        );
    }
    if let Some(inputs) = body.get("inputs") {
        if !inputs.is_object() {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS008",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.field_span(&format!("{body_path}.inputs")),
                    "inputs must be a mapping of parameter name to source",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("inputs"),
            );
        }
    }
    if let Some(session) = body.get("session").and_then(serde_json::Value::as_object) {
        let session_path = format!("{body_path}.session");
        check_session_options(
            session,
            &session_path,
            span_map,
            workflow_name,
            node_name,
            diagnostics,
        );
    }
    // インライン宣言（③④）の合成子はネストした children も形状検査する。
    check_composite_shape(
        body,
        body_path,
        span_map,
        workflow_name,
        node_name,
        diagnostics,
    );
}

fn check_completion_shape(
    body: &serde_json::Map<String, serde_json::Value>,
    body_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    let Some(completion) = body.get("completion") else {
        return;
    };
    if let Err(error) = super::completion_wire::parse_completion(completion) {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS002",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.field_span(&format!("{body_path}.completion")),
                error.to_string(),
            )
            .workflow(workflow_name)
            .node(node_name)
            .field("completion"),
        );
    }
}

fn check_session_options(
    session: &serde_json::Map<String, serde_json::Value>,
    session_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    for field in ["permission", "lifetime"] {
        let Some(value) = session.get(field) else {
            continue;
        };
        let result = value
            .as_str()
            .ok_or_else(|| format!("field '{field}' must be string"))
            .and_then(|text| {
                if field == "permission" {
                    text.parse::<SessionPermission>()
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                } else {
                    text.parse::<crate::domain::workflow::SessionLifetime>()
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }
            });
        if let Err(message) = result {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS002",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.field_span(&format!("{session_path}.{field}")),
                    message,
                )
                .workflow(workflow_name)
                .node(node_name)
                .field(field),
            );
        }
    }
}

fn check_command_env_shape(
    node: &serde_json::Map<String, serde_json::Value>,
    node_path: &str,
    is_command: bool,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    let Some(env) = node.get("env") else {
        return;
    };
    let env_path = format!("{node_path}.env");
    if !is_command {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS002",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.field_span(&env_path),
                "env can only be declared by command nodes",
            )
            .workflow(workflow_name)
            .node(node_name)
            .field("env"),
        );
        return;
    }
    let Some(entries) = env.as_object() else {
        diagnostics.push(
            DiagnosticItem::new(
                "WFS002",
                Severity::Error,
                DiagnosticStage::ParseShape,
                span_map.field_span(&env_path),
                "command env must be a mapping of environment variable names to input parameter references",
            )
            .workflow(workflow_name)
            .node(node_name)
            .field("env"),
        );
        return;
    };
    for (name, reference) in entries {
        let entry_path = child_path(&env_path, name);
        if let Err(error) = crate::domain::workflow::EnvironmentVariableName::new(name) {
            let (code, stage) = match &error {
                crate::domain::workflow::EnvironmentVariableNameError::Invalid(_) => {
                    ("WFS006", DiagnosticStage::ParseShape)
                }
                crate::domain::workflow::EnvironmentVariableNameError::Reserved(_) => {
                    ("WFR004", DiagnosticStage::Resolve)
                }
            };
            diagnostics.push(
                DiagnosticItem::new(
                    code,
                    Severity::Error,
                    stage,
                    span_map.field_span(&entry_path),
                    error.to_string(),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("env"),
            );
        }
        let Some(reference) = reference.as_str() else {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS002",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.field_span(&entry_path),
                    format!(
                        "command env '{name}' value must be an input parameter reference string"
                    ),
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("env"),
            );
            continue;
        };
        if let Err(error) = crate::domain::workflow::InputParameterRef::new(reference) {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFR003",
                    Severity::Error,
                    DiagnosticStage::Resolve,
                    span_map.field_span(&entry_path),
                    error,
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("env"),
            );
        }
    }
}

fn check_rules_shape(
    rules: &[serde_json::Value],
    base_path: &str,
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: &str,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    for (rule_index, rule) in rules.iter().enumerate() {
        let rule_path = index_path(&format!("{base_path}.rules"), rule_index);
        let Some(rule_obj) = rule.as_object() else {
            continue;
        };
        check_allowed_fields(
            rule_obj,
            &rule_path,
            &["when", "switch", "loop_guard", "next"],
            span_map,
            workflow_name,
            Some(node_name),
            diagnostics,
        );
        if let Some(on) = rule_obj.get("when").and_then(|when| when.get("on")) {
            if let Err(error) = super::predicate_wire::parse_predicate(on) {
                diagnostics.push(
                    DiagnosticItem::new(
                        "WFS002",
                        Severity::Error,
                        DiagnosticStage::ParseShape,
                        span_map.nearest_span(&format!("{rule_path}.when.on")),
                        error.to_string(),
                    )
                    .workflow(workflow_name)
                    .node(node_name)
                    .field("rules.when.on"),
                );
            }
        }
        let discriminator_count = ["when", "switch", "loop_guard"]
            .iter()
            .filter(|key| rule_obj.contains_key(**key))
            .count();
        if discriminator_count > 1 {
            diagnostics.push(
                DiagnosticItem::new(
                    "WFS003",
                    Severity::Error,
                    DiagnosticStage::ParseShape,
                    span_map.nearest_span(&rule_path),
                    "rule discriminator keys when, switch, and loop_guard are mutually exclusive",
                )
                .workflow(workflow_name)
                .node(node_name)
                .field("rules"),
            );
        }
    }
}

fn check_allowed_fields(
    map: &serde_json::Map<String, serde_json::Value>,
    path: &str,
    allowed: &[&str],
    span_map: &YamlSpanMap,
    workflow_name: &str,
    node_name: Option<&str>,
    diagnostics: &mut Vec<DiagnosticItem>,
) {
    for key in map.keys() {
        if allowed.contains(&key.as_str()) {
            continue;
        }
        let field_path = child_path(path, key);
        let mut item = DiagnosticItem::new(
            "WFS002",
            Severity::Error,
            DiagnosticStage::ParseShape,
            span_map.field_span(&field_path),
            format!("unknown workflow field '{key}' is not allowed here"),
        )
        .workflow(workflow_name)
        .field(key);
        if let Some(node_name) = node_name {
            item = item.node(node_name);
        }
        diagnostics.push(item);
    }
}

fn deserialize_error_diagnostic(
    error: &serde_saphyr::Error,
    span_map: &YamlSpanMap,
    workflow_name_hint: Option<&str>,
) -> DiagnosticItem {
    let mut options = serde_saphyr::RenderOptions::new(&UnlocatedMessage);
    options.snippets = serde_saphyr::SnippetMode::Off;
    let message = error.render_with_options(options);
    let code = if message.contains("duplicate") || message.contains("is duplicated") {
        "WFS006"
    } else if message.contains("children entry") || message.contains("inputs source") {
        "WFS008"
    } else if message.contains("unknown field") || message.contains("unknown variant") {
        "WFS002"
    } else if message.contains("kind block")
        || message.contains("requires sibling next")
        || message.contains("rule discriminator")
        || message.contains("invalid rule shape")
    {
        "WFS003"
    } else if message.contains("YAML") || message.contains("syntax") {
        "WFS001"
    } else {
        "WFS002"
    };
    let span = error
        .location()
        .map(DiagnosticSpan::from_location)
        .or_else(|| span_map.nearest_span(""));
    DiagnosticItem::new(
        code,
        Severity::Error,
        DiagnosticStage::ParseShape,
        span,
        format!("workflow shape error: {message}"),
    )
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
    let code = error.diagnostic_code();
    let stage = DiagnosticStage::for_code(code);
    let (node_name, field) = validation_error_context(error);
    let span = span_map.and_then(|map| span_for_validation_error(wf, error, map));
    let mut item = DiagnosticItem::new(code, Severity::Error, stage, span, error.to_string())
        .workflow(wf.name.clone());
    if let Some(node_name) = node_name {
        item = item.node(node_name);
    }
    if let Some(field) = field {
        item = item.field(field);
    }
    item
}

fn span_for_validation_error(
    wf: &WorkflowDefinitionContent,
    error: &validation::ValidationError,
    span_map: &YamlSpanMap,
) -> Option<DiagnosticSpan> {
    use validation::ValidationError;
    match error {
        ValidationError::InvalidSchema { schema, .. } => span_map
            .field_span(&format!("schemas.{schema}"))
            .or_else(|| span_map.field_span("schemas")),
        ValidationError::InvalidArtifactReference { .. } => span_map.field_span("nodes"),
        ValidationError::InvalidRules { node, kind, .. } => {
            entry_rule_span(wf, node, span_map, invalid_rule_suffix(wf, node, *kind))
        }
        ValidationError::UnreachableNode { node } => {
            node_base_path(wf, node).and_then(|path| span_map.nearest_span(&path))
        }
        _ => {
            let (node_name, field) = validation_error_context(error);
            match (node_name.as_deref(), field.as_deref()) {
                (Some(node_name), Some(field)) => node_field_path(wf, node_name, field)
                    .and_then(|path| span_map.field_span(&path))
                    .or_else(|| {
                        node_base_path(wf, node_name).and_then(|path| span_map.nearest_span(&path))
                    }),
                (Some(node_name), None) => {
                    node_base_path(wf, node_name).and_then(|path| span_map.nearest_span(&path))
                }
                (None, Some(field)) => span_map.field_span(field),
                (None, None) => span_map.nearest_span(""),
            }
        }
    }
}

/// children エントリ（entry_name はエントリの参照名）の YAML パス。
/// base = `nodes.<合成子>.<kind>.children[<index>]`。名前付き（②③）は
/// `<base>.<名前>` が本体のパスになる。
fn child_entry_base_paths(wf: &WorkflowDefinitionContent, entry_name: &str) -> Vec<String> {
    let mut bases = Vec::new();
    for node in &wf.nodes {
        let (kind_key, children) = match &node.kind {
            NodeKind::Sequence(sequence) => ("sequence", &sequence.children),
            NodeKind::Fanout(fanout) => ("fanout", &fanout.children),
            _ => continue,
        };
        for (index, entry) in children.iter().enumerate() {
            if entry.name == entry_name {
                let owner = child_path("nodes", &node.name);
                let element = index_path(&format!("{owner}.{kind_key}.children"), index);
                bases.push(child_path(&element, entry_name));
                bases.push(element);
            }
        }
    }
    bases
}

fn entry_rule_span(
    wf: &WorkflowDefinitionContent,
    entry_name: &str,
    span_map: &YamlSpanMap,
    suffix: Option<String>,
) -> Option<DiagnosticSpan> {
    let bases = child_entry_base_paths(wf, entry_name);
    if let Some(suffix) = &suffix {
        for base in &bases {
            if let Some(span) = span_map.field_span(&format!("{base}.{suffix}")) {
                return Some(span);
            }
        }
    }
    for base in &bases {
        if let Some(span) = span_map.field_span(&format!("{base}.rules")) {
            return Some(span);
        }
    }
    bases
        .first()
        .and_then(|base| span_map.nearest_span(base))
        .or_else(|| node_base_path(wf, entry_name).and_then(|path| span_map.nearest_span(&path)))
}

fn invalid_rule_suffix(
    wf: &WorkflowDefinitionContent,
    entry_name: &str,
    kind: InvalidRuleKind,
) -> Option<String> {
    match kind {
        InvalidRuleKind::WhenFieldNotBoolean => {
            entry_rule_index(wf, entry_name, |rule| matches!(rule, Rule::When { .. }))
                .map(|index| format!("{}.when.on", index_path("rules", index)))
        }
        InvalidRuleKind::SwitchFieldNotEnum
        | InvalidRuleKind::SwitchUnknownCase
        | InvalidRuleKind::SwitchMissingCases => {
            entry_rule_index(wf, entry_name, |rule| matches!(rule, Rule::Switch { .. }))
                .map(|index| format!("{}.switch.on", index_path("rules", index)))
        }
        InvalidRuleKind::SwitchExhaustiveHasNext | InvalidRuleKind::SwitchRequiresNext => {
            entry_rule_index(wf, entry_name, |rule| matches!(rule, Rule::Switch { .. }))
                .map(|index| format!("{}.next", index_path("rules", index)))
        }
        InvalidRuleKind::LoopGuardMaxIterations => entry_rule_index(wf, entry_name, |rule| {
            matches!(rule, Rule::LoopGuard { .. })
        })
        .map(|index| format!("{}.loop_guard.max_iterations", index_path("rules", index))),
        InvalidRuleKind::DiscriminatorWithoutArtifact => entry_rule_index(wf, entry_name, |rule| {
            matches!(rule, Rule::When { .. } | Rule::Switch { .. })
        })
        .map(|index| index_path("rules", index)),
        InvalidRuleKind::MultipleDiscriminators
        | InvalidRuleKind::MultipleLoopGuards
        | InvalidRuleKind::MultipleNextCatchAll
        | InvalidRuleKind::StandaloneNextWithDiscriminator
        | InvalidRuleKind::CycleWithoutLoopGuard => Some("rules".to_string()),
    }
}

fn entry_rule_index(
    wf: &WorkflowDefinitionContent,
    entry_name: &str,
    matches_rule: impl Fn(&Rule) -> bool,
) -> Option<usize> {
    for node in &wf.nodes {
        let children = match &node.kind {
            NodeKind::Sequence(sequence) => &sequence.children,
            NodeKind::Fanout(fanout) => &fanout.children,
            _ => continue,
        };
        for entry in children {
            if entry.name != entry_name {
                continue;
            }
            if let Some(index) = entry
                .rules
                .as_ref()
                .and_then(|rules| rules.iter().position(&matches_rule))
            {
                return Some(index);
            }
        }
    }
    None
}

fn node_base_path(wf: &WorkflowDefinitionContent, node_name: &str) -> Option<String> {
    wf.nodes
        .iter()
        .find(|node| node.name == node_name)
        .map(|node| child_path("nodes", &node.name))
}

fn node_field_path(wf: &WorkflowDefinitionContent, node_name: &str, field: &str) -> Option<String> {
    let base = node_base_path(wf, node_name)?;
    let suffix = match field {
        "provider" => format!("session.{field}"),
        "facets" => "session.facets".to_string(),
        "rules.next" => "rules".to_string(),
        field => field.to_string(),
    };
    Some(format!("{base}.{suffix}"))
}

/// ValidationError から node 名とフィールド名を抽出
fn validation_error_context(e: &validation::ValidationError) -> (Option<String>, Option<String>) {
    use validation::ValidationError;
    match e {
        ValidationError::EmptyName | ValidationError::InvalidChars { .. } => {
            (None, Some("name".to_string()))
        }
        ValidationError::EmptyNodes => (None, Some("nodes".to_string())),
        ValidationError::MissingEntryNode { .. } => (None, Some("nodes".to_string())),
        ValidationError::ReservedNodeName { name } => {
            (Some(name.clone()), Some("nodes".to_string()))
        }
        ValidationError::DuplicateNode { name } => (Some(name.clone()), Some("name".to_string())),
        ValidationError::EmptyChildren { node } => {
            (Some(node.clone()), Some("children".to_string()))
        }
        ValidationError::UnknownChildNode { node, .. }
        | ValidationError::DuplicateChildReference { node, .. }
        | ValidationError::RulesOnFanoutChildEntry { node, .. }
        | ValidationError::ChildReferenceViolation { node, .. }
        | ValidationError::CompositeInclusionCycle { node, .. } => {
            (Some(node.clone()), Some("children".to_string()))
        }
        ValidationError::SequenceEntryNotChild { node, .. } => {
            (Some(node.clone()), Some("sequence.entry".to_string()))
        }
        ValidationError::FanoutArtifactDeclaration { node }
        | ValidationError::SequenceArtifactDeclaration { node } => {
            (Some(node.clone()), Some("artifact".to_string()))
        }

        ValidationError::InvalidFanoutItemsReference { node, .. }
        | ValidationError::FanoutInputMismatch { node, .. } => {
            (Some(node.clone()), Some("fanout.items".to_string()))
        }
        ValidationError::InvalidInputWiring(violation) => {
            (Some(violation.node.clone()), Some("inputs".to_string()))
        }
        ValidationError::ReservedInputParameterName { node, .. } => {
            (Some(node.clone()), Some("input".to_string()))
        }
        ValidationError::UnknownRuleTarget { node, .. } => {
            (Some(node.clone()), Some("rules.next".to_string()))
        }
        ValidationError::InvalidRules { node, kind, .. } => (
            Some(node.clone()),
            Some(invalid_rule_field_name(*kind).to_string()),
        ),
        ValidationError::UnreachableNode { node } => {
            (Some(node.clone()), Some("nodes".to_string()))
        }
        ValidationError::MissingFacet { node } => (Some(node.clone()), Some("facets".to_string())),
        ValidationError::InvalidArtifactReference { .. } => (None, Some("nodes".to_string())),
        ValidationError::InvalidEnvironmentReference { node, .. } => {
            (Some(node.clone()), Some("env".to_string()))
        }
        ValidationError::EmptyCommand { node } => (Some(node.clone()), Some("command".to_string())),
        ValidationError::TooManyNodes { .. } => (None, Some("nodes".to_string())),
        ValidationError::TooManyFanoutChildren { node, .. } => {
            (Some(node.clone()), Some("children".to_string()))
        }
        ValidationError::UnknownSchemaRef { node, slot, .. }
        | ValidationError::InvalidSchemaRef { node, slot, .. } => {
            (Some(node.clone()), Some((*slot).to_string()))
        }
        ValidationError::InvalidSchema { .. } => (None, Some("schemas".to_string())),
        ValidationError::InvalidArtifactSchema { node, .. }
        | ValidationError::ReservedArtifactField { node, .. } => {
            (Some(node.clone()), Some("artifact".to_string()))
        }
    }
}

fn invalid_rule_field_name(kind: InvalidRuleKind) -> &'static str {
    match kind {
        InvalidRuleKind::WhenFieldNotBoolean => "rules.when.on",
        InvalidRuleKind::SwitchFieldNotEnum
        | InvalidRuleKind::SwitchUnknownCase
        | InvalidRuleKind::SwitchMissingCases => "rules.switch.on",
        InvalidRuleKind::SwitchExhaustiveHasNext
        | InvalidRuleKind::SwitchRequiresNext
        | InvalidRuleKind::MultipleNextCatchAll => "rules.next",
        InvalidRuleKind::LoopGuardMaxIterations => "rules.loop_guard.max_iterations",
        InvalidRuleKind::DiscriminatorWithoutArtifact
        | InvalidRuleKind::MultipleDiscriminators
        | InvalidRuleKind::MultipleLoopGuards
        | InvalidRuleKind::StandaloneNextWithDiscriminator
        | InvalidRuleKind::CycleWithoutLoopGuard => "rules",
    }
}

#[cfg(test)]
#[path = "diagnostics_test.rs"]
mod diagnostics_tests;
