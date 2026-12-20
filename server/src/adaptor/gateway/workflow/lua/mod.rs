use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use serde_json::{Number, Value};

use crate::domain::workflow::value_objects::{
    FacetRefs, NodeCompletion, NodeNamespace, Predicate, SchemaDef, SessionPermission,
};
use crate::infrastructure::lua::{
    evaluate, LuaData, LuaEvaluationRequest, LuaFailure, LuaHost, LuaHostError, LuaHostHandle,
    LuaLimits, LuaModule, LuaModuleValue, LuaSourceLocation, LuaTableData, LuaTableKey,
};
use serde_json::json;

pub(crate) mod stubs;

use super::facet::FacetKind;
use super::predicate_wire::PredicateShapeError;

pub(crate) use stubs::generate_editor_support;

/// 一度の評価で Lua 側から生成できる中間ハンドルの総数。Lua VM のメモリ上限は
/// Rust 側の arena を数えないため、ここで別途有界にする。
pub const MAX_HOST_ARENA_ENTRIES: usize = 100_000;

pub const HANDLE_NODE: &str = "node";
pub const HANDLE_CHILD: &str = "child";
pub const HANDLE_RULE: &str = "rule";
pub const HANDLE_PREDICATE: &str = "predicate";
const HANDLE_INPUT: &str = "input";
pub const HANDLE_SOURCE: &str = "source";
const HANDLE_SCHEMA: &str = "schema";
const HANDLE_FACET: &str = "facet";
const HANDLE_FACET_INDEX: &str = "facet_index";
const HANDLE_WORKFLOW: &str = "workflow";
const HANDLE_PROVIDER: &str = "provider";
const HANDLE_WORKTREE: &str = "worktree";
const HANDLE_COMPLETION: &str = "completion";

const FN_COMMAND: u32 = 1;
const FN_SESSION: u32 = 2;
const FN_FANOUT: u32 = 3;
const FN_SEQUENCE: u32 = 4;
const FN_CHILD: u32 = 5;
const FN_NEXT: u32 = 6;
pub const FN_WHEN: u32 = 7;
const FN_SWITCH: u32 = 8;
const FN_LOOP_GUARD: u32 = 9;
const FN_INPUT: u32 = 11;
const FN_SCHEMA_OBJECT: u32 = 12;
const FN_SCHEMA_ARRAY: u32 = 13;
const FN_SCHEMA_STRING: u32 = 14;
const FN_SCHEMA_BOOLEAN: u32 = 15;
const FN_SCHEMA_INTEGER: u32 = 16;
const FN_SCHEMA_NUMBER: u32 = 17;
const FN_WORKFLOW: u32 = 18;
pub const FN_ALL: u32 = 19;
pub const FN_ANY: u32 = 20;

pub(super) struct LuaDocument {
    pub yaml: String,
    pub name: String,
    pub node_paths: BTreeMap<String, Option<String>>,
    pub node_locations: BTreeMap<String, LuaSourceLocation>,
}
#[cfg(feature = "test-support")]
#[derive(Debug, PartialEq)]
pub struct LuaWorkflowDefinition {
    pub yaml: String,
    pub workflow: crate::domain::workflow::WorkflowDefinitionContent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaWorkflowError {
    pub code: String,
    pub message: String,
    pub location: Option<LuaSourceLocation>,
    pub field: Option<String>,
}

impl std::fmt::Display for LuaWorkflowError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LuaWorkflowError {}

#[cfg(feature = "test-support")]
pub fn load_lua_workflow(
    source_name: &str,
    source: &str,
    workflows_dir: &Path,
) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    load_lua_workflow_with_limits(source_name, source, workflows_dir, LuaLimits::default())
}
#[cfg(feature = "test-support")]
pub fn load_lua_workflow_with_limits(
    source_name: &str,
    source: &str,
    workflows_dir: &Path,
    limits: LuaLimits,
) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    let doc = render(source_name, source, workflows_dir, limits)?;
    let result = super::diagnostics::diagnose_rendered(&doc, None);
    if let Some(workflow) = result.workflow {
        return Ok(LuaWorkflowDefinition {
            workflow,
            yaml: doc.yaml,
        });
    }
    let error = result
        .diagnostics
        .first()
        .ok_or_else(|| build_error("WFS010", "missing workflow", None))?;
    Err(build_error(
        &error.code,
        error.message.clone(),
        error
            .node_name
            .as_ref()
            .and_then(|n| doc.node_locations.get(n))
            .cloned(),
    ))
}
pub(super) fn render(
    source_name: &str,
    source: &str,
    workflows_dir: &Path,
    limits: LuaLimits,
) -> Result<LuaDocument, LuaWorkflowError> {
    let host = WorkflowLuaHost::new();
    let evaluation = evaluate(
        LuaEvaluationRequest {
            source_name,
            source,
            workflows_dir,
            limits,
        },
        host,
    )
    .map_err(map_evaluation_error)?;
    let workflow_index =
        expect_handle_data(&evaluation.value, HANDLE_WORKFLOW).map_err(|message| {
            LuaWorkflowError {
                code: "WFS010".to_string(),
                message,
                location: Some(LuaSourceLocation {
                    source: source_name.to_string(),
                    line: 1,
                }),
                field: None,
            }
        })?;
    evaluation.host.build(workflow_index, limits.memory_bytes)
}

fn map_evaluation_error(error: LuaFailure) -> LuaWorkflowError {
    let code = match error.kind {
        crate::infrastructure::lua::LuaFailureKind::Syntax => "WFS009",
        crate::infrastructure::lua::LuaFailureKind::Require => "WFS011",
        crate::infrastructure::lua::LuaFailureKind::Evaluation => "WFS010",
        crate::infrastructure::lua::LuaFailureKind::Host => {
            error.category.as_deref().unwrap_or("WFS002")
        }
    };
    LuaWorkflowError {
        code: code.to_string(),
        message: error.message,
        location: error.location,
        field: error.field,
    }
}

#[derive(Debug, Clone)]
struct NodeDraft {
    name: Option<String>,
    kind: NodeDraftKind,
    artifact: Option<usize>,
    input: Vec<usize>,
    completion: NodeCompletion,
    worktree: Option<crate::domain::workflow::WorktreeMode>,
    location: LuaSourceLocation,
}

#[derive(Debug, Clone)]
enum NodeDraftKind {
    Command {
        command: String,
        env: Vec<(String, usize)>,
    },
    Session {
        provider: &'static str,
        model: Option<String>,
        permission: Option<SessionPermission>,
        lifetime: crate::domain::workflow::SessionLifetime,
        facets: FacetRefs,
    },
    Fanout {
        children: Vec<usize>,
        items: Option<FanoutItemsDraft>,
    },
    Sequence {
        children: Vec<usize>,
        entry: Option<usize>,
    },
}

#[derive(Debug, Clone)]
enum FanoutItemsDraft {
    Literal(Vec<Value>),
    Source(usize),
}

#[derive(Debug, Clone)]
struct ChildDraft {
    node: usize,
    inputs: Vec<(String, usize)>,
    rules: Option<Vec<usize>>,
    location: LuaSourceLocation,
}

#[derive(Debug, Clone)]
pub enum RuleDraft {
    Next(usize),
    When {
        on: Predicate<usize>,
        predicate_size: usize,
        on_true: usize,
        next: usize,
    },
    Switch {
        on: usize,
        cases: BTreeMap<String, usize>,
        next: Option<usize>,
    },
    LoopGuard {
        max_iterations: u32,
        on_exhausted: usize,
    },
}

#[derive(Debug, Clone)]
struct InputDraft {
    name: String,
    contract: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum SourceDraft {
    Node {
        node: usize,
        path: usize,
        location: LuaSourceLocation,
    },
    Input {
        input: usize,
        path: usize,
        location: LuaSourceLocation,
    },
    Request,
    Items,
}

#[cfg(test)]
impl SourceDraft {
    fn path(&self) -> usize {
        match self {
            Self::Node { path, .. } | Self::Input { path, .. } => *path,
            Self::Request => SourcePaths::REQUEST,
            Self::Items => SourcePaths::ITEMS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceRoot {
    Node(usize),
    Input(usize),
}

#[derive(Debug, Default)]
struct SourcePaths {
    roots: HashMap<SourceRoot, usize>,
    children: HashMap<usize, HashMap<String, usize>>,
    parents: Vec<Option<(usize, String)>>,
}

impl SourcePaths {
    #[cfg(test)]
    const REQUEST: usize = 0;
    #[cfg(test)]
    const ITEMS: usize = 1;

    fn new() -> Self {
        Self {
            parents: vec![None, None],
            ..Self::default()
        }
    }

    fn root(&mut self, root: SourceRoot) -> usize {
        if let Some(path) = self.roots.get(&root) {
            return *path;
        }
        let path = self.parents.len();
        self.parents.push(None);
        self.roots.insert(root, path);
        path
    }

    fn child(&mut self, parent: usize, field: &str) -> usize {
        if let Some(path) = self
            .children
            .get(&parent)
            .and_then(|children| children.get(field))
        {
            return *path;
        }
        let path = self.parents.len();
        self.parents.push(Some((parent, field.to_string())));
        self.children
            .entry(parent)
            .or_default()
            .insert(field.to_string(), path);
        path
    }

    fn is_root(&self, path: usize) -> bool {
        self.parents[path].is_none()
    }

    fn fields(&self, mut path: usize) -> Vec<String> {
        let mut fields = Vec::new();
        while let Some((parent, field)) = &self.parents[path] {
            fields.push(field.clone());
            path = *parent;
        }
        fields.reverse();
        fields
    }
}
#[derive(Debug, Clone)]
struct SchemaDraft {
    name: Option<String>,
    kind: SchemaDraftKind,
}

#[derive(Debug, Clone)]
enum SchemaDraftKind {
    Object {
        properties: BTreeMap<String, usize>,
        required: BTreeSet<String>,
    },
    Array {
        items: usize,
    },
    String {
        values: Option<Vec<String>>,
    },
    Boolean,
    Integer,
    Number,
}

#[derive(Debug, Clone)]
struct FacetDraft {
    kind: FacetKind,
    key: String,
}

#[derive(Debug, Clone)]
struct WorkflowDraft {
    name: String,
    description: String,
    main: usize,
}

#[derive(Debug)]
pub struct WorkflowLuaHost {
    nodes: Vec<NodeDraft>,
    children: Vec<ChildDraft>,
    rules: Vec<RuleDraft>,
    predicates: Vec<(Predicate<usize>, usize)>,
    predicate_entries: usize,
    inputs: Vec<InputDraft>,
    sources: Vec<SourceDraft>,
    source_paths: SourcePaths,
    schemas: Vec<SchemaDraft>,
    facets: Vec<FacetDraft>,
    workflows: Vec<WorkflowDraft>,
    facet_module: LuaModule,

    request_source: usize,
    items_source: usize,
}

impl Default for WorkflowLuaHost {
    fn default() -> Self {
        Self::new()
    }
}
impl WorkflowLuaHost {
    pub fn new() -> Self {
        let mut host = Self {
            nodes: Vec::new(),
            children: Vec::new(),
            rules: Vec::new(),
            predicates: Vec::new(),
            predicate_entries: 0,
            inputs: Vec::new(),
            sources: vec![SourceDraft::Request, SourceDraft::Items],
            source_paths: SourcePaths::new(),
            schemas: Vec::new(),
            facets: Vec::new(),
            workflows: Vec::new(),
            facet_module: LuaModule::default(),
            request_source: 0,
            items_source: 1,
        };
        host.facet_module = host.make_facet_module();
        host
    }

    fn make_facet_module(&self) -> LuaModule {
        LuaModule {
            members: BTreeMap::from([
                (
                    "instruction".to_string(),
                    LuaModuleValue::Data(handle(HANDLE_FACET_INDEX, 0)),
                ),
                (
                    "policy".to_string(),
                    LuaModuleValue::Data(handle(HANDLE_FACET_INDEX, 1)),
                ),
                (
                    "knowledge".to_string(),
                    LuaModuleValue::Data(handle(HANDLE_FACET_INDEX, 2)),
                ),
            ]),
        }
    }

    fn releash_module(&self) -> LuaModule {
        let functions = [
            ("command", FN_COMMAND),
            ("session", FN_SESSION),
            ("fanout", FN_FANOUT),
            ("sequence", FN_SEQUENCE),
            ("child", FN_CHILD),
            ("next", FN_NEXT),
            ("when", FN_WHEN),
            ("all", FN_ALL),
            ("any", FN_ANY),
            ("switch", FN_SWITCH),
            ("loop_guard", FN_LOOP_GUARD),
            ("input", FN_INPUT),
            ("workflow", FN_WORKFLOW),
        ];
        let mut members = BTreeMap::new();
        for (name, function) in functions {
            members.insert(name.to_string(), LuaModuleValue::Function(function));
        }
        members.insert(
            "request".to_string(),
            LuaModuleValue::Data(handle(HANDLE_SOURCE, self.request_source)),
        );
        members.insert(
            "items".to_string(),
            LuaModuleValue::Data(handle(HANDLE_SOURCE, self.items_source)),
        );
        members.insert(
            "worktree".to_string(),
            LuaModuleValue::Module(LuaModule {
                members: BTreeMap::from([
                    (
                        "shared".to_string(),
                        LuaModuleValue::Data(handle(HANDLE_WORKTREE, 0)),
                    ),
                    (
                        "isolated".to_string(),
                        LuaModuleValue::Data(handle(HANDLE_WORKTREE, 1)),
                    ),
                ]),
            }),
        );
        members.insert(
            "completion".to_string(),
            LuaModuleValue::Module(LuaModule {
                members: BTreeMap::from([(
                    "approval".to_string(),
                    LuaModuleValue::Data(handle(HANDLE_COMPLETION, 0)),
                )]),
            }),
        );
        members.insert(
            "provider".to_string(),
            LuaModuleValue::Module(LuaModule {
                members: BTreeMap::from([
                    (
                        "claude".to_string(),
                        LuaModuleValue::Data(handle(HANDLE_PROVIDER, 0)),
                    ),
                    (
                        "codex".to_string(),
                        LuaModuleValue::Data(handle(HANDLE_PROVIDER, 1)),
                    ),
                ]),
            }),
        );
        members.insert(
            "schema".to_string(),
            LuaModuleValue::Module(LuaModule {
                members: BTreeMap::from([
                    (
                        "object".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_OBJECT),
                    ),
                    (
                        "array".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_ARRAY),
                    ),
                    (
                        "string".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_STRING),
                    ),
                    (
                        "boolean".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_BOOLEAN),
                    ),
                    (
                        "integer".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_INTEGER),
                    ),
                    (
                        "number".to_string(),
                        LuaModuleValue::Function(FN_SCHEMA_NUMBER),
                    ),
                ]),
            }),
        );
        LuaModule { members }
    }

    fn push_schema(&mut self, draft: SchemaDraft) -> LuaData {
        let index = self.schemas.len();
        self.schemas.push(draft);
        handle(HANDLE_SCHEMA, index)
    }

    fn push_source(&mut self, draft: SourceDraft) -> LuaData {
        let index = self.sources.len();
        self.sources.push(draft);
        handle(HANDLE_SOURCE, index)
    }

    /// arena に積まれた中間ハンドルの総数。
    pub fn arena_entries(&self) -> usize {
        self.nodes.len()
            + self.children.len()
            + self.rules.len()
            + self.predicate_entries
            + self.inputs.len()
            + self.sources.len()
            + self.schemas.len()
            + self.facets.len()
            + self.workflows.len()
    }

    /// Lua VM のメモリ上限は Rust 側の arena を数えないため、ビルダー呼び出しの
    /// 入口で総数を有界にする。`MAX_NODES_PER_WORKFLOW` に収まる定義は到達しない。
    fn ensure_arena_budget(
        &self,
        additional_entries: usize,
        location: &LuaSourceLocation,
    ) -> Result<(), LuaHostError> {
        if self.arena_entries().saturating_add(additional_entries) > MAX_HOST_ARENA_ENTRIES {
            return Err(host_error(
                "WFS010",
                format!(
                    "Lua definition exceeded the limit of {MAX_HOST_ARENA_ENTRIES} builder values"
                ),
                location.clone(),
            ));
        }
        Ok(())
    }

    fn build(
        self,
        workflow_index: usize,
        source_bytes: usize,
    ) -> Result<LuaDocument, LuaWorkflowError> {
        WorkflowGraphBuilder::new(self, source_bytes).build(workflow_index)
    }
}

impl LuaHost for WorkflowLuaHost {
    fn module(&self, name: &str) -> Option<LuaModule> {
        match name {
            "releash" => Some(self.releash_module()),
            "facets" => Some(self.facet_module.clone()),
            _ => None,
        }
    }

    fn call(
        &mut self,
        function: u32,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        self.ensure_arena_budget(1, &location)?;
        match function {
            FN_COMMAND => self.call_command(arguments, location),
            FN_SESSION => self.call_session(arguments, location),
            FN_FANOUT => self.call_fanout(arguments, location),
            FN_SEQUENCE => self.call_sequence(arguments, location),
            FN_CHILD => self.call_child(arguments, location),
            FN_NEXT => self.call_next(arguments, location),
            FN_WHEN => self.call_when(arguments, location),
            FN_ALL | FN_ANY => self.call_predicate(function == FN_ALL, arguments, location),
            FN_SWITCH => self.call_switch(arguments, location),
            FN_LOOP_GUARD => self.call_loop_guard(arguments, location),
            FN_INPUT => self.call_input(arguments, location),
            FN_SCHEMA_OBJECT => self.call_schema_object(arguments, location),
            FN_SCHEMA_ARRAY => self.call_schema_array(arguments, location),
            FN_SCHEMA_STRING => self.call_schema_string(arguments, location),
            FN_SCHEMA_BOOLEAN => {
                self.call_primitive_schema(arguments, location, SchemaDraftKind::Boolean)
            }
            FN_SCHEMA_INTEGER => {
                self.call_primitive_schema(arguments, location, SchemaDraftKind::Integer)
            }
            FN_SCHEMA_NUMBER => {
                self.call_primitive_schema(arguments, location, SchemaDraftKind::Number)
            }
            FN_WORKFLOW => self.call_workflow(arguments, location),
            _ => Err(host_error("WFS002", "unknown builder function", location)),
        }
    }

    fn index(
        &mut self,
        handle: &LuaHostHandle,
        key: &str,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        self.ensure_arena_budget(1, &location)?;
        if handle.kind == HANDLE_FACET_INDEX {
            let kind = match handle.index {
                0 => FacetKind::Instruction,
                1 => FacetKind::Policy,
                2 => FacetKind::Knowledge,
                _ => return Err(host_error("WFS002", "invalid facet index", location)),
            };
            let index = self.facets.len();
            self.facets.push(FacetDraft {
                kind,
                key: key.to_string(),
            });
            return Ok(LuaData::Handle(LuaHostHandle {
                kind: HANDLE_FACET.to_string(),
                index,
            }));
        }
        let (node, parent_path) = match handle.kind.as_str() {
            HANDLE_NODE => (
                handle.index,
                self.source_paths.root(SourceRoot::Node(handle.index)),
            ),
            HANDLE_INPUT => {
                let parent_path = self.source_paths.root(SourceRoot::Input(handle.index));
                return self.index_input(handle.index, parent_path, key, location);
            }
            HANDLE_SOURCE => match self.sources.get(handle.index) {
                Some(SourceDraft::Input { input, path, .. }) => {
                    return self.index_input(*input, *path, key, location);
                }
                Some(SourceDraft::Node { node, path, .. }) => (*node, *path),
                _ => {
                    return Err(host_error(
                        "WFS002",
                        "only a node or input source can be indexed",
                        location,
                    ));
                }
            },
            _ => {
                return Err(host_error(
                    "WFS002",
                    "only a node can be indexed as an artifact source",
                    location,
                ));
            }
        };
        let path = self.source_paths.child(parent_path, key);
        Ok(self.push_source(SourceDraft::Node {
            node,
            path,
            location,
        }))
    }
}

impl WorkflowLuaHost {
    fn call_command(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::COMMAND.check(&table, &location)?;
        let env = self.command_env_sources(&table, &location)?;
        let draft = NodeDraft {
            name: optional_string(&table, "name"),
            kind: NodeDraftKind::Command {
                command: checked_string(&table, "command"),
                env,
            },
            artifact: optional_handle(&table, "artifact"),
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            completion: parse_completion(&table, &location)?,
            worktree: parse_worktree(&table),
            location,
        };
        Ok(push_node(&mut self.nodes, draft))
    }

    fn command_env_sources(
        &mut self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<Vec<(String, usize)>, LuaHostError> {
        let Some(values) = optional_table(table, "env") else {
            return Ok(Vec::new());
        };
        let mut env = Vec::new();
        for (key, value) in &values.entries {
            self.ensure_arena_budget(1, location)?;
            let LuaTableKey::String(key) = key else {
                return Err(type_error("env", "string-keyed table", location));
            };
            let variable = key.clone();
            let source = expect_handle(value, HANDLE_SOURCE)
                .or_else(|_| self.input_as_source_index(value, location))
                .map_err(|_| type_error("env", "ReleashInput values", location))?;
            if !matches!(self.sources.get(source), Some(SourceDraft::Input { .. })) {
                return Err(type_error("env", "ReleashInput values", location));
            }
            env.push((variable, source));
        }
        Ok(env)
    }

    fn call_session(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::SESSION.check(&table, &location)?;
        let provider = match checked_handle(&table, "provider") {
            0 => "claude",
            1 => "codex",
            _ => return Err(host_error("WFS002", "invalid provider", location)),
        };
        let facets = if let Some(facets) = optional_table(&table, "facets") {
            self.parse_facets(facets, &location)?
        } else {
            FacetRefs::default()
        };
        let permission = optional_string(&table, "permission")
            .map(|value| {
                value.parse::<SessionPermission>().map_err(|error| {
                    host_field_error("WFS002", error.to_string(), location.clone(), "permission")
                })
            })
            .transpose()?;
        let lifetime = optional_string(&table, "lifetime")
            .map(|value| {
                value
                    .parse::<crate::domain::workflow::SessionLifetime>()
                    .map_err(|error| {
                        host_field_error("WFS002", error.to_string(), location.clone(), "lifetime")
                    })
            })
            .transpose()?
            .unwrap_or_default();
        let draft = NodeDraft {
            name: optional_string(&table, "name"),
            kind: NodeDraftKind::Session {
                provider,
                model: optional_string(&table, "model"),
                permission,
                lifetime,
                facets,
            },
            artifact: optional_handle(&table, "artifact"),
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            completion: parse_completion(&table, &location)?,
            worktree: parse_worktree(&table),
            location,
        };
        Ok(push_node(&mut self.nodes, draft))
    }

    fn parse_facets(
        &self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<FacetRefs, LuaHostError> {
        options::SESSION_FACETS.check(table, location)?;
        let policy = self.optional_facet(table, "policy", location)?;
        let instruction = self.optional_facet(table, "instruction", location)?;
        let knowledge = match optional_table(table, "knowledge") {
            None => Vec::new(),
            Some(values) => values
                .as_array()
                .ok_or_else(|| type_error("knowledge", "array", location))?
                .into_iter()
                .map(|value| {
                    let index = expect_handle(value, HANDLE_FACET)
                        .map_err(|_| type_error("knowledge", "matching Facet", location))?;
                    self.facet_key(index, "knowledge", location)
                })
                .collect::<Result<Vec<_>, _>>()?,
        };
        Ok(FacetRefs {
            policy,
            knowledge,
            instruction,
        })
    }

    fn optional_facet(
        &self,
        table: &LuaTableData,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<Option<String>, LuaHostError> {
        optional_handle(table, field)
            .map(|index| self.facet_key(index, field, location))
            .transpose()
    }

    fn facet_key(
        &self,
        index: usize,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<String, LuaHostError> {
        let facet = self
            .facets
            .get(index)
            .ok_or_else(|| type_error(field, "matching Facet", location))?;
        if options::SESSION_FACETS.facet_kind(field) != Some(facet.kind) {
            return Err(type_error(field, "matching Facet", location));
        }
        Ok(facet.key.clone())
    }

    fn call_fanout(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::FANOUT.check_with_sources(&table, &location, &self.sources)?;
        let items = match table.get_string("items") {
            Some(LuaData::Table(values)) => Some(FanoutItemsDraft::Literal(lua_array_to_json(
                values, &location,
            )?)),
            Some(LuaData::Handle(source)) => Some(FanoutItemsDraft::Source(source.index)),
            _ => None,
        };
        let draft = NodeDraft {
            name: optional_string(&table, "name"),
            kind: NodeDraftKind::Fanout {
                children: child_indices(&table, &location)?,
                items,
            },
            artifact: None,
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            completion: parse_completion(&table, &location)?,
            worktree: parse_worktree(&table),
            location,
        };
        Ok(push_node(&mut self.nodes, draft))
    }

    fn node_as_source_index(
        &mut self,
        value: &LuaData,
        location: &LuaSourceLocation,
    ) -> Result<usize, ()> {
        let node = expect_handle(value, HANDLE_NODE)?;
        let index = self.sources.len();
        let path = self.source_paths.root(SourceRoot::Node(node));
        self.sources.push(SourceDraft::Node {
            node,
            path,
            location: location.clone(),
        });
        Ok(index)
    }

    fn call_sequence(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::SEQUENCE.check(&table, &location)?;
        let draft = NodeDraft {
            name: optional_string(&table, "name"),
            kind: NodeDraftKind::Sequence {
                children: child_indices(&table, &location)?,
                entry: optional_handle(&table, "entry"),
            },
            artifact: None,
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            completion: parse_completion(&table, &location)?,
            worktree: parse_worktree(&table),
            location,
        };
        Ok(push_node(&mut self.nodes, draft))
    }

    fn call_child(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::CHILD.check(&table, &location)?;
        let inputs = self.parse_inputs(&table, &location)?;
        let rules = optional_handle_array(&table, "rules", HANDLE_RULE, &location)?;
        let index = self.children.len();
        self.children.push(ChildDraft {
            node: checked_handle(&table, "node"),
            inputs,
            rules,
            location,
        });
        Ok(handle(HANDLE_CHILD, index))
    }

    fn parse_inputs(
        &mut self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<Vec<(String, usize)>, LuaHostError> {
        let Some(values) = optional_table(table, "inputs") else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for (key, value) in &values.entries {
            // inputs は 1 回の呼び出しで要素数ぶんの Source を積むため、
            // 呼び出し入口の検査だけでは上限を超えられる。要素ごとに見る。
            self.ensure_arena_budget(1, location)?;
            let LuaTableKey::String(key) = key else {
                return Err(type_error("inputs", "string-keyed table", location));
            };
            let source = self
                .source_index(value, location)
                .map_err(|_| type_error("inputs", "Source values", location))?;
            result.push((key.clone(), source));
        }
        Ok(result)
    }

    fn input_as_source_index(
        &mut self,
        value: &LuaData,
        location: &LuaSourceLocation,
    ) -> Result<usize, ()> {
        let input = expect_handle(value, HANDLE_INPUT)?;
        let index = self.sources.len();
        let path = self.source_paths.root(SourceRoot::Input(input));
        self.sources.push(SourceDraft::Input {
            input,
            path,
            location: location.clone(),
        });
        Ok(index)
    }

    fn call_next(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let node = one_handle(arguments, HANDLE_NODE, &location)?;
        Ok(push_rule(&mut self.rules, RuleDraft::Next(node)))
    }

    fn call_when(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::WHEN.check_with_sources(&table, &location, &self.sources)?;
        let Some(LuaData::Handle(on)) = table.get_string("on") else {
            unreachable!("Options checked on")
        };
        let (on, predicate_size) = if on.kind == HANDLE_PREDICATE {
            self.copy_predicate(on.index, "on", &location)?
        } else {
            (Predicate::Ref(on.index), 1)
        };
        self.ensure_arena_budget(1, &location)?;
        let draft = RuleDraft::When {
            on,
            predicate_size,
            on_true: checked_handle(&table, "on_true"),
            next: checked_handle(&table, "next"),
        };
        Ok(push_rule(&mut self.rules, draft))
    }

    fn call_predicate(
        &mut self,
        all: bool,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let elements = match arguments.as_slice() {
            [LuaData::Table(table)] => table.as_array(),
            _ => None,
        }
        .ok_or_else(|| {
            host_error(
                "WFS002",
                PredicateShapeError::ExpectedArray.to_string(),
                location.clone(),
            )
        })?;
        let mut predicates = Vec::with_capacity(elements.len());
        let mut size = 1;
        for value in elements {
            let (predicate, entries) =
                self.predicate_value(value, "predicate element", &location)?;
            predicates.push(predicate);
            size += entries;
        }
        let predicate = if all {
            Predicate::and(predicates)
        } else {
            Predicate::or(predicates)
        }
        .map_err(|error| {
            host_error(
                "WFS002",
                PredicateShapeError::from(error).to_string(),
                location.clone(),
            )
        })?;
        self.ensure_arena_budget(1, &location)?;
        self.predicate_entries += 1;
        let index = self.predicates.len();
        self.predicates.push((predicate, size));
        Ok(handle(HANDLE_PREDICATE, index))
    }

    fn copy_predicate(
        &mut self,
        index: usize,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<(Predicate<usize>, usize), LuaHostError> {
        let (predicate, size) = self.predicates.get(index).ok_or_else(|| {
            host_field_error(
                "WFS002",
                PredicateShapeError::InvalidPredicate.to_string(),
                location.clone(),
                field,
            )
        })?;
        self.ensure_arena_budget(*size, location)?;
        let result = (predicate.clone(), *size);
        self.predicate_entries += size;
        Ok(result)
    }

    fn predicate_value(
        &mut self,
        value: &LuaData,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<(Predicate<usize>, usize), LuaHostError> {
        if let Ok(index) = expect_handle(value, HANDLE_PREDICATE) {
            return self.copy_predicate(index, field, location);
        }
        self.ensure_arena_budget(1, location)?;
        let source = self.predicate_source(value, field, location)?;
        self.predicate_entries += 1;
        Ok((Predicate::Ref(source), 1))
    }

    fn predicate_source(
        &self,
        value: &LuaData,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<usize, LuaHostError> {
        artifact_field_index(value, &self.sources).ok_or_else(|| {
            if is_reference(value) {
                return host_error("WFS002", RULE_FIELD_ERROR, location.clone());
            }
            host_field_error(
                "WFS002",
                PredicateShapeError::InvalidPredicate.to_string(),
                location.clone(),
                field,
            )
        })
    }

    fn call_switch(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::SWITCH.check_with_sources(&table, &location, &self.sources)?;
        let cases = checked_table(&table, "cases");
        let mut targets = BTreeMap::new();
        for (key, value) in &cases.entries {
            let key = lua_key_as_case(key)
                .ok_or_else(|| type_error("cases", "scalar-keyed Node map", &location))?;
            let target = expect_handle(value, HANDLE_NODE)
                .map_err(|_| type_error("cases", "scalar-keyed Node map", &location))?;
            targets.insert(key, target);
        }
        let draft = RuleDraft::Switch {
            on: checked_handle(&table, "on"),
            cases: targets,
            next: optional_handle(&table, "next"),
        };
        Ok(push_rule(&mut self.rules, draft))
    }

    fn call_loop_guard(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::LOOP_GUARD.check(&table, &location)?;
        let Some(LuaData::Integer(value)) = table.get_string("max_iterations") else {
            unreachable!("Options checked max_iterations")
        };
        let max_iterations =
            u32::try_from(*value).map_err(|_| type_error("max_iterations", "u32", &location))?;
        let draft = RuleDraft::LoopGuard {
            max_iterations,
            on_exhausted: checked_handle(&table, "on_exhausted"),
        };
        Ok(push_rule(&mut self.rules, draft))
    }

    fn call_input(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        if !(1..=2).contains(&arguments.len()) {
            return Err(host_error(
                "WFS002",
                "input expects name and optional contract",
                location,
            ));
        }
        let name = match &arguments[0] {
            LuaData::String(value) if !value.is_empty() => value.clone(),
            _ => return Err(type_error("input name", "non-empty string", &location)),
        };
        let contract = arguments
            .get(1)
            .map(|value| expect_handle(value, HANDLE_SCHEMA))
            .transpose()
            .map_err(|_| type_error("input contract", "Schema", &location))?;
        let index = self.inputs.len();
        self.inputs.push(InputDraft { name, contract });
        Ok(handle(HANDLE_INPUT, index))
    }

    fn call_schema_object(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::OBJECT_SCHEMA.check(&table, &location)?;
        let raw_properties = checked_table(&table, "properties");
        let mut properties = BTreeMap::new();
        for (key, value) in &raw_properties.entries {
            let LuaTableKey::String(key) = key else {
                return Err(type_error(
                    "properties",
                    "string-keyed Schema map",
                    &location,
                ));
            };
            let schema = expect_handle(value, HANDLE_SCHEMA)
                .map_err(|_| type_error("properties", "string-keyed Schema map", &location))?;
            properties.insert(key.clone(), schema);
        }
        let required = optional_string_array(&table, "required", &location)?
            .unwrap_or_default()
            .into_iter()
            .collect();
        Ok(self.push_schema(SchemaDraft {
            name: optional_string(&table, "name"),
            kind: SchemaDraftKind::Object {
                properties,
                required,
            },
        }))
    }

    fn call_schema_array(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::ARRAY_SCHEMA.check(&table, &location)?;
        Ok(self.push_schema(SchemaDraft {
            name: optional_string(&table, "name"),
            kind: SchemaDraftKind::Array {
                items: checked_handle(&table, "items"),
            },
        }))
    }

    fn call_schema_string(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::STRING_SCHEMA.check(&table, &location)?;
        Ok(self.push_schema(SchemaDraft {
            name: None,
            kind: SchemaDraftKind::String {
                values: optional_string_array(&table, "enum", &location)?,
            },
        }))
    }

    fn call_primitive_schema(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
        kind: SchemaDraftKind,
    ) -> Result<LuaData, LuaHostError> {
        if !arguments.is_empty() {
            return Err(host_error(
                "WFS002",
                "primitive schema expects no arguments",
                location,
            ));
        }
        Ok(self.push_schema(SchemaDraft { name: None, kind }))
    }

    fn call_workflow(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::WORKFLOW.check(&table, &location)?;
        let name = checked_string(&table, "name");
        let description = checked_string(&table, "description");
        let index = self.workflows.len();
        let main = checked_handle(&table, "main");
        self.workflows.push(WorkflowDraft {
            name,
            description,
            main,
        });
        Ok(handle(HANDLE_WORKFLOW, index))
    }

    fn source_index(&mut self, value: &LuaData, location: &LuaSourceLocation) -> Result<usize, ()> {
        expect_handle(value, HANDLE_SOURCE)
            .or_else(|_| self.node_as_source_index(value, location))
            .or_else(|_| self.input_as_source_index(value, location))
    }

    fn index_input(
        &mut self,
        input: usize,
        parent_path: usize,
        key: &str,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let path = self.source_paths.child(parent_path, key);
        Ok(self.push_source(SourceDraft::Input {
            input,
            path,
            location,
        }))
    }
}
mod document;
mod options;
use document::WorkflowGraphBuilder;
pub fn handle(kind: &str, index: usize) -> LuaData {
    LuaData::Handle(LuaHostHandle {
        kind: kind.to_string(),
        index,
    })
}

fn push_node(nodes: &mut Vec<NodeDraft>, draft: NodeDraft) -> LuaData {
    let index = nodes.len();
    nodes.push(draft);
    handle(HANDLE_NODE, index)
}

fn push_rule(rules: &mut Vec<RuleDraft>, draft: RuleDraft) -> LuaData {
    let index = rules.len();
    rules.push(draft);
    handle(HANDLE_RULE, index)
}

fn expect_handle_data(value: &LuaData, kind: &str) -> Result<usize, String> {
    expect_handle(value, kind).map_err(|_| format!("Lua chunk must return a {kind} value"))
}

fn expect_handle(value: &LuaData, kind: &str) -> Result<usize, ()> {
    match value {
        LuaData::Handle(handle) if handle.kind == kind => Ok(handle.index),
        _ => Err(()),
    }
}

fn one_table(
    arguments: Vec<LuaData>,
    location: &LuaSourceLocation,
) -> Result<LuaTableData, LuaHostError> {
    match arguments.as_slice() {
        [LuaData::Table(table)] => Ok(table.clone()),
        _ => Err(host_error(
            "WFS002",
            "builder expects exactly one table argument",
            location.clone(),
        )),
    }
}

fn one_handle(
    arguments: Vec<LuaData>,
    kind: &str,
    location: &LuaSourceLocation,
) -> Result<usize, LuaHostError> {
    match arguments.as_slice() {
        [value] => expect_handle(value, kind).map_err(|_| type_error("argument", kind, location)),
        _ => Err(host_error(
            "WFS002",
            "builder expects exactly one argument",
            location.clone(),
        )),
    }
}

fn checked_string(table: &LuaTableData, field: &str) -> String {
    optional_string(table, field).expect("Options checked the required string")
}

fn checked_table<'a>(table: &'a LuaTableData, field: &str) -> &'a LuaTableData {
    optional_table(table, field).expect("Options checked the required table")
}

fn checked_handle(table: &LuaTableData, field: &str) -> usize {
    optional_handle(table, field).expect("Options checked the required handle")
}

fn child_indices(
    table: &LuaTableData,
    location: &LuaSourceLocation,
) -> Result<Vec<usize>, LuaHostError> {
    handle_array(
        checked_table(table, "children"),
        "children",
        HANDLE_CHILD,
        location,
    )
}

fn optional_string(table: &LuaTableData, field: &str) -> Option<String> {
    match table.get_string(field) {
        Some(LuaData::String(value)) => Some(value.clone()),
        _ => None,
    }
}

fn optional_table<'a>(table: &'a LuaTableData, field: &str) -> Option<&'a LuaTableData> {
    let LuaData::Table(value) = table.get_string(field)? else {
        return None;
    };
    Some(value)
}

fn optional_handle(table: &LuaTableData, field: &str) -> Option<usize> {
    let LuaData::Handle(handle) = table.get_string(field)? else {
        return None;
    };
    Some(handle.index)
}

fn optional_handle_array(
    table: &LuaTableData,
    field: &str,
    kind: &str,
    location: &LuaSourceLocation,
) -> Result<Option<Vec<usize>>, LuaHostError> {
    optional_table(table, field)
        .map(|values| handle_array(values, field, kind, location))
        .transpose()
}

fn handle_array(
    values: &LuaTableData,
    field: &str,
    kind: &str,
    location: &LuaSourceLocation,
) -> Result<Vec<usize>, LuaHostError> {
    values
        .as_array()
        .ok_or_else(|| type_error(field, "array", location))?
        .into_iter()
        .map(|value| expect_handle(value, kind).map_err(|_| type_error(field, kind, location)))
        .collect()
}

fn optional_string_array(
    table: &LuaTableData,
    field: &str,
    location: &LuaSourceLocation,
) -> Result<Option<Vec<String>>, LuaHostError> {
    let Some(values) = optional_table(table, field) else {
        return Ok(None);
    };
    values
        .as_array()
        .ok_or_else(|| type_error(field, "string array", location))?
        .into_iter()
        .map(|value| match value {
            LuaData::String(value) => Ok(value.clone()),
            _ => Err(type_error(field, "string array", location)),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn parse_worktree(table: &LuaTableData) -> Option<crate::domain::workflow::WorktreeMode> {
    use crate::domain::workflow::WorktreeMode;
    let LuaData::Handle(mode) = table.get_string("worktree")? else {
        return None;
    };
    [WorktreeMode::Shared, WorktreeMode::Isolated]
        .get(mode.index)
        .copied()
}

fn parse_completion(
    table: &LuaTableData,
    location: &LuaSourceLocation,
) -> Result<NodeCompletion, LuaHostError> {
    use super::completion_wire::CompletionShapeError;

    let error = |error: CompletionShapeError| {
        host_field_error("WFS002", error.to_string(), location.clone(), "completion")
    };
    let Some(completion) = optional_table(table, "completion") else {
        return Ok(NodeCompletion::default());
    };
    options::COMPLETION
        .check(completion, location)
        .map_err(|failure| {
            if completion.entries.is_empty() {
                error(CompletionShapeError::Empty)
            } else if completion.as_array().is_some() {
                error(CompletionShapeError::ExpectedMap)
            } else if failure.field.is_none() {
                host_field_error(
                    "WFS002",
                    "completion map only accepts the key 'require'",
                    location.clone(),
                    "completion",
                )
            } else {
                failure
            }
        })?;
    Ok(NodeCompletion::require_approval())
}

const RULE_FIELD_ERROR: &str = "rule discriminator must reference the current child artifact field";

fn is_reference(value: &LuaData) -> bool {
    [HANDLE_NODE, HANDLE_INPUT, HANDLE_SOURCE]
        .into_iter()
        .any(|kind| expect_handle(value, kind).is_ok())
}

fn artifact_field_index(value: &LuaData, sources: &[SourceDraft]) -> Option<usize> {
    let index = expect_handle(value, HANDLE_SOURCE).ok()?;
    matches!(sources.get(index), Some(SourceDraft::Node { .. })).then_some(index)
}

fn lua_array_to_json(
    table: &LuaTableData,
    location: &LuaSourceLocation,
) -> Result<Vec<Value>, LuaHostError> {
    table
        .as_array()
        .ok_or_else(|| type_error("items", "literal array", location))?
        .into_iter()
        .map(|value| lua_to_json(value, location))
        .collect()
}

fn lua_to_json(value: &LuaData, location: &LuaSourceLocation) -> Result<Value, LuaHostError> {
    match value {
        LuaData::Nil => Ok(Value::Null),
        LuaData::Boolean(value) => Ok(Value::Bool(*value)),
        LuaData::Integer(value) => Ok(Value::Number((*value).into())),
        LuaData::Number(value) => Number::from_f64(*value)
            .map(Value::Number)
            .ok_or_else(|| type_error("items", "finite JSON value", location)),
        LuaData::String(value) => Ok(Value::String(value.clone())),
        LuaData::Table(table) => {
            if let Some(array) = table.as_array() {
                return array
                    .into_iter()
                    .map(|value| lua_to_json(value, location))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array);
            }
            let mut object = serde_json::Map::new();
            for (key, value) in &table.entries {
                let LuaTableKey::String(key) = key else {
                    return Err(type_error("items", "JSON-compatible value", location));
                };
                object.insert(key.clone(), lua_to_json(value, location)?);
            }
            Ok(Value::Object(object))
        }
        LuaData::Handle(_) => Err(type_error("items", "JSON-compatible value", location)),
    }
}

fn lua_key_as_case(key: &LuaTableKey) -> Option<String> {
    match key {
        LuaTableKey::Boolean(value) => Some(value.to_string()),
        LuaTableKey::Integer(value) => Some(value.to_string()),
        LuaTableKey::String(value) => Some(value.clone()),
    }
}

fn missing_field(field: &str, location: &LuaSourceLocation) -> LuaHostError {
    host_field_error(
        "WFS002",
        format!("missing required field '{field}'"),
        location.clone(),
        field,
    )
}

fn type_error(field: &str, expected: &str, location: &LuaSourceLocation) -> LuaHostError {
    host_field_error(
        "WFS002",
        format!("field '{field}' must be {expected}"),
        location.clone(),
        field,
    )
}

fn host_error(code: &str, message: impl Into<String>, location: LuaSourceLocation) -> LuaHostError {
    LuaHostError {
        category: code.to_string(),
        message: message.into(),
        location: Some(location),
        field: None,
    }
}

fn host_field_error(
    code: &str,
    message: impl Into<String>,
    location: LuaSourceLocation,
    field: &str,
) -> LuaHostError {
    LuaHostError {
        category: code.to_string(),
        message: message.into(),
        location: Some(location),
        field: Some(field.to_string()),
    }
}

fn build_error(
    code: &str,
    message: impl Into<String>,
    location: Option<LuaSourceLocation>,
) -> LuaWorkflowError {
    LuaWorkflowError {
        code: code.to_string(),
        message: message.into(),
        location,
        field: None,
    }
}

#[cfg(test)]
#[path = "mod_test.rs"]
mod mod_tests;

#[cfg(feature = "test-support")]
impl WorkflowLuaHost {
    pub fn test_predicate_entries(&self) -> usize {
        self.predicate_entries
    }
    pub fn test_predicates(&self) -> &Vec<(Predicate<usize>, usize)> {
        &self.predicates
    }
    pub fn test_rules(&self) -> &Vec<RuleDraft> {
        &self.rules
    }
    pub fn test_sources(&self) -> &Vec<SourceDraft> {
        &self.sources
    }
}

#[cfg(feature = "test-support")]
impl WorkflowLuaHost {
    pub fn test_predicate_entries_mut(&mut self) -> &mut usize {
        &mut self.predicate_entries
    }
}

#[cfg(feature = "test-support")]
impl WorkflowLuaHost {
    pub fn test_child_inputs(&self, index: usize) -> &[(String, usize)] {
        &self.children[index].inputs
    }
    pub fn test_source_fields(&self, path: usize) -> Vec<String> {
        self.source_paths.fields(path)
    }
}

#[cfg(feature = "test-support")]
pub fn test_handle_index(value: &LuaData, kind: &str) -> Option<usize> {
    expect_handle(value, kind).ok()
}
