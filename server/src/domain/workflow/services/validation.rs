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
/// `default` の無い enum の分岐、boolean でない `approval`、1 未満の `max_iterations`、Sequence と Fanout の
/// `artifact` など）は、
/// 定義を読む側が、この型を作れないことで検出する。ここには届かない。
///
/// 名前の規則（どの名前も `NameSite::check` で確かめる）:
/// - `InvalidIdentifier`: workflow 名、Node 名、input のパラメータ名、Contract 名、Contract の property 名、
///   参照（`inputs` の供給元、`env`、`each`、`check`、`match`）の field path の段が、識別子の規則に合わない。
/// - `ReservedName`: Node 名、input のパラメータ名、Contract 名に予約語を使った。Artifact の Contract の
///   直下に予約された field（すべての Node の `worktree`、Command の `ok`・`exit_code`・`stdout`・
///   `stderr`・`duration`）を宣言した。
/// - `DuplicateName`: 同じ名前の Node が複数ある。1 つの Sequence か Fanout の children に、同じ Node を
///   複数回置いた。
///
/// 参照の解決（`UnresolvedReference`）:
/// - children の要素が、`nodes` に無い Node を指す。
/// - 辺の行き先（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）が、
///   その要素と同じ children に名前がある Node でも、`exit` でもない。`nodes` に無い名前、どの Sequence と
///   Fanout の子でもない Node、別の Sequence か Fanout の子の Node、その Sequence 自身、その Sequence を
///   含む Sequence が、これに当たる。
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
/// - `check`、`match`、`inputs` の供給元が、Artifact の予約キー `worktree` を、`isolated: true` を書いて
///   いない要素の Node の Artifact から指す。`worktree` を辿れるかは、参照が経由する親の、その子の要素の
///   `isolated` で決まる（`reference::resolve_node_field_path`）。同じ Node でも、置き場所ごとに違う。
/// - `env` が、Command が宣言した input か、その Contract から辿れる field を指さない。
/// - `artifact` と `input` の Contract、Contract の array の要素が、`schemas` に無い名前を指す。
/// - Sequence か Fanout が、children を辿って自分自身に戻る（[`validate_containment_cycles`]）。辿る段の数に
///   よらない。`main` から届かない Node だけで作る循環も、誤りである。
/// - `lifetime: singleton` の要素が、実行木全体で 1 つの会話にならない場所にある
///   （[`validate_singleton_reach`]）。`each` を書いた Fanout の子の下にある要素と、同じ Fanout の異なる
///   2 つの子の下にある、同じ Session を呼ぶ要素が、これに当たる。`lifetime` が `scoped` か `transient` の
///   要素と、`lifetime` を書いていない要素は、誤りにしない。
///
/// 配線の無い input（`UnwiredInput`）:
/// - Sequence の子と Fanout の子が宣言した input のうち、children の要素の `inputs` に無いものがある。
///   input が 1 つだけの子にも、`each` を書いた子にも、例外は無い。同じ Node を複数の親に置いた定義では、
///   置き場所の要素ごとに確かめる。
///
/// 型のうち、ここで確かめるもの:
/// - `UnknownField`: Session でない Node（Command、Sequence、Fanout）を指す Sequence の子の要素に
///   `lifetime` を書いた（[`validate_child_lifetime`]）。書いた値が `transient` でも、誤りである。
///   Session の宣言と Fanout の子の要素に書いた `lifetime`、候補に無い `lifetime` の値、Node の宣言に書いた
///   `approval` と `isolated` は、定義を読む側が検出し、ここには届かない。
/// - `MissingField`: `main` の Node が無い。
/// - `InvalidValue`: `nodes` が空である。Sequence か Fanout の `children` が空である。Command の `run` が
///   空である。Node の数が `MAX_NODES_PER_WORKFLOW` を超える。Fanout の children の数が
///   `MAX_FANOUT_CHILDREN` を超える。Session か Command の `artifact` の Contract が object でない。
///   Contract の宣言が規則（`required` の field が `properties` にある、列挙値が空でない）に合わない。
///
/// 誤りにしないもの:
/// - 同じ Node を、複数の Sequence と Fanout の children に置いた。置き場所の数は確かめない。
/// - `main` から children を辿って届かない Node を宣言した。届かない Node の宣言も、届く Node の宣言と同じ
///   検査を受け、同じ誤りを返す。届くかどうかは、どの検査でも見ない。
/// - `main` を子にした。循環にならなければ、誤りは無い。
///
/// workflow 名の誤り、`nodes` が空の誤り、`main` が無い誤り、Node 名の重複があるときは、後の検査の前提が
/// 崩れるので、その誤りだけを返す。Contract の宣言と指定の誤りは、合わせて最初に見つけた 1 件だけを返す。
/// `prompts` のパスとファイルは、ここでは確かめない（`WorkflowDefinition::diagnostics`）。
///
/// Sequence の辺の形は確かめない。先頭の子から `next` と `on_exhausted` を辿って届かない子と、
/// `loop_guard` を書いた子が無いループは、誤りにしない。
///
/// 誤りは、次の順に並べる。Contract の誤り、`nodes` の順の Node ごとの誤り（名前、input、種類ごとの設定、
/// children の要素）、`nodes` の順の Sequence ごとの辺の誤り、含む関係の循環の誤り、`singleton` の誤り。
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
    for node in &workflow.nodes {
        let mut placed = HashSet::new();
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
            NodeKind::Command { spec: cmd, .. } => {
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
                        &mut placed,
                        &mut report,
                    );
                }
            }
            NodeKind::Sequence(spec) => {
                if spec.first_child_name().is_none() {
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
                        &mut placed,
                        &mut report,
                    );
                    validate_child_lifetime(workflow, c, &mut report);
                }
            }
            NodeKind::Session { .. } => (),
        }
    }
    for node in &workflow.nodes {
        if let Some(seq) = node.sequence() {
            validate_edges(workflow, seq, &mut |kind, field, message| {
                errors.push(
                    ValidationError::new(kind, message)
                        .node(&node.name)
                        .field(field),
                )
            });
        }
    }
    let links = child_links(workflow);
    errors.extend(validate_containment_cycles(workflow, &links));
    errors.extend(validate_singleton_reach(workflow, &links));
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
        if let Some(name) = node.artifact() {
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
/// 親 `parent` の children の要素 1 つを確かめ、誤りを `report` に渡す。
///
/// `name` は要素が指す Node の名前、`inputs` と `each` は要素に書いた値である。`placed` は、同じ `parent` の
/// children の、これより前の要素が指した名前で、ここで `name` を足す。親ごとに空から始める。
/// field は、どれも `children.<name>` か、その下である。
/// - `placed` に `name` がすでにあれば、`DuplicateName`（`duplicate child '<name>'`）。1 つの children に同じ
///   名前を 2 回書いた誤りである。ほかの Sequence か Fanout の children に同じ名前があることは、見ない。
/// - `name` の Node が `nodes` に無ければ、`UnresolvedReference`（`unresolved reference '<name>'`）を渡して、
///   残りを確かめない。`name` が `main` でも、`parent` 自身でも、ここでは誤りにしない。children を辿って
///   自分に戻る誤りは、[`validate_containment_cycles`] が返す。
/// - `each` が、`parent` の input か、その field の配列を指さなければ、`UnresolvedReference`。参照の書き方が
///   識別子の規則に合わなければ、`InvalidIdentifier`。field は `children.<name>.each` である。
/// - 子が宣言した input のうち、`inputs` に無いものごとに、`UnwiredInput`（`unwired input '<input>'`、field は
///   `children.<name>.inputs`）。
/// - `inputs` の供給元ごとに、その場所で使える値を指さなければ、`UnresolvedReference`（field は
///   `children.<name>.inputs.<input>`）。使える値は、[`validate_all`] の `inputs` の項のとおりである。
///   同じ Sequence の兄弟の Node の Artifact を指す供給元は、`parent` の、その兄弟の要素の `isolated` を
///   渡して辿る（`reference::resolve_node_field_path`）。兄弟の要素に `isolated: true` を書いていなければ、
///   予約キー `worktree` は辿れない。
fn validate_child<'a>(
    wf: &WorkflowDefinitionContent,
    parent: &'a NodeDefinition,
    name: &'a str,
    inputs: &[(String, ValueRef)],
    each: Option<&ValueRef>,
    placed: &mut HashSet<&'a str>,
    report: &mut Report<'_>,
) {
    let field = format!("children.{name}");
    if !placed.insert(name) {
        report(
            DuplicateName,
            field.clone(),
            format!("duplicate child '{name}'"),
        );
    }
    let Some(child) = wf.node_by_name(name) else {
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
            root => match parent.sequence().and_then(|seq| seq.child(root)) {
                Some(sibling) => {
                    root != name
                        && parent.input_parameter(root).is_none()
                        && wf.node_by_name(root).is_some_and(|n| {
                            reference::resolve_node_field_path(wf, n, sibling.isolated, &path)
                                .is_ok()
                        })
                }
                None => input_schema(wf, parent, root, &path).is_ok(),
            },
        };
        if target.is_none() || !valid {
            report(UnresolvedReference, location, unresolved(r.raw()))
        }
    }
}

/// Sequence の子の要素 `child` に書いた `lifetime` が、その要素に書けるかを確かめる。
///
/// `lifetime` を書けるのは、Session を指す要素だけである。`lifetime` を書いた要素（`SequenceChild::lifetime`
/// が Some）が、Session でない Node（Command、Sequence、Fanout）を指すときに、誤りを 1 件 `report` に渡す。
/// 書いた値は見ない。`transient` でも誤りである。
/// 誤りの種類は `UnknownField`、field は `children.<子の名前>.lifetime`、文言は `unknown field 'lifetime'` である。
/// Session の宣言と Fanout の子の要素に書いた `lifetime` と同じ種類と文言にする。その場所に書けない field を
/// 書いた誤りだからである。
/// `lifetime` を書いていない要素、Session を指す要素、`nodes` に無い Node を指す要素では、何も渡さない。
/// `nodes` に無い Node を指す誤りは、[`validate_child`] が報告する。
fn validate_child_lifetime(
    wf: &WorkflowDefinitionContent,
    child: &crate::domain::workflow::SequenceChild,
    report: &mut Report<'_>,
) {
    if child.lifetime.is_some()
        && wf
            .node_by_name(&child.name)
            .is_some_and(|node| node.session().is_none())
    {
        report(
            UnknownField,
            format!("children.{}.lifetime", child.name),
            "unknown field 'lifetime'".into(),
        );
    }
}

/// Sequence か Fanout の children の要素のうち、children を辿って、その要素を持つ Node に戻るものの誤りを返す。
///
/// `links` は、Node の名前から、その Node の children の要素が指す Node の名前を引く表である
/// （[`child_links`]）。
/// Sequence か Fanout の Node `N` の children の要素ごとに、要素が指す Node から `links` を辿って `N` に
/// 届けば、誤りを 1 件返す。要素が `N` 自身を指す場合を含む。辿る段の数によらない。
/// `main` から届くかは見ない。`main` から届かない Node だけで作る循環も、誤りである。`main` を指す要素は、
/// ほかの要素と同じに扱う。`main` から届く Node の children に `main` を書くと、`main` からその Node に
/// 届くので、誤りになる。`main` から届かない Node の children に `main` を書いても、循環にならなければ、
/// 誤りは無い。
/// 誤りの種類は `UnresolvedReference`、Node は `N`、field は `children.<子の名前>`、文言は
/// `child '<子の名前>' contains itself` である。`<子の名前>` は、要素が指す Node の名前である。
/// 循環の上にある要素ごとに 1 件を、`nodes` の順、children の順に返す。`nodes` に無い Node を指す要素には、
/// 誤りを返さない。その誤りは、[`validate_child`] が報告する。
/// 同じ Node は 1 度だけ辿る。循環があっても、辿り終わる。
fn validate_containment_cycles<'a>(
    wf: &'a WorkflowDefinitionContent,
    links: &HashMap<&'a str, Vec<&'a str>>,
) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let mut reachable = HashMap::new();
    for node in &wf.nodes {
        for &child in &links[node.name.as_str()] {
            if reachable
                .entry(child)
                .or_insert_with(|| reachable_nodes(child, links))
                .contains(node.name.as_str())
            {
                errors.push(
                    ValidationError::new(
                        UnresolvedReference,
                        format!("child '{child}' contains itself"),
                    )
                    .node(&node.name)
                    .field(format!("children.{child}")),
                );
            }
        }
    }
    errors
}

/// `lifetime: singleton` の要素のうち、実行木全体で 1 つの会話にならない場所にあるものの誤りを返す。
///
/// `singleton` は、同じ実行木の中で、同じ Session を `singleton` で呼んだ呼び出しの会話を、置き場所に
/// よらずに引き継ぐ。並列に動く枝から同じ会話を使う定義と、`each` の要素ごとに会話が分かれる定義は、
/// そうならないので誤りにする。
/// 判定は、定義の構造だけで決める。辺の分岐でその要素に進まない場合があることも、`each` の指す配列の
/// 要素の数も、`main` から届くかも見ない。
///
/// Node から「辿る」とは、その Node 自身から始めて、children の要素が指す Node へ進むことを、繰り返す
/// ことである。`links` は、Node の名前から、その Node の children の要素が指す Node の名前を引く表である
/// （[`child_links`]）。含む関係の循環の検査と同じ表を受け取り、ここでは作らない。
/// 同じ Node は 1 度だけ辿る。children を辿って自分に戻る定義でも、辿り終わる。
/// 1 つの Sequence を複数の親に置いた定義では、置き場所のどれか 1 つから辿って届けば、届くと数える。
///
/// `lifetime` が `singleton` の要素ごとに、次の 2 つを確かめる。`S` は、その要素を持つ Sequence である。
/// 誤りは、要素ごとに、当たった規則 1 つにつき 1 件である。
/// - `each` を書いた Fanout の子から辿って、`S` に届く。`S` 自身が `each` を書いた子である場合を含む。
///   文言は `singleton '<子の名前>' is under each` である。
/// - 同じ Fanout の異なる 2 つの子があって、片方から辿って `S` に届き、もう片方から辿って、同じ Node を
///   `singleton` で呼ぶ要素を持つ Sequence に届く。もう片方から届く Sequence は、`S` 自身でも、別の
///   Sequence でもよい。2 つの子のどちらから辿っても `S` に届く定義と、同じ Session を `singleton` で呼ぶ
///   2 つの要素が、別々の Sequence にあって、同じ Fanout の異なる子の下にある定義が当たる。
///   文言は `singleton '<子の名前>' is under parallel fanout children` である。
///
/// どちらも、種類は `UnresolvedReference`、Node は `S`、field は
/// `children.<子の名前>.lifetime` である。`<子の名前>` は、要素が指す Node の名前である。
/// 誤りは、`nodes` の順、children の順に返す。1 つの要素が両方の規則に当たるときは、`each` の誤りを先に返す。
/// `lifetime` が `scoped` か `transient` の要素と、`lifetime` を書いていない要素には、誤りを返さない。
fn validate_singleton_reach<'a>(
    wf: &'a WorkflowDefinitionContent,
    links: &HashMap<&'a str, Vec<&'a str>>,
) -> Vec<ValidationError> {
    let singletons: Vec<_> = wf
        .nodes
        .iter()
        .filter_map(|node| node.sequence().map(|seq| (&node.name, seq)))
        .flat_map(|(name, seq)| {
            seq.children
                .iter()
                .filter(|c| c.lifetime == Some(crate::domain::workflow::SessionLifetime::Singleton))
                .map(move |child| (name, &child.name))
        })
        .collect();
    if singletons.is_empty() {
        return Vec::new();
    }
    let mut under_each = HashSet::new();
    let mut parallel = HashSet::new();
    for fanout in wf.nodes.iter().filter_map(NodeDefinition::fanout) {
        let mut branches = HashMap::<_, HashMap<_, Vec<_>>>::new();
        for child in &fanout.children {
            let reachable = reachable_nodes(&child.name, links);
            for &(sequence, session) in &singletons {
                if reachable.contains(sequence.as_str()) {
                    if child.each.is_some() {
                        under_each.insert(sequence);
                    }
                    branches
                        .entry(session)
                        .or_default()
                        .entry(&child.name)
                        .or_default()
                        .push((sequence, session));
                }
            }
        }
        for children in branches.into_values().filter(|children| children.len() > 1) {
            parallel.extend(children.into_values().flatten());
        }
    }
    let mut errors = Vec::new();
    for (sequence, child) in singletons {
        for (applies, reason) in [
            (under_each.contains(sequence), "each"),
            (
                parallel.contains(&(sequence, child)),
                "parallel fanout children",
            ),
        ] {
            if applies {
                errors.push(
                    ValidationError::new(
                        UnresolvedReference,
                        format!("singleton '{child}' is under {reason}"),
                    )
                    .node(sequence)
                    .field(format!("children.{child}.lifetime")),
                );
            }
        }
    }
    errors
}

fn reachable_nodes<'a>(start: &'a str, links: &HashMap<&'a str, Vec<&'a str>>) -> HashSet<&'a str> {
    let mut reachable = HashSet::new();
    let mut pending = vec![start];
    while let Some(name) = pending.pop() {
        if reachable.insert(name) {
            if let Some(children) = links.get(name) {
                pending.extend(children);
            }
        }
    }
    reachable
}

fn edge_targets(child: &crate::domain::workflow::SequenceChild) -> impl Iterator<Item = &str> {
    child
        .next
        .targets()
        .into_iter()
        .chain(child.loop_guard.iter().map(|g| &g.on_exhausted))
        .filter_map(|t| t.node())
}

/// Node の名前から、その Node の children の要素が指す Node の名前を引く表を返す。
///
/// 表は、`nodes` の Node の名前を全部持つ。Sequence と Fanout の値は、children の順の、要素が指す名前である。
/// Session と Command の値は空である。辺の行き先は入れない。行き先は、同じ children の Node だからである。
/// `nodes` に無い名前を指す要素の名前も、そのまま入れる。
fn child_links(workflow: &WorkflowDefinitionContent) -> HashMap<&str, Vec<&str>> {
    workflow
        .nodes
        .iter()
        .map(|node| {
            let children = if let Some(seq) = node.sequence() {
                seq.children.iter().map(|c| c.name.as_str()).collect()
            } else if let Some(fan) = node.fanout() {
                fan.children.iter().map(|c| c.name.as_str()).collect()
            } else {
                Vec::new()
            };
            (node.name.as_str(), children)
        })
        .collect()
}

/// Sequence `spec` の子の要素ごとに、分岐の参照と辺の行き先を確かめ、誤りを `report` に渡す。
///
/// field は、どれも `children.<子の名前>.next` である。
/// - `check` と `match` の参照が、その子の Node の Artifact の field を指さなければ、`UnresolvedReference`
///   （`unresolved reference '<参照>'`）。`check` は boolean の field、`match` は string の列挙の field で、
///   `cases` のキーが列挙の値に全部あることを求める。Artifact は、その要素の `isolated` を渡して辿る
///   （`reference::resolve_node_field_path`）。参照の書き方が識別子の規則に合わなければ、`InvalidIdentifier`。
/// - 辺の行き先（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）の名前ごとに、
///   `spec` の children にその名前の要素が無ければ、`UnresolvedReference`（`unresolved reference '<名前>'`）。
///   `exit` は確かめない。`nodes` に宣言があるかは見ない。`nodes` に無い名前も、宣言があって `spec` の子で
///   ない Node の名前も、同じ誤りである。
fn validate_edges(wf: &WorkflowDefinitionContent, spec: &SequenceSpec, report: &mut Report<'_>) {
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
                    .and_then(|node| {
                        reference::resolve_node_field_path(wf, node, c.isolated, &path).ok()
                    });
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

        for name in edge_targets(c) {
            if spec.child(name).is_none() {
                report(UnresolvedReference, field.clone(), unresolved(name))
            }
        }
    }
}

#[cfg(test)]
#[path = "validation_test.rs"]
mod validation_tests;
