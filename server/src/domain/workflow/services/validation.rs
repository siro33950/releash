//! workflow 定義の検査。
//!
//! 定義の誤りは、型（field の有無と値の形）、参照の解決、名前の規則のどれかで検出する。
//! 構文ごとの専用の検査と、専用の誤りの種類は持たない。YAML と Lua は同じ定義
//! （`WorkflowDefinitionContent`）になり、検査はその定義に 1 回だけ行う。

use super::{contract_schema, reference};
use crate::domain::workflow::value_objects::{MAX_FANOUT_CHILDREN, MAX_NODES_PER_WORKFLOW};
use crate::domain::workflow::{
    DefinitionErrorKind, WorkflowDefinitionContent, WorkflowDefinitionName, WorkflowError,
};
use crate::domain::workflow::{
    FieldPath, NameSite, NameViolation, Next, NodeDefinition, NodeKind, SchemaDef, SequenceSpec,
    ValueRef,
};
use std::collections::{HashMap, HashSet};
use std::fmt;
use DefinitionErrorKind::*;

/// 定義の検査が見つけた誤り 1 件。
///
/// 種類は、定義の誤りの種類（[`DefinitionErrorKind`]）で表す。知らせ（Info）の種類と、
/// 定義を読めない誤りの種類は持てない。対象は、Node の名前と field で示す。誤りごとの型は設けない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationError {
    /// 誤りの種類。
    pub kind: DefinitionErrorKind,
    /// 誤りのある Node の名前。Node に属さない誤り（workflow 名、`schemas`、Node の数）では None。
    pub node: Option<String>,
    /// 誤りのある field。定義に書く名前で、Node の定義からの道を `.` で区切って書く。
    /// children の要素の field は `children.<子の名前>.<field>` と書く（例: `children.review.next`）。
    /// Node に属さない誤りでは、定義の最上位の field（`schemas`、`nodes`）である。
    pub field: Option<String>,
    /// Diagnostic の message にする文。YAML と Lua で同じ誤りは、同じ文になる。
    pub message: String,
}

impl ValidationError {
    /// Node に属さない誤りを作る。
    pub fn new(kind: DefinitionErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            node: None,
            field: None,
            message: message.into(),
        }
    }

    /// 対象の Node を足す。
    pub fn node(mut self, node: impl Into<String>) -> Self {
        self.node = Some(node.into());
        self
    }

    /// 対象の field を足す。
    pub fn field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ValidationError {}

/// workflow 名 `name` が名前の規則に合うかを決める。
///
/// workflow 名を作れるか（`WorkflowDefinitionName::new`）で決める。名前の規則そのものは
/// `NameSite::Workflow` の `NameSite::check` にあり、`WorkflowDefinitionName::new` がそれを呼ぶ。
/// 作れない名前は、空の名前も含めて、識別子の規則に合わない誤り
/// （`DefinitionErrorKind::InvalidIdentifier`）で失敗する。
pub fn validate_name(name: &str) -> Result<(), ValidationError> {
    WorkflowDefinitionName::new(name)
        .map(|_| ())
        .map_err(|e| ValidationError::new(InvalidIdentifier, e.to_string()).field("name"))
}

pub fn validate_workflow_shape(workflow: &WorkflowDefinitionContent) -> Result<(), WorkflowError> {
    if workflow.nodes.is_empty() {
        return Err(WorkflowError::NoNodes);
    }
    Ok(())
}

/// 定義 `workflow` の誤りを、見つけた分だけ全部返す。誤りが無ければ空である。
///
/// 確かめるのは、定義の型（`WorkflowDefinitionContent`）で表せる値のうち、型では閉じていない規則である。
/// 未知の field、必須の field の欠落、値の形の違いのうち、型で閉じてあるもの（`next` の無い Sequence の子、
/// `default` の無い enum の分岐、boolean でない `approval`、1 未満の `max_iterations` など）は、
/// 定義を読む側が、この型を作れないことで検出する。ここには届かない。
///
/// 名前の規則（どの名前も `NameSite::check` で確かめる）:
/// - `InvalidIdentifier`: workflow 名、Node 名、input のパラメータ名、Contract 名、Contract の property 名、
///   参照（`inputs` の供給元、`env`、`each`、`check`、`match`）の field path の段が、識別子の規則に合わない。
/// - `ReservedName`: Node 名、input のパラメータ名、Contract 名に予約語を使った。Artifact の Contract の
///   直下に予約された field（すべての Node の `worktree`、Command の `ok`・`exit_code`・`stdout`・
///   `stderr`・`duration`）を宣言した。
/// - `DuplicateName`: 同じ名前の Node が複数ある。同じ Sequence か Fanout の children に、同じ Node を
///   複数回置いた。
///
/// 参照の解決（`UnresolvedReference`）:
/// - children の要素が、`nodes` に無い Node を指す。
/// - 辺の行き先（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）が、
///   同じ Sequence の子でも `exit` でもない。
/// - `check` と `match` が、その子の Node の Artifact 以外を指す。指す先が、`check` では boolean の field、
///   `match` では string の列挙の field でない。`cases` のキーが列挙の値に無い。`required` でない field は
///   指せる。値が無いときの行き先は、`fail` と `default` が決める。
/// - `each` が、Fanout 自身の input か、その field の配列を指さない。配列の要素の型が、`item` を配線した
///   子の input の Contract と合わない。型は、Fanout 自身の input の Contract で確かめる。Contract の無い
///   input を指す `each` の型は確かめない。
/// - `inputs` の供給元が、その場所で使える値を指さない。Sequence の子では `request`、同じ Sequence の
///   ほかの Node の Artifact、親の Sequence の input である。Fanout の子では `request`、Fanout 自身の
///   input と、`each` を書いた子に限って `item` である。その子自身の Artifact を指す供給元、兄弟の Node と
///   親の input の両方に一致する供給元、Contract から辿れない field、子が宣言していない input への配線も、
///   この誤りである。供給元の型が配線先の input の Contract と合うかは、`item` のほかは確かめない。
/// - `env` が、Command が宣言した input か、その Contract から辿れる field を指さない。
/// - `artifact` と `input` の Contract、Contract の array の要素が、`schemas` に無い名前を指す。
/// - `main` から到達できない Node がある。同じ Node を複数の Sequence か Fanout の子にした。`main` を
///   子にした。Sequence か Fanout が、children を通じて自分自身を含む。
///
/// 配線の無い input（`UnwiredInput`）:
/// - Sequence の子と Fanout の子が宣言した input のうち、children の要素の `inputs` に無いものがある。
///   input が 1 つだけの子にも、`each` を書いた子にも、例外は無い。
///
/// 型のうち、ここで確かめるもの:
/// - `UnknownField`: Sequence か Fanout に `artifact` を書いた。
/// - `MissingField`: `main` の Node が無い。Sequence の辺が作るループに、`loop_guard` を書いた子が無い。
/// - `InvalidValue`: `nodes` が空である。Sequence か Fanout の `children` が空である。Command の `run` が
///   空である。Node の数が `MAX_NODES_PER_WORKFLOW` を超える。Fanout の children の数が
///   `MAX_FANOUT_CHILDREN` を超える。Session か Command の `artifact` の Contract が object でない。
///   Contract の宣言が規則（`required` の field が `properties` にある、列挙値が空でない）に合わない。
///
/// workflow 名の誤り、`nodes` が空の誤り、`main` が無い誤り、Node 名の重複があるときは、後の検査の前提が
/// 崩れるので、その誤りだけを返す。Contract の宣言と指定の誤りは、合わせて最初に見つけた 1 件だけを返す。
/// `prompts` のパスとファイルは、ここでは確かめない（`WorkflowDefinition::diagnostics`）。
pub fn validate_all(workflow: &WorkflowDefinitionContent) -> Vec<ValidationError> {
    if let Err(error) = validate_name(&workflow.name) {
        return vec![error];
    }
    if validate_workflow_shape(workflow).is_err() {
        return vec![ValidationError::new(InvalidValue, "nodes must not be empty").field("nodes")];
    }
    if workflow.entry_node().is_none() {
        return vec![
            ValidationError::new(MissingField, "missing required field 'main'").field("nodes"),
        ];
    }
    let mut seen = HashSet::new();
    for node in &workflow.nodes {
        if !seen.insert(&node.name) {
            return vec![ValidationError::new(
                DuplicateName,
                format!("duplicate node '{}'", node.name),
            )
            .node(&node.name)];
        }
    }
    if workflow.nodes.len() > MAX_NODES_PER_WORKFLOW {
        return vec![ValidationError::new(
            InvalidValue,
            format!("nodes exceeds {MAX_NODES_PER_WORKFLOW}"),
        )
        .field("nodes")];
    }
    let mut errors = validate_contracts(workflow)
        .err()
        .into_iter()
        .collect::<Vec<_>>();
    let mut owners = HashMap::new();
    for node in &workflow.nodes {
        let mut report = |kind, field: String, message: String| {
            errors.push(
                ValidationError::new(kind, message)
                    .node(&node.name)
                    .field(field),
            )
        };
        if let Err(e) = check_name(NameSite::Node, &node.name) {
            report(e.kind, "name".into(), e.message)
        }
        let mut parameters = HashSet::new();
        for param in &node.input {
            if let Err(e) = check_name(NameSite::InputParameter, &param.name) {
                report(e.kind, "input".into(), e.message)
            }
            if !parameters.insert(&param.name) {
                report(
                    DuplicateName,
                    "input".into(),
                    format!("duplicate input '{}'", param.name),
                )
            }
        }
        match &node.kind {
            NodeKind::Command(cmd) => {
                if cmd.run.trim().is_empty() {
                    report(
                        InvalidValue,
                        "command.run".into(),
                        "run must not be empty".into(),
                    )
                }
                for (key, r) in &cmd.env {
                    if input_schema(workflow, node, r.parameter(), r.field_path()).is_err() {
                        report(
                            UnresolvedReference,
                            format!("command.env.{}", key.as_str()),
                            unresolved(&r.as_string()),
                        )
                    }
                }
            }
            NodeKind::Fanout(spec) => {
                if spec.children.is_empty() || spec.children.len() > MAX_FANOUT_CHILDREN {
                    report(
                        InvalidValue,
                        "children".into(),
                        format!("expected 1..={MAX_FANOUT_CHILDREN} children"),
                    )
                }
                for c in &spec.children {
                    validate_child(
                        workflow,
                        node,
                        &c.name,
                        &c.inputs,
                        c.each.as_ref(),
                        &mut owners,
                        &mut report,
                    );
                }
            }
            NodeKind::Sequence(spec) => {
                if spec.children.is_empty() {
                    report(
                        InvalidValue,
                        "children".into(),
                        "children must not be empty".into(),
                    )
                }
                for c in &spec.children {
                    validate_child(
                        workflow,
                        node,
                        &c.name,
                        &c.inputs,
                        None,
                        &mut owners,
                        &mut report,
                    );
                }
                validate_edges(workflow, spec, &mut report);
            }
            NodeKind::Session(_) => (),
        }
    }
    let mut reachable = HashSet::from([workflow.entry.as_str()]);
    for _ in 0..workflow.nodes.len() {
        let count = reachable.len();
        for (&child, &parent) in &owners {
            if reachable.contains(parent) {
                reachable.insert(child);
            }
        }
        if reachable.len() == count {
            break;
        }
    }
    for node in &workflow.nodes {
        if !reachable.contains(node.name.as_str()) {
            errors.push(
                ValidationError::new(
                    UnresolvedReference,
                    format!("node '{}' unreachable from main", node.name),
                )
                .node(&node.name)
                .field("nodes"),
            )
        }
    }
    errors
}
fn unresolved(value: &str) -> String {
    format!("unresolved reference '{value}'")
}
fn check_name(site: NameSite, name: &str) -> Result<(), ValidationError> {
    site.check(name).map_err(|e| match e {
        NameViolation::NotIdentifier => {
            ValidationError::new(InvalidIdentifier, format!("invalid identifier '{name}'"))
        }
        NameViolation::Reserved => {
            ValidationError::new(ReservedName, format!("reserved name '{name}'"))
        }
    })
}
fn contract<'a>(
    wf: &'a WorkflowDefinitionContent,
    name: &str,
) -> Result<&'a SchemaDef, ValidationError> {
    check_name(NameSite::Contract, name)?;
    wf.schemas
        .get(name)
        .ok_or_else(|| ValidationError::new(UnresolvedReference, unresolved(name)))
}
fn validate_schema(
    wf: &WorkflowDefinitionContent,
    schema: &SchemaDef,
) -> Result<(), ValidationError> {
    match schema {
        SchemaDef::Object {
            properties,
            required,
        } => {
            for (name, child) in properties {
                check_name(NameSite::ContractProperty, name)?;
                validate_schema(wf, child)?
            }
            if let Some(name) = required.iter().find(|k| !properties.contains_key(*k)) {
                return Err(ValidationError::new(
                    InvalidValue,
                    format!("required property '{name}' is missing"),
                ));
            }
        }
        SchemaDef::Array { items } => {
            contract(wf, items)?;
        }
        SchemaDef::String {
            r#enum: Some(values),
        } if values.is_empty() => {
            return Err(ValidationError::new(InvalidValue, "enum must not be empty"))
        }
        _ => (),
    }
    Ok(())
}
fn validate_contracts(wf: &WorkflowDefinitionContent) -> Result<(), ValidationError> {
    for (name, schema) in &wf.schemas {
        check_name(NameSite::Contract, name)
            .and_then(|_| validate_schema(wf, schema))
            .map_err(|e| e.field("schemas"))?;
    }
    for node in &wf.nodes {
        for name in node.input.iter().filter_map(|p| p.contract.as_deref()) {
            contract(wf, name).map_err(|e| e.node(&node.name).field("input"))?;
        }
        if let Some(name) = &node.artifact {
            if node.is_composite() {
                return Err(
                    ValidationError::new(UnknownField, "unknown field 'artifact'")
                        .node(&node.name)
                        .field("artifact"),
                );
            }
            let schema = contract(wf, name).map_err(|e| e.node(&node.name).field("artifact"))?;
            let SchemaDef::Object { properties, .. } = schema else {
                return Err(
                    ValidationError::new(InvalidValue, "artifact must be an object")
                        .node(&node.name)
                        .field("artifact"),
                );
            };
            if let Some(key) = properties
                .get_key_value("worktree")
                .map(|(k, _)| k.clone())
                .or_else(|| {
                    if node.is_command() {
                        contract_schema::schema_declares_command_reserved_field(schema)
                    } else {
                        None
                    }
                })
            {
                return Err(
                    ValidationError::new(ReservedName, format!("reserved name '{key}'"))
                        .node(&node.name)
                        .field("artifact"),
                );
            }
        }
    }
    Ok(())
}
fn input_schema<'a>(
    wf: &'a WorkflowDefinitionContent,
    node: &NodeDefinition,
    root: &str,
    path: &FieldPath,
) -> Result<Option<&'a SchemaDef>, ()> {
    let Some(name) = &node.input_parameter(root).ok_or(())?.contract else {
        return Ok(None);
    };
    contract_schema::resolve_field_path(wf.schemas.get(name).ok_or(())?, path)
        .map(|r| Some(r.schema))
        .map_err(|_| ())
}
type Report<'a> = dyn FnMut(DefinitionErrorKind, String, String) + 'a;
fn validate_child<'a>(
    wf: &WorkflowDefinitionContent,
    parent: &'a NodeDefinition,
    name: &'a str,
    inputs: &[(String, ValueRef)],
    each: Option<&ValueRef>,
    owners: &mut HashMap<&'a str, &'a str>,
    report: &mut Report<'_>,
) {
    let field = format!("children.{name}");
    if let Some(owner) = owners.insert(name, &parent.name) {
        if owner == parent.name {
            report(
                DuplicateName,
                field.clone(),
                format!("duplicate child '{name}'"),
            )
        } else {
            report(
                UnresolvedReference,
                field.clone(),
                format!("shared child '{name}'"),
            )
        }
    }
    let Some(child) = wf.node_by_name(name).filter(|_| name != wf.entry) else {
        report(UnresolvedReference, field, unresolved(name));
        return;
    };
    let item = each.and_then(|r| {
        let Some((root, path)) = reference::split_reference(r.raw()) else {
            report(
                InvalidIdentifier,
                format!("{field}.each"),
                format!("invalid identifier in '{}'", r.raw()),
            );
            return None;
        };
        match input_schema(wf, parent, root, &path) {
            Ok(Some(SchemaDef::Array { items })) => wf.schemas.get(items),
            Ok(None) => None,
            _ => {
                report(
                    UnresolvedReference,
                    format!("{field}.each"),
                    unresolved(r.raw()),
                );
                None
            }
        }
    });
    for name in child.input_parameter_names() {
        if !inputs.iter().any(|(key, _)| key == name) {
            report(
                UnwiredInput,
                format!("{field}.inputs"),
                format!("unwired input '{name}'"),
            )
        }
    }
    for (key, r) in inputs {
        let location = format!("{field}.inputs.{key}");
        let Some(path) = r.field_path() else {
            report(
                InvalidIdentifier,
                location,
                format!("invalid identifier in '{}'", r.raw()),
            );
            continue;
        };
        let target = child.input_parameter(key);
        let expected = target
            .and_then(|p| p.contract.as_ref())
            .and_then(|k| wf.schemas.get(k));
        let valid = match r.root() {
            reference::REQUEST_ARTIFACT => path.segments().is_empty(),
            reference::ITEM_SOURCE => {
                each.is_some()
                    && item.is_none_or(|schema| {
                        contract_schema::resolve_field_path(schema, &path)
                            .is_ok_and(|actual| expected.is_none_or(|e| e == actual.schema))
                    })
            }
            root if parent
                .sequence()
                .is_some_and(|seq| seq.child(root).is_some()) =>
            {
                root != name
                    && parent.input_parameter(root).is_none()
                    && wf
                        .node_by_name(root)
                        .is_some_and(|n| reference::resolve_node_field_path(wf, n, &path).is_ok())
            }
            root => input_schema(wf, parent, root, &path).is_ok(),
        };
        if target.is_none() || !valid {
            report(UnresolvedReference, location, unresolved(r.raw()))
        }
    }
}
fn validate_edges(wf: &WorkflowDefinitionContent, spec: &SequenceSpec, report: &mut Report<'_>) {
    let mut edges = HashMap::new();
    let mut unguarded = HashMap::new();
    for c in &spec.children {
        let field = format!("children.{}.next", c.name);
        let source = match &c.next {
            Next::Check { check, .. } => Some(check),
            Next::Match { on, .. } => Some(on),
            _ => None,
        };
        if let Some(r) = source {
            if let Some(path) = r.field_path() {
                let resolved = wf
                    .node_by_name(&c.name)
                    .filter(|_| r.root() == c.name)
                    .and_then(|node| reference::resolve_node_field_path(wf, node, &path).ok());
                use reference::ResolvedNodeField::Leaf;
                let valid = match (&c.next, resolved) {
                    (
                        Next::Check { .. },
                        Some(Leaf {
                            schema: SchemaDef::Boolean,
                            ..
                        }),
                    ) => true,
                    (
                        Next::Match { cases, .. },
                        Some(Leaf {
                            schema:
                                SchemaDef::String {
                                    r#enum: Some(values),
                                },
                            ..
                        }),
                    ) => cases.keys().all(|key| values.contains(key)),
                    _ => false,
                };
                if !valid {
                    report(UnresolvedReference, field.clone(), unresolved(r.raw()))
                }
            } else {
                report(
                    InvalidIdentifier,
                    field.clone(),
                    format!("invalid identifier in '{}'", r.raw()),
                )
            }
        }
        let mut targets = Vec::new();
        for t in c
            .next
            .targets()
            .into_iter()
            .chain(c.loop_guard.iter().map(|g| &g.on_exhausted))
        {
            if let Some(name) = t.node() {
                if spec.child(name).is_none() {
                    report(UnresolvedReference, field.clone(), unresolved(name))
                } else {
                    targets.push(name)
                }
            }
        }
        if c.loop_guard.is_none() {
            unguarded.insert(c.name.as_str(), targets.clone());
        }
        edges.insert(c.name.as_str(), targets);
    }
    let mut pending = spec.first_child_name().into_iter().collect::<Vec<_>>();
    let mut seen = HashSet::new();
    while let Some(name) = pending.pop() {
        if seen.insert(name) {
            pending.extend(edges[name].iter().copied())
        }
    }
    for c in &spec.children {
        if !seen.contains(c.name.as_str()) {
            report(
                UnresolvedReference,
                format!("children.{}", c.name),
                format!("unreachable child '{}'", c.name),
            )
        }
    }
    while !unguarded.is_empty() {
        let Some(leaf) = unguarded
            .iter()
            .find(|(_, targets)| targets.iter().all(|n| !unguarded.contains_key(n)))
            .map(|(&n, _)| n)
        else {
            report(
                MissingField,
                "children".into(),
                "missing required field 'loop_guard'".into(),
            );
            break;
        };
        unguarded.remove(leaf);
    }
}

#[cfg(test)]
#[path = "validation_test.rs"]
mod validation_tests;
