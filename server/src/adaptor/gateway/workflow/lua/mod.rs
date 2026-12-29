use crate::domain::workflow::{
    DefinitionErrorKind, DefinitionOrigins, DiagnosticKind, LuaModuleName,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
#[cfg(feature = "test-support")]
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

use crate::domain::workflow::value_objects::{SchemaDef, SessionPermission, SessionPrompts};
use crate::infrastructure::lua::{
    evaluate, LuaData, LuaEvaluationRequest, LuaFailure, LuaHost, LuaHostError, LuaHostHandle,
    LuaLimits, LuaModule, LuaModuleValue, LuaSourceLocation, LuaTableData, LuaTableKey,
};
use serde_json::json;

pub(crate) mod stubs;

/// 一度の評価で Lua 側から生成できる中間ハンドルの総数。Lua VM のメモリ上限は
/// Rust 側の arena を数えないため、ここで別途有界にする。
pub const MAX_HOST_ARENA_ENTRIES: usize = 100_000;

pub const HANDLE_NODE: &str = "node";
pub const HANDLE_CHILD: &str = "child";
const HANDLE_INPUT: &str = "input";
pub const HANDLE_SOURCE: &str = "source";
const HANDLE_SCHEMA: &str = "schema";
const HANDLE_WORKFLOW: &str = "workflow";

const FN_COMMAND: u32 = 1;
const FN_SESSION: u32 = 2;
const FN_FANOUT: u32 = 3;
const FN_SEQUENCE: u32 = 4;
const FN_CHILD: u32 = 5;
const FN_INPUT: u32 = 11;
const FN_SCHEMA_OBJECT: u32 = 12;
const FN_SCHEMA_ARRAY: u32 = 13;
const FN_SCHEMA_STRING: u32 = 14;
const FN_SCHEMA_BOOLEAN: u32 = 15;
const FN_SCHEMA_INTEGER: u32 = 16;
const FN_SCHEMA_NUMBER: u32 = 17;
const FN_WORKFLOW: u32 = 18;

pub(super) struct LuaDocument {
    pub yaml: String,
    pub node_paths: BTreeMap<String, Option<String>>,
    pub node_locations: BTreeMap<String, LuaSourceLocation>,
}
#[cfg(any(test, feature = "test-support"))]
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
    load_with_origins(
        source_name,
        source,
        &test_origins(workflows_dir),
        LuaLimits::default(),
    )
}

#[cfg(any(test, feature = "test-support"))]
fn load_with_origins(
    source_name: &str,
    source: &str,
    origins: &DefinitionOrigins,
    limits: LuaLimits,
) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    let doc = render(source_name, source, origins, limits)?;
    let result = super::diagnostics::diagnose_rendered(
        &doc,
        std::path::Path::new(source_name)
            .file_stem()
            .and_then(|n| n.to_str()),
    );
    if let Some(workflow) = result.workflow {
        return Ok(LuaWorkflowDefinition {
            workflow,
            yaml: doc.yaml,
        });
    }
    let error = result.diagnostics.first().ok_or_else(|| {
        build_error(
            DiagnosticKind::LuaEvaluation.code(),
            "missing workflow",
            None,
        )
    })?;
    Err(build_error(
        error.code(),
        error.message.clone(),
        error
            .node_name
            .as_ref()
            .and_then(|n| doc.node_locations.get(n))
            .cloned(),
    ))
}
#[cfg(feature = "test-support")]
pub(super) fn test_origins(dir: &Path) -> DefinitionOrigins {
    DefinitionOrigins::new(
        crate::domain::workflow::WorkflowDirectory::new(dir.into()),
        crate::acceptance_test_support::builtin_directory(),
    )
}
pub(super) fn render(
    source_name: &str,
    source: &str,
    origins: &DefinitionOrigins,
    limits: LuaLimits,
) -> Result<LuaDocument, LuaWorkflowError> {
    let host = WorkflowLuaHost::with_origins(origins.clone());
    let evaluation = evaluate(
        LuaEvaluationRequest {
            source_name,
            source,
            limits,
        },
        host,
    )
    .map_err(map_evaluation_error)?;
    let workflow_index =
        expect_handle_data(&evaluation.value, HANDLE_WORKFLOW).map_err(|message| {
            LuaWorkflowError {
                code: DiagnosticKind::LuaEvaluation.code().to_string(),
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
        crate::infrastructure::lua::LuaFailureKind::Syntax => DiagnosticKind::LuaSyntax.code(),
        crate::infrastructure::lua::LuaFailureKind::Require => DiagnosticKind::LuaRequire.code(),
        crate::infrastructure::lua::LuaFailureKind::Evaluation => {
            DiagnosticKind::LuaEvaluation.code()
        }
        crate::infrastructure::lua::LuaFailureKind::Host => error
            .category
            .as_deref()
            .unwrap_or(DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code()),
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
    approval: bool,
    isolated: bool,
    location: LuaSourceLocation,
}

#[derive(Debug, Clone)]
enum NodeDraftKind {
    Command {
        command: String,
        env: Vec<(String, usize)>,
    },
    Session {
        provider: String,
        model: Option<String>,
        permission: Option<SessionPermission>,
        lifetime: crate::domain::workflow::SessionLifetime,
        prompts: SessionPrompts,
    },
    Fanout {
        children: Vec<usize>,
    },
    Sequence {
        children: Vec<usize>,
    },
}
#[derive(Debug, Clone)]
struct ChildDraft {
    node: usize,
    inputs: Vec<(String, usize)>,
    each: Option<usize>,
    next: Option<LuaData>,
    guard: Option<LuaData>,
    location: LuaSourceLocation,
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
    ItemField(usize),
}

#[cfg(test)]
impl SourceDraft {
    fn path(&self) -> usize {
        match self {
            Self::Node { path, .. } | Self::Input { path, .. } => *path,
            Self::Request => SourcePaths::REQUEST,
            Self::Items => SourcePaths::ITEMS,
            Self::ItemField(path) => *path,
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
struct WorkflowDraft {
    description: String,
    main: usize,
}

#[derive(Debug)]
pub struct WorkflowLuaHost {
    origins: DefinitionOrigins,
    nodes: Vec<NodeDraft>,
    children: Vec<ChildDraft>,
    inputs: Vec<InputDraft>,
    sources: Vec<SourceDraft>,
    source_paths: SourcePaths,
    schemas: Vec<SchemaDraft>,
    workflows: Vec<WorkflowDraft>,

    request_source: usize,
    items_source: usize,
    edge_entries: usize,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for WorkflowLuaHost {
    fn default() -> Self {
        Self::new()
    }
}
impl WorkflowLuaHost {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> Self {
        Self::with_origins(DefinitionOrigins::new(
            crate::domain::workflow::WorkflowDirectory::new("/user".into()),
            "/builtin".into(),
        ))
    }
    fn with_origins(origins: DefinitionOrigins) -> Self {
        Self {
            origins,
            nodes: Vec::new(),
            children: Vec::new(),
            inputs: Vec::new(),
            sources: vec![SourceDraft::Request, SourceDraft::Items],
            source_paths: SourcePaths::new(),
            schemas: Vec::new(),
            workflows: Vec::new(),
            request_source: 0,
            items_source: 1,
            edge_entries: 0,
        }
    }

    fn releash_module(&self) -> LuaModule {
        let functions = [
            ("command", FN_COMMAND),
            ("session", FN_SESSION),
            ("fanout", FN_FANOUT),
            ("sequence", FN_SEQUENCE),
            ("child", FN_CHILD),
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
            "item".to_string(),
            LuaModuleValue::Data(handle(HANDLE_SOURCE, self.items_source)),
        );
        members.insert("exit".into(), LuaModuleValue::Data(handle("exit", 0)));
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
            + self.inputs.len()
            + self.sources.len()
            + self.schemas.len()
            + self.workflows.len()
            + self.edge_entries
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
                DiagnosticKind::LuaEvaluation.code(),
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
    fn module_paths(&self, name: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
        let name = LuaModuleName::new(name)
            .map_err(|e: crate::domain::workflow::InvalidLuaModuleName| e.to_string())?;
        Ok(self
            .origins
            .module_files(&name)
            .into_iter()
            .map(|file| (file.directory().into(), file.location()))
            .collect())
    }
    fn module(&self, name: &str) -> Result<Option<LuaModule>, String> {
        match name {
            "releash" => Ok(Some(self.releash_module())),
            "facets" => Err("module could not be resolved".into()),
            _ => Ok(None),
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
            _ => Err(host_error(
                DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
                "unknown builder function",
                location,
            )),
        }
    }

    fn index(
        &mut self,
        handle: &LuaHostHandle,
        key: &str,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        self.ensure_arena_budget(1, &location)?;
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
                Some(source @ (SourceDraft::Items | SourceDraft::ItemField(_))) => {
                    let parent = if let SourceDraft::ItemField(path) = source {
                        *path
                    } else {
                        SourcePaths::ITEMS
                    };
                    let path = self.source_paths.child(parent, key);
                    return Ok(self.push_source(SourceDraft::ItemField(path)));
                }
                _ => {
                    return Err(host_error(
                        DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
                        "only a node or input source can be indexed",
                        location,
                    ));
                }
            },
            _ => {
                return Err(host_error(
                    DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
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
                command: checked_string(&table, "run"),
                env,
            },
            artifact: optional_handle(&table, "artifact"),
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            approval: parse_flag(&table, "approval", &location)?,
            isolated: parse_flag(&table, "isolated", &location)?,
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
        let provider = checked_string(&table, "provider");
        let prompts = if let Some(prompts) = optional_table(&table, "prompts") {
            self.parse_prompts(prompts, &location)?
        } else {
            SessionPrompts::default()
        };
        let permission = optional_string(&table, "permission")
            .map(|value| {
                value.parse::<SessionPermission>().map_err(|error| {
                    host_field_error(
                        DiagnosticKind::Definition(DefinitionErrorKind::InvalidValue).code(),
                        error.to_string(),
                        location.clone(),
                        "permission",
                    )
                })
            })
            .transpose()?;
        let lifetime = optional_string(&table, "lifetime")
            .map(|value| {
                value
                    .parse::<crate::domain::workflow::SessionLifetime>()
                    .map_err(|error| {
                        host_field_error(
                            DiagnosticKind::Definition(DefinitionErrorKind::InvalidValue).code(),
                            error.to_string(),
                            location.clone(),
                            "lifetime",
                        )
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
                prompts,
            },
            artifact: optional_handle(&table, "artifact"),
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            approval: parse_flag(&table, "approval", &location)?,
            isolated: parse_flag(&table, "isolated", &location)?,
            location,
        };
        Ok(push_node(&mut self.nodes, draft))
    }

    fn parse_prompts(
        &self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<SessionPrompts, LuaHostError> {
        options::SESSION_PROMPTS.check(table, location)?;
        Ok(SessionPrompts {
            system: optional_string_array(table, "system", location)?.unwrap_or_default(),
            user: optional_string_array(table, "user", location)?.unwrap_or_default(),
        })
    }

    fn call_fanout(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        options::FANOUT.check(&table, &location)?;
        let draft = NodeDraft {
            name: optional_string(&table, "name"),
            kind: NodeDraftKind::Fanout {
                children: child_indices(&table, &location)?,
            },
            artifact: None,
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            approval: parse_flag(&table, "approval", &location)?,
            isolated: parse_flag(&table, "isolated", &location)?,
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
            },
            artifact: None,
            input: optional_handle_array(&table, "input", HANDLE_INPUT, &location)?
                .unwrap_or_default(),
            approval: parse_flag(&table, "approval", &location)?,
            isolated: parse_flag(&table, "isolated", &location)?,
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
        let index = self.children.len();
        fn weight(value: &LuaData) -> usize {
            match value {
                LuaData::Table(table) => {
                    1 + table
                        .entries
                        .iter()
                        .map(|(key, v)| {
                            let bytes = if let LuaTableKey::String(s) = key {
                                s.len()
                            } else {
                                0
                            };
                            bytes.div_ceil(std::mem::size_of::<LuaData>()) + weight(v)
                        })
                        .sum::<usize>()
                }
                LuaData::String(s) => 1 + s.len().div_ceil(std::mem::size_of::<LuaData>()),
                _ => 1,
            }
        }
        let retained = ["next", "loop_guard"]
            .into_iter()
            .filter_map(|k| table.get_string(k))
            .map(weight)
            .sum::<usize>();
        self.ensure_arena_budget(1 + retained, &location)?;
        self.edge_entries += retained;
        let child = ChildDraft {
            node: checked_handle(&table, "node"),
            inputs,
            each: table
                .get_string("each")
                .map(|v| {
                    self.source_index(v, &location)
                        .map_err(|_| type_error("each", "input", &location))
                })
                .transpose()?,
            next: table.get_string("next").cloned(),
            guard: table.get_string("loop_guard").cloned(),
            location,
        };
        self.children.push(child);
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

    fn call_input(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        if !(1..=2).contains(&arguments.len()) {
            return Err(host_error(
                DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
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
                DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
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
        let description = checked_string(&table, "description");
        let index = self.workflows.len();
        let main = checked_handle(&table, "main");
        self.workflows.push(WorkflowDraft { description, main });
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
            DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
            "builder expects exactly one table argument",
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

fn parse_flag(
    table: &LuaTableData,
    field: &'static str,
    location: &LuaSourceLocation,
) -> Result<bool, LuaHostError> {
    match table.get_string(field) {
        None => Ok(false),
        Some(LuaData::Boolean(value)) => Ok(*value),
        _ => Err(type_error(field, "boolean", location)),
    }
}

fn lua_key_as_case(key: &LuaTableKey) -> String {
    match key {
        LuaTableKey::Boolean(value) => value.to_string(),
        LuaTableKey::Integer(value) => value.to_string(),
        LuaTableKey::String(value) => value.clone(),
    }
}

fn missing_field(field: &str, location: &LuaSourceLocation) -> LuaHostError {
    host_field_error(
        DiagnosticKind::Definition(DefinitionErrorKind::MissingField).code(),
        format!("missing required field '{field}'"),
        location.clone(),
        field,
    )
}

fn type_error(field: &str, expected: &str, location: &LuaSourceLocation) -> LuaHostError {
    host_field_error(
        DiagnosticKind::Definition(DefinitionErrorKind::InvalidValue).code(),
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
