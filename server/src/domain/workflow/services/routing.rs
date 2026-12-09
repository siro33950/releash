use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::domain::workflow::services::contract_schema::RoutingFieldKind;
use crate::domain::workflow::services::{contract_schema, reference};
use crate::domain::workflow::value_objects::{
    ChildEntry, EffectiveRules, NodeDefinition, NodeDefinitionId, NodeKind, ResolvedSequenceSpec,
    ResolvedWorkflowDefinition, Rule, SchemaDef, SequenceSpec, WorkflowDefinitionContent,
};
use crate::domain::workflow::{FieldPath, WorkflowError, WorkflowValue};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteDecision {
    Completed,
    TransitionTo(NodeDefinitionId),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeRoutingError {
    NodeNotFound(String),
    Rule(WorkflowError),
}

impl From<ScopeRoutingError> for WorkflowError {
    fn from(error: ScopeRoutingError) -> Self {
        match error {
            ScopeRoutingError::NodeNotFound(name) => {
                Self::validation(format!("node not found: {name}"))
            }
            ScopeRoutingError::Rule(error) => error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutingValidationError {
    /// children エントリが存在しないカタログ node を参照している。
    UnknownChildReference {
        composite: String,
        child: String,
    },
    /// 同一合成子の children が同じカタログ node を複数回参照している。
    DuplicateChildReference {
        composite: String,
        child: String,
    },
    /// 合成子の children が空。
    EmptyChildren {
        composite: String,
    },
    /// sequence の entry が children のエントリ名を指していない。
    SequenceEntryNotChild {
        sequence: String,
        entry: String,
    },
    /// fanout の children エントリに rules が書かれている（fanout に辺は無い）。
    RulesOnFanoutChildEntry {
        fanout: String,
        child: String,
    },
    /// 合成子の子参照の一意性・root 参照禁止などの構造制約違反。
    ChildReferenceViolation {
        composite: String,
        child: String,
        reason: String,
    },
    UnknownRuleTarget {
        node: String,
        target: String,
    },
    MultipleDiscriminators {
        node: String,
    },
    MultipleLoopGuards {
        node: String,
    },
    MultipleNextCatchAll {
        node: String,
    },
    StandaloneNextWithDiscriminator {
        node: String,
    },
    WhenFieldNotBoolean {
        node: String,
        field: String,
        reason: Option<String>,
    },
    SwitchFieldNotEnum {
        node: String,
        field: String,
        reason: Option<String>,
    },
    SwitchUnknownCase {
        node: String,
        field: String,
        case: String,
    },
    SwitchMissingCases {
        node: String,
        field: String,
        missing: Vec<String>,
    },
    SwitchExhaustiveHasNext {
        node: String,
    },
    SwitchRequiresNext {
        node: String,
    },
    DiscriminatorWithoutArtifact {
        node: String,
    },
    LoopGuardMaxIterations {
        node: String,
    },
    CycleWithoutLoopGuard {
        node: String,
    },
    UnreachableNode {
        node: String,
    },
}

/// 検証対象の合成子スコープ。検証は全合成子（ネスト含む）に対して行い、
/// 実行（route）は root sequence の1段のみを使う。
struct CompositeScope<'a> {
    owner: &'a NodeDefinition,
    children: &'a [ChildEntry],
    sequence: Option<&'a SequenceSpec>,
}

fn composite_scopes(workflow: &WorkflowDefinitionContent) -> Vec<CompositeScope<'_>> {
    workflow
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Sequence(sequence) => Some(CompositeScope {
                owner: node,
                children: &sequence.children,
                sequence: Some(sequence),
            }),
            NodeKind::Fanout(fanout) => Some(CompositeScope {
                owner: node,
                children: &fanout.children,
                sequence: None,
            }),
            _ => None,
        })
        .collect()
}

pub fn validate_rules(workflow: &WorkflowDefinitionContent) -> Vec<RoutingValidationError> {
    let node_by_name: BTreeMap<_, _> = workflow
        .nodes
        .iter()
        .map(|node| (node.name.as_str(), node))
        .collect();
    let scopes = composite_scopes(workflow);
    let mut errors = Vec::new();

    // 子参照の帰属表（cross-composite 制約用）。同一合成子内の重複参照は
    // DuplicateChildReference が報告するため、ここでは所有者を一意に保つ。
    let mut composites_by_child: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for scope in &scopes {
        for entry in scope.children {
            let owners = composites_by_child.entry(entry.name.as_str()).or_default();
            if !owners.contains(&scope.owner.name.as_str()) {
                owners.push(scope.owner.name.as_str());
            }
        }
    }

    for node in &workflow.nodes {
        if let Some(delegate) = &node.completion.delegate {
            composites_by_child
                .entry(&delegate.child)
                .or_default()
                .push(&node.name);
        }
    }

    for scope in &scopes {
        errors.extend(validate_scope_children(workflow, scope, &node_by_name));
    }

    // 子参照の一意性: 同じ node を複数の合成子が子として扱うと、配線の帰属・
    // attempt カウント・loop_guard baseline のキーが曖昧になる。
    for (child, composites) in &composites_by_child {
        if composites.len() > 1 {
            for composite in &composites[1..] {
                errors.push(RoutingValidationError::ChildReferenceViolation {
                    composite: (*composite).to_string(),
                    child: (*child).to_string(),
                    reason: format!(
                        "node '{child}' is already a child of node '{}'",
                        composites[0]
                    ),
                });
            }
        }
    }

    // root は合成子の子になれない。
    if let Some(composites) = composites_by_child.get(workflow.entry.as_str()) {
        for composite in composites {
            errors.push(RoutingValidationError::ChildReferenceViolation {
                composite: (*composite).to_string(),
                child: workflow.entry.clone(),
                reason: "the workflow root node cannot be a child".to_string(),
            });
        }
    }

    // rules ターゲットは、同一スコープの子か、どの合成子の子でもない node に限る。
    for scope in &scopes {
        let own_children: BTreeSet<_> = scope.children.iter().map(|c| c.name.as_str()).collect();
        for entry in scope.children {
            let Some(rules) = &entry.rules else { continue };
            for target in rules.iter().flat_map(rule_targets) {
                if own_children.contains(target) {
                    continue;
                }
                let Some(owners) = composites_by_child.get(target) else {
                    continue;
                };
                if let Some(owner) = owners.first() {
                    errors.push(RoutingValidationError::ChildReferenceViolation {
                        composite: (*owner).to_string(),
                        child: target.to_string(),
                        reason: format!(
                            "a child of composite '{owner}' cannot be a transition target from '{}'",
                            entry.name
                        ),
                    });
                }
            }
        }
    }

    for scope in &scopes {
        if let Some(sequence) = scope.sequence {
            errors.extend(validate_scope_cycles(&scope.owner.name, sequence));
        }
    }

    errors
}

fn validate_scope_children(
    workflow: &WorkflowDefinitionContent,
    scope: &CompositeScope<'_>,
    node_by_name: &BTreeMap<&str, &NodeDefinition>,
) -> Vec<RoutingValidationError> {
    let composite = scope.owner.name.as_str();
    let mut errors = Vec::new();

    if scope.children.is_empty() {
        errors.push(RoutingValidationError::EmptyChildren {
            composite: composite.to_string(),
        });
        return errors;
    }

    let mut seen = BTreeSet::new();
    for entry in scope.children {
        if !seen.insert(entry.name.as_str()) {
            errors.push(RoutingValidationError::DuplicateChildReference {
                composite: composite.to_string(),
                child: entry.name.clone(),
            });
        }
        if !node_by_name.contains_key(entry.name.as_str()) {
            errors.push(RoutingValidationError::UnknownChildReference {
                composite: composite.to_string(),
                child: entry.name.clone(),
            });
        }
    }

    match scope.sequence {
        Some(sequence) => {
            if let Some(entry_name) = &sequence.entry {
                if !seen.contains(entry_name.as_str()) {
                    errors.push(RoutingValidationError::SequenceEntryNotChild {
                        sequence: composite.to_string(),
                        entry: entry_name.clone(),
                    });
                }
            }
            for entry in scope.children {
                let Some(rules) = &entry.rules else { continue };
                let child = node_by_name.get(entry.name.as_str()).copied();
                errors.extend(validate_entry_rules(
                    workflow,
                    &entry.name,
                    rules,
                    child,
                    node_by_name,
                ));
            }
        }
        None => {
            for entry in scope.children {
                if entry.rules.is_some() {
                    errors.push(RoutingValidationError::RulesOnFanoutChildEntry {
                        fanout: composite.to_string(),
                        child: entry.name.clone(),
                    });
                }
            }
        }
    }

    errors
}

/// children エントリの rules の排他・網羅・ループ健全性・型を検証する。
/// 判別（when / switch）の型検証はエントリが参照する子 node の artifact Contract
/// に対して行う。
fn validate_entry_rules(
    workflow: &WorkflowDefinitionContent,
    entry_name: &str,
    rules: &[Rule],
    child: Option<&NodeDefinition>,
    node_by_name: &BTreeMap<&str, &NodeDefinition>,
) -> Vec<RoutingValidationError> {
    let mut errors = Vec::new();
    let mut discriminator_count = 0usize;
    let mut loop_guard_count = 0usize;
    let mut next_count = 0usize;

    for rule in rules {
        for target in rule_targets(rule) {
            if !node_by_name.contains_key(target) {
                errors.push(RoutingValidationError::UnknownRuleTarget {
                    node: entry_name.to_string(),
                    target: target.to_string(),
                });
            }
        }
        match rule {
            Rule::When { .. } | Rule::Switch { .. } => discriminator_count += 1,
            Rule::LoopGuard { max_iterations, .. } => {
                loop_guard_count += 1;
                if *max_iterations == 0 {
                    errors.push(RoutingValidationError::LoopGuardMaxIterations {
                        node: entry_name.to_string(),
                    });
                }
            }
            Rule::Next(_) => next_count += 1,
        }
    }

    if discriminator_count > 1 {
        errors.push(RoutingValidationError::MultipleDiscriminators {
            node: entry_name.to_string(),
        });
    }
    if loop_guard_count > 1 {
        errors.push(RoutingValidationError::MultipleLoopGuards {
            node: entry_name.to_string(),
        });
    }
    if next_count > 1 {
        errors.push(RoutingValidationError::MultipleNextCatchAll {
            node: entry_name.to_string(),
        });
    }
    if discriminator_count > 0 && next_count > 0 {
        errors.push(RoutingValidationError::StandaloneNextWithDiscriminator {
            node: entry_name.to_string(),
        });
    }

    let discriminator = rules
        .iter()
        .find(|rule| matches!(rule, Rule::When { .. } | Rule::Switch { .. }));
    let Some(child) = child else {
        // 参照先不明は UnknownChildReference 側で報告済み。型検証は行えない。
        return errors;
    };
    match discriminator {
        Some(Rule::When { on, .. }) => {
            errors.extend(on.validate(&mut |field| {
                validate_routing_field(workflow, child, field, RoutingFieldKind::Boolean)
                    .map(|_| ())
                    .map_err(|reason| RoutingValidationError::WhenFieldNotBoolean {
                        node: entry_name.to_string(),
                        field: field.clone(),
                        reason: Some(reason),
                    })
            }));
        }
        Some(Rule::Switch { on, cases, next }) => {
            match validate_routing_field(workflow, child, on, RoutingFieldKind::Enum) {
                Ok(enum_values) => {
                    let enum_set: BTreeSet<_> = enum_values.iter().map(String::as_str).collect();
                    let case_set: BTreeSet<_> = cases.keys().map(String::as_str).collect();
                    for case in case_set.difference(&enum_set) {
                        errors.push(RoutingValidationError::SwitchUnknownCase {
                            node: entry_name.to_string(),
                            field: on.clone(),
                            case: (*case).to_string(),
                        });
                    }
                    let missing: Vec<_> = enum_set.difference(&case_set).copied().collect();
                    let needs_p11_next = child.is_command()
                        && child.artifact.is_some()
                        && !is_command_success_field(on);
                    if missing.is_empty() {
                        if next.is_some() && !needs_p11_next {
                            errors.push(RoutingValidationError::SwitchExhaustiveHasNext {
                                node: entry_name.to_string(),
                            });
                        }
                        if needs_p11_next && next.is_none() {
                            errors.push(RoutingValidationError::SwitchRequiresNext {
                                node: entry_name.to_string(),
                            });
                        }
                    } else if next.is_none() {
                        errors.push(RoutingValidationError::SwitchMissingCases {
                            node: entry_name.to_string(),
                            field: on.clone(),
                            missing: missing.into_iter().map(str::to_string).collect(),
                        });
                    }
                }
                Err(reason) => errors.push(RoutingValidationError::SwitchFieldNotEnum {
                    node: entry_name.to_string(),
                    field: on.clone(),
                    reason: Some(reason),
                }),
            }
        }
        _ => {}
    }

    if discriminator.is_some() && !reference::node_has_artifact(child) {
        errors.push(RoutingValidationError::DiscriminatorWithoutArtifact {
            node: entry_name.to_string(),
        });
    }

    errors
}

pub fn rule_targets(rule: &Rule) -> Vec<&str> {
    match rule {
        Rule::When { then, next, .. } => vec![then.as_str(), next.as_str()],
        Rule::Switch { cases, next, .. } => cases
            .values()
            .map(String::as_str)
            .chain(next.iter().map(String::as_str))
            .collect(),
        Rule::LoopGuard { on_exhausted, .. } => vec![on_exhausted.as_str()],
        Rule::Next(next) => vec![next.as_str()],
    }
}

/// 到達可能性は2層で検証する。
/// (a) 各 sequence スコープ内: 実効 entry から実効辺で辿れない子。
/// (b) カタログレベル: root からの構造参照（children / rules ターゲット）の閉包に
///     入らない node（ネスト合成子配下も構造参照として辿る）。
pub fn validate_reachability(workflow: &WorkflowDefinitionContent) -> Vec<RoutingValidationError> {
    let mut unreachable: BTreeSet<String> = BTreeSet::new();

    let referenced = catalog_reference_closure(workflow);
    for node in &workflow.nodes {
        if node.name != workflow.entry && !referenced.contains(node.name.as_str()) {
            unreachable.insert(node.name.clone());
        }
    }

    for node in &workflow.nodes {
        let Some(sequence) = node.sequence() else {
            continue;
        };
        for name in scope_flow_unreachable(sequence) {
            unreachable.insert(name.to_string());
        }
    }

    unreachable
        .into_iter()
        .map(|node| RoutingValidationError::UnreachableNode { node })
        .collect()
}

fn catalog_reference_closure(workflow: &WorkflowDefinitionContent) -> HashSet<&str> {
    let node_by_name: BTreeMap<_, _> = workflow
        .nodes
        .iter()
        .map(|node| (node.name.as_str(), node))
        .collect();
    let mut reachable = HashSet::new();
    let mut queue = VecDeque::from([workflow.entry.as_str()]);
    while let Some(current) = queue.pop_front() {
        if !reachable.insert(current) {
            continue;
        }
        let Some(node) = node_by_name.get(current).copied() else {
            continue;
        };
        if let Some(delegate) = &node.completion.delegate {
            queue.push_back(delegate.child.as_str());
        }
        let children = match &node.kind {
            NodeKind::Sequence(sequence) => Some(&sequence.children),
            NodeKind::Fanout(fanout) => Some(&fanout.children),
            _ => None,
        };
        let Some(children) = children else { continue };
        for entry in children {
            if node_by_name.contains_key(entry.name.as_str()) {
                queue.push_back(entry.name.as_str());
            }
            for target in entry.rules.iter().flatten().flat_map(rule_targets) {
                if node_by_name.contains_key(target) {
                    queue.push_back(target);
                }
            }
        }
    }
    reachable
}

fn scope_flow_unreachable(sequence: &SequenceSpec) -> Vec<&str> {
    let child_names: BTreeSet<_> = sequence
        .children
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    let Some(entry_name) = sequence.entry_child_name() else {
        return Vec::new();
    };
    if !child_names.contains(entry_name) {
        // entry が children 外なら SequenceEntryNotChild 側で報告する。
        return Vec::new();
    }
    let mut reached = BTreeSet::new();
    let mut queue = VecDeque::from([entry_name]);
    while let Some(current) = queue.pop_front() {
        if !reached.insert(current) {
            continue;
        }
        match sequence.effective_rules(current) {
            EffectiveRules::AdjacentNext(next) => queue.push_back(next),
            EffectiveRules::Rules(rules) => {
                for target in rules.iter().flat_map(rule_targets) {
                    if child_names.contains(target) {
                        queue.push_back(target);
                    }
                }
            }
            EffectiveRules::Terminal => {}
        }
    }
    child_names
        .into_iter()
        .filter(|name| !reached.contains(name))
        .collect()
}

/// children エントリの明示 rules から loop_guard を取り出す。
pub(crate) fn entry_loop_guard(entry: &ChildEntry) -> Option<(u32, &str)> {
    entry.rules.as_ref()?.iter().find_map(|rule| match rule {
        Rule::LoopGuard {
            max_iterations,
            on_exhausted,
        } => Some((*max_iterations, on_exhausted.as_str())),
        _ => None,
    })
}

fn validate_scope_cycles(owner: &str, sequence: &SequenceSpec) -> Vec<RoutingValidationError> {
    let _ = owner;
    let child_names: BTreeSet<&str> = sequence
        .children
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    let mut graph: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for entry in &sequence.children {
        graph.entry(entry.name.as_str()).or_default();
        match sequence.effective_rules(&entry.name) {
            EffectiveRules::AdjacentNext(next) => {
                graph.entry(entry.name.as_str()).or_default().insert(next);
            }
            EffectiveRules::Rules(rules) => {
                for target in rules.iter().flat_map(rule_targets) {
                    if child_names.contains(target) {
                        graph.entry(entry.name.as_str()).or_default().insert(target);
                    }
                }
            }
            EffectiveRules::Terminal => {}
        }
    }

    let entry_by_name: BTreeMap<&str, &ChildEntry> = sequence
        .children
        .iter()
        .map(|entry| (entry.name.as_str(), entry))
        .collect();
    let mut errors = Vec::new();
    for component in cyclic_strongly_connected_components(&child_names, &graph) {
        let has_guard_on_cycle = component
            .iter()
            .filter_map(|name| entry_by_name.get(*name).copied())
            .any(|entry| entry_loop_guard(entry).is_some());
        if !has_guard_on_cycle {
            for name in component {
                errors.push(RoutingValidationError::CycleWithoutLoopGuard {
                    node: name.to_string(),
                });
            }
        }
    }
    errors
}

/// root sequence スコープの前進（テスト用の互換入口）。
#[cfg(test)]
pub fn route(
    workflow: &WorkflowDefinitionContent,
    current_index: usize,
    artifact: Option<&WorkflowValue>,
    node_execution_counts: &HashMap<String, u32>,
) -> Result<RouteDecision, WorkflowError> {
    let node = workflow.nodes.get(current_index).ok_or_else(|| {
        WorkflowError::validation(format!("node index out of range: {current_index}"))
    })?;
    let resolved = workflow.load(
        &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id,
    )?;
    let Some(sequence) = resolved.entry_node().and_then(|node| node.sequence()) else {
        return Ok(RouteDecision::Completed);
    };
    let counts = node_execution_counts
        .iter()
        .flat_map(|(name, count)| {
            resolved
                .ids_by_display_name(name)
                .into_iter()
                .map(|id| (id, *count))
        })
        .collect();
    route_in_scope(
        &resolved,
        sequence,
        &resolved.ids_by_display_name(&node.name)[0],
        artifact,
        &counts,
    )
    .map_err(Into::into)
}

/// 1 つの sequence スコープ内で、子の定義 `from_child` が終わった後の行き先の定義を決める。
///
/// 辺（rules / 隣接辺）はスコープの children エントリが持ち、行き先は定義の ID である。
/// loop_guard のカウント範囲はスコープインスタンスの `child_counts`（定義ごとの開始回数）に閉じる。
/// children に載らず行き先参照だけされた定義は次を持たないため、そこからの前進は終端。
pub fn route_in_scope(
    workflow: &ResolvedWorkflowDefinition,
    sequence: &ResolvedSequenceSpec,
    from_child: &NodeDefinitionId,
    artifact: Option<&WorkflowValue>,
    child_counts: &HashMap<NodeDefinitionId, u32>,
) -> Result<RouteDecision, ScopeRoutingError> {
    let Some(entry) = sequence.child_entry(from_child) else {
        return if workflow.node(from_child).is_some() {
            Ok(RouteDecision::Completed)
        } else {
            Err(ScopeRoutingError::NodeNotFound(from_child.to_string()))
        };
    };
    match raw_target(&entry.name, &entry.rules, artifact).map_err(ScopeRoutingError::Rule)? {
        Some(target) => guarded_target_in_scope(workflow, sequence, target, child_counts),
        None => Ok(RouteDecision::Completed),
    }
}

/// 行き先の定義に loop_guard を当て、上限に達していれば `on_exhausted` の定義へ辿り直して、
/// 最終の行き先の定義を決める。
fn guarded_target_in_scope(
    workflow: &ResolvedWorkflowDefinition,
    sequence: &ResolvedSequenceSpec,
    target: NodeDefinitionId,
    child_counts: &HashMap<NodeDefinitionId, u32>,
) -> Result<RouteDecision, ScopeRoutingError> {
    let mut target = target;
    let mut seen = HashSet::new();
    while seen.insert(target.clone()) {
        if workflow.node(&target).is_none() {
            return Err(ScopeRoutingError::NodeNotFound(target.to_string()));
        }
        let guard = sequence.child_entry(&target).and_then(|entry| {
            entry.rules.iter().find_map(|rule| match rule {
                crate::domain::workflow::ResolvedRule::LoopGuard {
                    max_iterations,
                    on_exhausted,
                } => Some((*max_iterations, on_exhausted)),
                _ => None,
            })
        });
        match guard {
            Some((limit, next)) if child_counts.get(&target).copied().unwrap_or(0) >= limit => {
                target = next.clone()
            }
            _ => return Ok(RouteDecision::TransitionTo(target)),
        }
    }
    Err(ScopeRoutingError::Rule(WorkflowError::validation(
        "loop_guard on_exhausted chain depth exceeded",
    )))
}

pub(crate) fn validate_routing_field(
    workflow: &WorkflowDefinitionContent,
    node: &NodeDefinition,
    field: &str,
    expected: RoutingFieldKind,
) -> Result<Vec<String>, String> {
    let declaration = match expected {
        RoutingFieldKind::Boolean => "when.on",
        RoutingFieldKind::Enum => "switch.on",
    };
    validate_artifact_field(workflow, node, field, expected, declaration)
}

pub(crate) fn validate_artifact_field(
    workflow: &WorkflowDefinitionContent,
    node: &NodeDefinition,
    field: &str,
    expected: RoutingFieldKind,
    declaration: &str,
) -> Result<Vec<String>, String> {
    let field_path = routing_field_path(field)?;
    let resolved = reference::resolve_node_field_path(workflow, node, &field_path)
        .map_err(|error| match error {
            reference::NodeFieldPathError::ArtifactNotObject => {
                "command Artifact Contract is not an object".to_string()
            }
            reference::NodeFieldPathError::NoReferenceableArtifact => match node.artifact.as_deref() {
                Some(contract_name) => format!("artifact Contract '{contract_name}' is not declared in schemas"),
                None => format!("routing field '{field}' requires an artifact Contract on this node"),
            },
            reference::NodeFieldPathError::Segment(error) => match error.kind {
                contract_schema::FieldPathResolutionErrorKind::NonObject => format!(
                    "routing field '{field}' cannot resolve segment {} ('{}') from a non-object value",
                    error.position + 1, error.segment
                ),
                contract_schema::FieldPathResolutionErrorKind::MissingProperty => format!(
                    "routing field '{field}' has undeclared segment {} ('{}')",
                    error.position + 1, error.segment
                ),
            },
        })?;
    let reference::ResolvedNodeField::Leaf { schema, required } = resolved else {
        return Err(format!(
            "routing field '{field}' must be boolean or string enum"
        ));
    };
    let kind =
        contract_schema::routing_field_kind(&schema, required, field).map_err(|err| match err {
            contract_schema::RoutingFieldError::NotRequired { .. } => {
                format!("routing field '{field}' must be required on its parent Object")
            }
            contract_schema::RoutingFieldError::NotBooleanOrEnum { .. } => {
                format!("routing field '{field}' must be boolean or string enum")
            }
        })?;
    if kind != expected {
        return Err(match expected {
            RoutingFieldKind::Boolean => {
                format!("{declaration} field '{field}' must be a required boolean")
            }
            RoutingFieldKind::Enum => {
                format!("{declaration} field '{field}' must be a required enum")
            }
        });
    }
    Ok(enum_values(&schema).unwrap_or_default())
}

fn enum_values(schema: &SchemaDef) -> Option<Vec<String>> {
    let SchemaDef::String {
        r#enum: Some(values),
    } = schema
    else {
        return None;
    };
    Some(values.clone())
}

fn is_command_success_field(field: &str) -> bool {
    routing_field_path(field).is_ok_and(|path| path.segments() == ["ok"])
}

fn routing_field_path(field: &str) -> Result<FieldPath, String> {
    if field.trim() != field {
        return Err(format!("routing field '{field}' is not a valid field path"));
    }
    FieldPath::from_dotted(field)
        .map_err(|_| format!("routing field '{field}' is not a valid field path"))
}

fn raw_target(
    node_name: &str,
    rules: &[crate::domain::workflow::ResolvedRule],
    artifact: Option<&WorkflowValue>,
) -> Result<Option<NodeDefinitionId>, WorkflowError> {
    let discriminator = rules.iter().find(|rule| {
        matches!(
            rule,
            crate::domain::workflow::ResolvedRule::When { .. }
                | crate::domain::workflow::ResolvedRule::Switch { .. }
        )
    });
    match discriminator {
        Some(crate::domain::workflow::ResolvedRule::When { on, then, next }) => {
            let is_true = on.evaluate(&mut |field| {
                artifact
                    .zip(routing_field_path(field).ok())
                    .and_then(|(value, path)| reference::resolve_value_at_path(value, &path))
                    .and_then(WorkflowValue::as_bool)
                    .unwrap_or(false)
            });
            Ok(Some(if is_true { then } else { next }.clone()))
        }
        Some(crate::domain::workflow::ResolvedRule::Switch { on, cases, next }) => {
            if let Some(target) = artifact
                .zip(routing_field_path(on).ok())
                .and_then(|(value, path)| reference::resolve_value_at_path(value, &path))
                .and_then(WorkflowValue::as_str)
                .and_then(|value| cases.get(value))
            {
                return Ok(Some(target.clone()));
            }
            next.clone().map(Some).ok_or_else(|| {
                WorkflowError::validation(format!(
                    "No matching switch case for node '{node_name}' and no next catch-all"
                ))
            })
        }
        _ => Ok(rules.iter().find_map(|rule| match rule {
            crate::domain::workflow::ResolvedRule::Next(next) => Some(next.clone()),
            _ => None,
        })),
    }
}

fn cyclic_strongly_connected_components<'a>(
    node_names: &BTreeSet<&'a str>,
    graph: &BTreeMap<&'a str, BTreeSet<&'a str>>,
) -> Vec<BTreeSet<&'a str>> {
    let mut components = Vec::new();
    let mut seen = BTreeSet::new();

    for start in node_names {
        let component: BTreeSet<_> = node_names
            .iter()
            .copied()
            .filter(|candidate| {
                is_reachable(start, candidate, graph, &mut HashSet::new())
                    && is_reachable(candidate, start, graph, &mut HashSet::new())
            })
            .collect();
        if component.is_empty() || !is_cyclic_component(&component, graph) {
            continue;
        }
        let key: Vec<_> = component.iter().copied().collect();
        if seen.insert(key) {
            components.push(component);
        }
    }

    components
}

fn is_cyclic_component<'a>(
    component: &BTreeSet<&'a str>,
    graph: &BTreeMap<&'a str, BTreeSet<&'a str>>,
) -> bool {
    if component.len() > 1 {
        return true;
    }
    let Some(node) = component.iter().next().copied() else {
        return false;
    };
    graph
        .get(node)
        .is_some_and(|targets| targets.contains(node))
}

fn is_reachable<'a>(
    current: &'a str,
    target: &'a str,
    graph: &BTreeMap<&'a str, BTreeSet<&'a str>>,
    visited: &mut HashSet<&'a str>,
) -> bool {
    if current == target {
        return true;
    }
    if !visited.insert(current) {
        return false;
    }
    if let Some(targets) = graph.get(current) {
        for next in targets {
            if is_reachable(next, target, graph, visited) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
#[path = "routing_test.rs"]
mod routing_tests;
