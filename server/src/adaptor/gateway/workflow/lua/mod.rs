use crate::domain::workflow::{
    DefinitionErrorKind, DefinitionOrigins, DiagnosticKind, LuaModuleName,
};
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(feature = "test-support")]
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

#[cfg(test)]
use crate::domain::workflow::value_objects::SessionPermission;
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
    let mut failure = build_error(
        error.code(),
        error.message.clone(),
        error
            .node_name
            .as_ref()
            .and_then(|n| doc.node_locations.get(n))
            .cloned(),
    );
    failure.field = error.field.clone();
    Err(failure)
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
    kind: &'static str,
    fields: LuaTableData,
    location: LuaSourceLocation,
}
#[derive(Debug, Clone)]
struct ChildDraft {
    fields: LuaTableData,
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
    SpecialField(&'static str, usize),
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
            Self::ItemField(path) | Self::SpecialField(_, path) => *path,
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
    const REQUEST: usize = 0;
    const ITEMS: usize = 1;
    const EXIT: usize = 2;

    fn new() -> Self {
        Self {
            parents: vec![None, None, None],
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
    kind: &'static str,
    fields: LuaTableData,
}

#[derive(Debug, Clone)]
struct WorkflowDraft {
    fields: LuaTableData,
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
    retained_entries: usize,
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
            retained_entries: 0,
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
            + self.retained_entries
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
            FN_COMMAND | FN_SESSION | FN_SEQUENCE | FN_FANOUT => {
                let fields = one_table(arguments, &location)?;
                let kind = match function {
                    FN_COMMAND => "command",
                    FN_SESSION => "session",
                    FN_SEQUENCE => "sequence",
                    _ => "fanout",
                };
                self.retain_fields(&fields, &location)?;
                Ok(push_node(
                    &mut self.nodes,
                    NodeDraft {
                        name: optional_name(&fields, &location)?,
                        fields,
                        kind,
                        location,
                    },
                ))
            }
            FN_CHILD => {
                let fields = one_table(arguments, &location)?;
                self.retain_fields(&fields, &location)?;
                let index = self.children.len();
                self.children.push(ChildDraft { fields, location });
                Ok(handle(HANDLE_CHILD, index))
            }
            FN_INPUT => self.call_input(arguments, location),
            FN_SCHEMA_OBJECT | FN_SCHEMA_ARRAY | FN_SCHEMA_STRING | FN_SCHEMA_BOOLEAN
            | FN_SCHEMA_INTEGER | FN_SCHEMA_NUMBER => {
                let kind = match function {
                    FN_SCHEMA_OBJECT => "object",
                    FN_SCHEMA_ARRAY => "array",
                    FN_SCHEMA_STRING => "string",
                    FN_SCHEMA_BOOLEAN => "boolean",
                    FN_SCHEMA_INTEGER => "integer",
                    _ => "number",
                };
                if matches!(
                    function,
                    FN_SCHEMA_BOOLEAN | FN_SCHEMA_INTEGER | FN_SCHEMA_NUMBER
                ) && !arguments.is_empty()
                {
                    return Err(type_error(kind, "called without arguments", &location));
                }
                let fields = if arguments.is_empty() {
                    LuaTableData::default()
                } else {
                    one_table(arguments, &location)?
                };
                self.retain_fields(&fields, &location)?;
                if fields.get_string("type").is_some() {
                    return Err(host_field_error(
                        DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
                        "unknown field 'type'".to_string(),
                        location,
                        "type",
                    ));
                }
                if function == FN_SCHEMA_OBJECT && fields.get_string("properties").is_none() {
                    return Err(missing_field("properties", &location));
                }
                Ok(self.push_schema(SchemaDraft {
                    name: optional_name(&fields, &location)?,
                    fields,
                    kind,
                }))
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
            "exit" => {
                let path = self.source_paths.child(SourcePaths::EXIT, key);
                return Ok(self.push_source(SourceDraft::SpecialField("exit", path)));
            }
            HANDLE_SOURCE => match self.sources.get(handle.index) {
                Some(SourceDraft::Request) => {
                    let path = self.source_paths.child(SourcePaths::REQUEST, key);
                    return Ok(self.push_source(SourceDraft::SpecialField("request", path)));
                }
                Some(SourceDraft::SpecialField(name, path)) => {
                    let path = self.source_paths.child(*path, key);
                    return Ok(self.push_source(SourceDraft::SpecialField(name, path)));
                }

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

fn table_weight(table: &LuaTableData) -> usize {
    table
        .entries
        .iter()
        .map(|(key, value)| {
            let bytes = match key {
                LuaTableKey::String(s) => s.len(),
                _ => 0,
            };
            let extra = match value {
                LuaData::Table(nested) => table_weight(nested),
                LuaData::String(s) => s.len().div_ceil(std::mem::size_of::<LuaData>()),
                _ => 0,
            };
            1 + bytes.div_ceil(std::mem::size_of::<LuaData>()) + extra
        })
        .sum()
}

impl WorkflowLuaHost {
    fn retain_fields(
        &mut self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<(), LuaHostError> {
        let retained = table_weight(table);
        self.ensure_arena_budget(1 + retained, location)?;
        self.retained_entries += retained;
        Ok(())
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
            LuaData::String(value) => value.clone(),
            _ => return Err(type_error("input name", "string", &location)),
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

    fn call_workflow(
        &mut self,
        arguments: Vec<LuaData>,
        location: LuaSourceLocation,
    ) -> Result<LuaData, LuaHostError> {
        let table = one_table(arguments, &location)?;
        let main = table
            .get_string("main")
            .ok_or_else(|| missing_field("main", &location))?;
        let main =
            expect_handle(main, HANDLE_NODE).map_err(|_| type_error("main", "node", &location))?;
        self.retain_fields(&table, &location)?;
        let index = self.workflows.len();
        self.workflows.push(WorkflowDraft {
            fields: table,
            main,
        });
        Ok(handle(HANDLE_WORKFLOW, index))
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

fn optional_name(
    table: &LuaTableData,
    location: &LuaSourceLocation,
) -> Result<Option<String>, LuaHostError> {
    match table.get_string("name") {
        None => Ok(None),
        Some(LuaData::String(name)) => Ok(Some(name.clone())),
        _ => Err(type_error("name", "string", location)),
    }
}

fn optional_table<'a>(table: &'a LuaTableData, field: &str) -> Option<&'a LuaTableData> {
    let LuaData::Table(value) = table.get_string(field)? else {
        return None;
    };
    Some(value)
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
