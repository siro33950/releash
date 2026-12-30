use super::super::span_map::{ancestors, child_path, YamlSpanMap};
use super::*;
use crate::domain::workflow::value_objects::diagnostic::DiagnosticItem;
use std::hash::BuildHasher;

impl LuaDocument {
    pub(in super::super) fn assign_node_names(&self, diagnostics: &mut [DiagnosticItem]) {
        let mut nodes: HashMap<_, Option<&String>> = diagnostics
            .iter()
            .filter_map(|item| item.span.as_ref())
            .map(|span| ((span.start_line, span.start_col), None))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let Ok(spans) = YamlSpanMap::parse(&self.yaml) else {
            return;
        };
        for (path, span) in spans.positions() {
            let Some(node) = nodes.get_mut(&(span.start_line, span.start_col)) else {
                continue;
            };
            if let Some(name) = ancestors(path).find_map(|key| self.node_paths.get(key)) {
                *node = name.as_ref();
            }
        }
        for item in diagnostics {
            if let Some(Some(name)) = item
                .span
                .as_ref()
                .and_then(|span| nodes.get(&(span.start_line, span.start_col)))
            {
                item.node_name = Some((*name).clone());
            }
        }
    }
}

pub(super) struct WorkflowGraphBuilder {
    host: WorkflowLuaHost,
    names: HashMap<usize, String>,
    order: Vec<usize>,
    children_by_label: HashMap<usize, HashMap<String, (usize, bool)>>,
    schemas: Vec<(String, Value)>,
    schema_positions: HashMap<usize, usize>,
    anonymous: HashMap<u64, Vec<usize>>,
    reserved: HashSet<String>,
    expanded: usize,
    child_entries: usize,
    source_bytes: std::cell::Cell<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueContext {
    Plain,
    List,
    Artifact,
    Input,
    References,
    Reference,
    Each,
    Next,
    Cases,
    Target,
    Guard,
    Prompts,
}
impl ValueContext {
    fn node(key: &str) -> Self {
        match key {
            "input" => Self::Input,
            "artifact" => Self::Artifact,
            "env" => Self::References,
            "prompts" => Self::Prompts,
            _ => Self::Plain,
        }
    }
    fn child(key: &str) -> Self {
        match key {
            "inputs" => Self::References,
            "each" => Self::Each,
            "next" => Self::Next,
            "loop_guard" => Self::Guard,
            _ => Self::Plain,
        }
    }
    fn member(self, key: &str) -> Self {
        match (self, key) {
            (Self::References, _) | (Self::Next, "check" | "match") => Self::Reference,
            (Self::Cases, _)
            | (Self::Next, "pass" | "fail" | "default")
            | (Self::Guard, "on_exhausted") => Self::Target,
            (Self::Next, "cases") => Self::Cases,
            (Self::Prompts, "user" | "system") => Self::List,
            _ => Self::Plain,
        }
    }
    fn accepts(self, kind: &str) -> bool {
        match self {
            Self::Input => matches!(kind, HANDLE_INPUT | HANDLE_SOURCE | "exit"),
            Self::Artifact => kind == HANDLE_SCHEMA,
            Self::Next | Self::Reference | Self::Each | Self::Target => {
                matches!(kind, HANDLE_NODE | HANDLE_INPUT | HANDLE_SOURCE | "exit")
            }
            _ => false,
        }
    }
}

impl WorkflowGraphBuilder {
    pub(super) fn new(host: WorkflowLuaHost, source_bytes: usize) -> Self {
        let reserved = host.schemas.iter().filter_map(|s| s.name.clone()).collect();
        Self {
            host,
            names: HashMap::new(),
            order: Vec::new(),
            children_by_label: HashMap::new(),
            schemas: Vec::new(),
            schema_positions: HashMap::new(),
            anonymous: HashMap::new(),
            reserved,
            expanded: 0,
            child_entries: 0,
            source_bytes: source_bytes.into(),
        }
    }

    pub(super) fn build(mut self, index: usize) -> Result<LuaDocument, LuaWorkflowError> {
        let workflow = self.host.workflows.get(index).cloned().ok_or_else(|| {
            build_error(
                DiagnosticKind::LuaEvaluation.code(),
                "invalid workflow handle",
                None,
            )
        })?;
        self.collect_nodes(workflow.main)?;
        let mut locations = BTreeMap::new();
        let mut nodes = Entries(Vec::new());
        let mut node_paths = BTreeMap::new();
        for id in std::mem::take(&mut self.order) {
            let name = self.names[&id].clone();
            locations.insert(name.clone(), self.host.nodes[id].location.clone());
            node_paths.insert(child_path("nodes", &name), Some(name.clone()));
            nodes
                .0
                .push((name, self.node(self.host.nodes[id].clone())?));
        }
        self.schemas.sort_by(|a, b| a.0.cmp(&b.0));
        #[derive(serde::Serialize)]
        struct Document {
            #[serde(flatten)]
            fields: BTreeMap<String, Value>,
            #[serde(skip_serializing_if = "Entries::is_empty")]
            schemas: Entries<Value>,
            nodes: Entries<Value>,
        }
        let mut fields = BTreeMap::new();
        for (key, v) in &workflow.fields.entries {
            let k = lua_key_as_case(key);
            if k != "main" {
                fields.insert(k.clone(), self.value(v, ValueContext::Plain)?);
            }
        }
        let yaml = serde_saphyr::to_string(&Document {
            fields,
            schemas: Entries(self.schemas),
            nodes,
        })
        .map_err(|e| build_error(DiagnosticKind::LuaEvaluation.code(), e.to_string(), None))?;
        Ok(LuaDocument {
            yaml,
            node_locations: locations,
            node_paths,
        })
    }

    fn input_names(host: &WorkflowLuaHost, id: usize) -> HashSet<&str> {
        optional_table(&host.nodes[id].fields, "input")
            .into_iter()
            .flat_map(|table| table.entries.values())
            .filter_map(|value| match value {
                LuaData::String(name) => Some(name.as_str()),
                LuaData::Table(table) if table.entries.len() == 1 => {
                    match table.entries.keys().next()? {
                        LuaTableKey::String(name) => Some(name.as_str()),
                        _ => None,
                    }
                }
                LuaData::Handle(h) if h.kind == "exit" => Some("exit"),
                _ => expect_handle(value, HANDLE_INPUT)
                    .ok()
                    .map(|index| host.inputs[index].name.as_str()),
            })
            .collect()
    }

    fn collect_nodes(&mut self, main: usize) -> Result<(), LuaWorkflowError> {
        let mut namespace = crate::domain::workflow::value_objects::NodeNamespace::default();
        self.names.insert(main, namespace.register_distinct("main"));
        self.order.push(main);
        let mut inputs = HashSet::new();
        let mut indexed_children = HashSet::new();
        let mut depths = vec![0usize];
        let mut cursor = 0;
        let mut count = 0;
        while cursor < self.order.len() {
            let id = self.order[cursor];
            let depth = depths[cursor];
            cursor += 1;
            let input_names = Self::input_names(&self.host, id);
            inputs.extend(input_names.iter().copied());
            let Some(children) = optional_table(&self.host.nodes[id].fields, "children") else {
                continue;
            };
            let mut nodes = Vec::new();
            let mut destinations = Vec::new();
            for value in children.entries.values() {
                let Ok(index) = expect_handle(value, HANDLE_CHILD) else {
                    continue;
                };
                let child = &self.host.children[index];
                let next = optional_table(&child.fields, "next");
                let cases = next.and_then(|t| optional_table(t, "cases"));
                count += 1
                    + optional_table(&child.fields, "inputs").map_or(0, |t| t.entries.len())
                    + cases.map_or(0, |t| t.entries.len());
                if count > MAX_HOST_ARENA_ENTRIES {
                    return Err(build_error(
                        DiagnosticKind::LuaEvaluation.code(),
                        "child expansion limit exceeded",
                        Some(child.location.clone()),
                    ));
                }
                if let Some(target) = child.fields.get_string("node") {
                    nodes.push(target);
                    if let Ok(node) = expect_handle(target, HANDLE_NODE) {
                        if indexed_children.insert(node) {
                            let label = self.host.nodes[node].name.as_deref().unwrap_or("node");
                            self.children_by_label
                                .entry(id)
                                .or_default()
                                .entry(label.to_owned())
                                .or_insert((node, child.fields.get_string("each").is_some()));
                        }
                    }
                }
                let refs = [
                    child.fields.get_string("next"),
                    next.and_then(|t| t.get_string("pass")),
                    next.and_then(|t| t.get_string("fail")),
                    next.and_then(|t| t.get_string("default")),
                    optional_table(&child.fields, "loop_guard")
                        .and_then(|t| t.get_string("on_exhausted")),
                ];
                destinations.extend(
                    refs.into_iter()
                        .flatten()
                        .chain(cases.into_iter().flat_map(|t| t.entries.values())),
                );
            }
            for target in nodes.into_iter().chain(destinations) {
                let Ok(node) = expect_handle(target, HANDLE_NODE) else {
                    continue;
                };
                if let std::collections::hash_map::Entry::Vacant(entry) = self.names.entry(node) {
                    let label = self.host.nodes[node].name.as_deref().unwrap_or("node");
                    let mut name = namespace.register_distinct(label);
                    while input_names.contains(name.as_str())
                        && crate::domain::workflow::NameSite::Node.check(&name).is_ok()
                    {
                        name = namespace.register_distinct(label);
                    }
                    entry.insert(name);
                    if depth >= crate::infrastructure::lua::evaluator::MAX_TABLE_DEPTH {
                        return Err(build_error(
                            DiagnosticKind::LuaEvaluation.code(),
                            "node nesting limit exceeded",
                            Some(self.host.nodes[node].location.clone()),
                        ));
                    }
                    depths.push(depth + 1);
                    self.order.push(node);
                }
            }
        }
        for (id, draft) in self.host.nodes.iter().enumerate() {
            self.names.entry(id).or_insert_with(|| {
                let label = draft
                    .name
                    .as_deref()
                    .filter(|name| {
                        crate::domain::workflow::NameSite::Node.check(name).is_ok()
                            && *name != "item"
                    })
                    .unwrap_or("node");
                let mut name = namespace.register_distinct(label);
                while inputs.contains(name.as_str()) {
                    name = namespace.register_distinct(label);
                }
                name
            });
        }
        Ok(())
    }
    fn node(&mut self, draft: NodeDraft) -> Result<Value, LuaWorkflowError> {
        let mut result = json!({(draft.kind):{}});
        for (key, v) in &draft.fields.entries {
            let field = lua_key_as_case(key);
            if field == "name" {
                continue;
            }
            let value = if field == "children" {
                self.children(v)?
            } else {
                self.value(v, ValueContext::node(&field))?
            };
            if super::super::schema::is_node_field(&field) {
                result[&field] = value;
            } else {
                result[draft.kind][&field] = value;
            }
        }
        Ok(result)
    }

    fn children(&mut self, v: &LuaData) -> Result<Value, LuaWorkflowError> {
        let LuaData::Table(table) = v else {
            return Ok(json!({}));
        };
        let Some(array) = table.as_array() else {
            return Ok(json!({}));
        };
        let mut children = Vec::with_capacity(array.len());
        for entry in array {
            let Ok(index) = expect_handle(entry, HANDLE_CHILD) else {
                children.push(Value::Null);
                continue;
            };
            let child = &self.host.children[index];
            self.child_entries += 1 + table_weight(&child.fields);
            if self.child_entries > MAX_HOST_ARENA_ENTRIES {
                return Err(build_error(
                    DiagnosticKind::LuaEvaluation.code(),
                    "child expansion limit exceeded",
                    Some(child.location.clone()),
                ));
            }
            let child = child.clone();
            let Some(node) = child.fields.get_string("node") else {
                children.push(json!({}));
                continue;
            };
            let Ok(node) = expect_handle(node, HANDLE_NODE) else {
                children.push(Value::Null);
                continue;
            };
            let mut body = json!({});
            for (key, v) in &child.fields.entries {
                let key = lua_key_as_case(key);
                if key != "node" {
                    body[&key] =
                        self.value(v, ValueContext::child(&key))
                            .map_err(|mut error| {
                                error.field = Some(format!("children.{}.{key}", self.names[&node]));
                                error
                            })?;
                }
            }
            self.charge_source_bytes(self.names[&node].len())?;
            children.push(json!({(self.names[&node].clone()):body}));
        }
        Ok(Value::Array(children))
    }

    fn value(&mut self, v: &LuaData, context: ValueContext) -> Result<Value, LuaWorkflowError> {
        Ok(match v {
            LuaData::Nil => Value::Null,
            LuaData::Boolean(b) => json!(b),
            LuaData::Integer(n) => json!(n),
            LuaData::Number(n) => json!(n),
            LuaData::String(s) => json!(s),
            LuaData::Handle(h) => match h.kind.as_str() {
                kind if !context.accepts(kind) => Value::Null,
                HANDLE_NODE => Value::String(self.format_reference(
                    self.names[&h.index].clone(),
                    None,
                    None,
                )?),
                HANDLE_SCHEMA => json!(self.schema_name(h.index, 0)?),
                HANDLE_SOURCE => json!(self.source(h.index)?),
                HANDLE_INPUT => {
                    self.charge_source_bytes(self.host.inputs[h.index].name.len())?;
                    let input = self.host.inputs[h.index].clone();
                    if let (ValueContext::Input, Some(id)) = (context, input.contract) {
                        json!({(input.name):self.schema_name(id,0)?})
                    } else {
                        json!(input.name)
                    }
                }
                "exit" => json!("exit"),
                _ => Value::Null,
            },
            LuaData::Table(t) => {
                if context != ValueContext::Cases
                    && (!t.entries.is_empty()
                        || matches!(
                            context,
                            ValueContext::Input | ValueContext::Each | ValueContext::List
                        ))
                {
                    if let Some(a) = t.as_array() {
                        return a
                            .into_iter()
                            .map(|v| self.value(v, context))
                            .collect::<Result<Vec<_>, _>>()
                            .map(Value::Array);
                    }
                }
                let mut map = json!({});
                for (key, v) in &t.entries {
                    let k = lua_key_as_case(key);
                    map[&k] = self.value(v, context.member(&k))?;
                }
                map
            }
        })
    }
    fn source(&self, index: usize) -> Result<String, LuaWorkflowError> {
        let (name, path) = match &self.host.sources[index] {
            SourceDraft::SpecialField(name, path) => (name.to_string(), Some(*path)),
            SourceDraft::Request => ("request".to_owned(), None),
            SourceDraft::Items => ("item".to_owned(), None),
            SourceDraft::ItemField(path) => ("item".to_owned(), Some(*path)),
            SourceDraft::Node {
                node,
                path,
                location,
            } => {
                let name = self.names.get(node).ok_or_else(|| {
                    build_error(
                        DiagnosticKind::LuaEvaluation.code(),
                        "invalid node handle",
                        Some(location.clone()),
                    )
                })?;
                return self.format_reference(name.clone(), Some(*path), Some(*node));
            }
            SourceDraft::Input {
                input,
                path,
                location,
            } => (
                self.host
                    .inputs
                    .get(*input)
                    .ok_or_else(|| {
                        build_error(
                            DiagnosticKind::Definition(DefinitionErrorKind::UnresolvedReference)
                                .code(),
                            "unresolved input reference",
                            Some(location.clone()),
                        )
                    })?
                    .name
                    .clone(),
                Some(*path),
            ),
        };
        self.format_reference(name, path, None)
    }

    fn format_reference(
        &self,
        mut name: String,
        path: Option<usize>,
        mut node: Option<usize>,
    ) -> Result<String, LuaWorkflowError> {
        let mut fields = path
            .map(|path| self.host.source_paths.fields(path))
            .into_iter()
            .flatten();
        while let Some(field) = fields.next() {
            name.push('.');
            if let Some(&(child, each)) = node
                .and_then(|id| self.children_by_label.get(&id))
                .and_then(|children| children.get(&field))
            {
                name.push_str(&self.names[&child]);
                node = Some(child);
                if each {
                    if let Some(index) = fields.next() {
                        name.push('.');
                        name.push_str(&index);
                    }
                }
            } else {
                node = None;
                name.push_str(&field);
            }
        }
        self.charge_source_bytes(name.len())?;
        Ok(name)
    }

    fn charge_source_bytes(&self, len: usize) -> Result<(), LuaWorkflowError> {
        let remaining = self.source_bytes.get().checked_sub(len).ok_or_else(|| {
            build_error(
                DiagnosticKind::LuaEvaluation.code(),
                "source expansion limit exceeded",
                None,
            )
        })?;
        self.source_bytes.set(remaining);
        Ok(())
    }

    fn register_schema(&mut self, index: usize, depth: usize) -> Result<usize, LuaWorkflowError> {
        if let Some(&pos) = self.schema_positions.get(&index) {
            return Ok(pos);
        }
        let schema = self.schema(index, depth)?;
        let pos = self.schemas.len();
        let name = if let Some(name) = self.host.schemas[index].name.clone() {
            name
        } else {
            let hash = self.anonymous.hasher().hash_one(&schema);
            let candidates = self.anonymous.entry(hash).or_default();
            if let Some(&existing) = candidates
                .iter()
                .find(|&&pos| self.schemas[pos].1 == schema)
            {
                self.schema_positions.insert(index, existing);
                return Ok(existing);
            }
            let mut name = format!("schema-{index}");
            while self.reserved.contains(&name) {
                name.push('_');
            }
            candidates.push(pos);
            name
        };
        self.schemas.push((name, schema));
        self.schema_positions.insert(index, pos);
        Ok(pos)
    }

    fn schema_name(&mut self, index: usize, depth: usize) -> Result<String, LuaWorkflowError> {
        let pos = self.register_schema(index, depth)?;
        Ok(self.schemas[pos].0.clone())
    }

    fn schema(&mut self, index: usize, depth: usize) -> Result<Value, LuaWorkflowError> {
        Self::count_expansion(&mut self.expanded, depth)?;
        let draft = self.host.schemas[index].clone();
        let mut result = json!({"type":draft.kind});
        for (key, v) in &draft.fields.entries {
            let k = lua_key_as_case(key);
            if k == "name" {
                continue;
            }
            if let ("properties", LuaData::Table(props)) = (k.as_str(), v) {
                let mut mapped = json!({});
                for (key, value) in &props.entries {
                    let property = if let Ok(id) = expect_handle(value, HANDLE_SCHEMA) {
                        if self.host.schemas[id].name.is_some() {
                            let pos = self.register_schema(id, depth + 1)?;
                            let schema = &self.schemas[pos].1;
                            Self::count_inline_schema(schema, &mut self.expanded, depth + 1)?;
                            schema.clone()
                        } else {
                            self.schema(id, depth + 1)?
                        }
                    } else {
                        self.value(value, ValueContext::Plain)?
                    };
                    mapped[lua_key_as_case(key)] = property;
                }
                result[k] = mapped;
            } else if let ("items", Ok(id)) = (k.as_str(), expect_handle(v, HANDLE_SCHEMA)) {
                result[k] = json!(self.schema_name(id, depth + 1)?);
            } else {
                result[&k] = self.value(
                    v,
                    if matches!(k.as_str(), "required" | "enum") {
                        ValueContext::List
                    } else {
                        ValueContext::Plain
                    },
                )?;
            }
        }
        if let Some(required) = result.get_mut("required").and_then(Value::as_array_mut) {
            required.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
        if result == json!({"type":"string"}) {
            return Ok(json!("string"));
        }
        Ok(result)
    }
    fn count_inline_schema(
        schema: &Value,
        expanded: &mut usize,
        depth: usize,
    ) -> Result<(), LuaWorkflowError> {
        Self::count_expansion(expanded, depth)?;
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for child in props.values() {
                Self::count_inline_schema(child, expanded, depth + 1)?;
            }
        }
        Ok(())
    }
    fn count_expansion(expanded: &mut usize, depth: usize) -> Result<(), LuaWorkflowError> {
        *expanded += 1;
        if *expanded > MAX_HOST_ARENA_ENTRIES
            || depth > crate::infrastructure::lua::evaluator::MAX_TABLE_DEPTH
        {
            return Err(build_error(
                DiagnosticKind::LuaEvaluation.code(),
                "schema expansion limit exceeded",
                None,
            ));
        }
        Ok(())
    }
}
struct Entries<T>(Vec<(String, T)>);
impl<T> Entries<T> {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
impl<T: serde::Serialize> serde::Serialize for Entries<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, node)| (key, node)))
    }
}

#[cfg(test)]
#[path = "document_test.rs"]
mod document_tests;
