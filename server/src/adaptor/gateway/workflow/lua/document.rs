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
    schemas: Vec<(String, SchemaDef)>,
    schema_positions: HashMap<usize, usize>,
    anonymous: HashMap<u64, Vec<usize>>,
    reserved: HashSet<String>,
    expanded: usize,
    source_bytes: std::cell::Cell<usize>,
}

impl WorkflowGraphBuilder {
    pub(super) fn new(host: WorkflowLuaHost, source_bytes: usize) -> Self {
        let reserved = host.schemas.iter().filter_map(|s| s.name.clone()).collect();
        Self {
            host,
            names: HashMap::new(),
            order: Vec::new(),
            schemas: Vec::new(),
            schema_positions: HashMap::new(),
            anonymous: HashMap::new(),
            reserved,
            expanded: 0,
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
        struct Document<'a> {
            description: &'a str,
            #[serde(skip_serializing_if = "Entries::is_empty")]
            schemas: Entries<SchemaDef>,
            nodes: Entries<Value>,
        }
        let yaml = serde_saphyr::to_string(&Document {
            description: &workflow.description,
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

    fn collect_nodes(&mut self, main: usize) -> Result<(), LuaWorkflowError> {
        let mut namespace = crate::domain::workflow::value_objects::NodeNamespace::default();
        self.names.insert(main, namespace.register_distinct("main"));
        self.order.push(main);
        let mut depths = vec![0usize];
        let mut cursor = 0;
        let mut count = 0;
        while cursor < self.order.len() {
            let id = self.order[cursor];
            let depth = depths[cursor];
            cursor += 1;
            let children = match &self.host.nodes[id].kind {
                NodeDraftKind::Fanout { children } | NodeDraftKind::Sequence { children } => {
                    children
                }
                _ => continue,
            };
            for index in children {
                let child = &self.host.children[*index];
                let choices = child
                    .next
                    .as_ref()
                    .and_then(|v| match v {
                        LuaData::Table(t) => optional_table(t, "cases"),
                        _ => None,
                    })
                    .map_or(0, |t| t.entries.len());
                count += 1 + child.inputs.len() + choices;
                if count > MAX_HOST_ARENA_ENTRIES {
                    return Err(build_error(
                        DiagnosticKind::LuaEvaluation.code(),
                        "child expansion limit exceeded",
                        Some(child.location.clone()),
                    ));
                }
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    self.names.entry(child.node)
                {
                    entry.insert(
                        namespace.register_distinct(
                            self.host.nodes[child.node]
                                .name
                                .as_deref()
                                .unwrap_or("node"),
                        ),
                    );
                    if depth >= crate::infrastructure::lua::evaluator::MAX_TABLE_DEPTH {
                        return Err(build_error(
                            DiagnosticKind::LuaEvaluation.code(),
                            "node nesting limit exceeded",
                            Some(child.location.clone()),
                        ));
                    }
                    depths.push(depth + 1);
                    self.order.push(child.node);
                }
            }
        }
        Ok(())
    }
    fn node(&mut self, draft: NodeDraft) -> Result<Value, LuaWorkflowError> {
        let mut result = match draft.kind {
            NodeDraftKind::Command { command, env } => {
                let mut v = json!({"command":{"run":command}});
                for (key, source) in env {
                    v["command"]["env"][key] = self.source(source)?.into();
                }
                v
            }
            NodeDraftKind::Session {
                provider,
                model,
                permission,
                lifetime,
                prompts,
            } => {
                let mut session = json!({"provider":provider});
                if let Some(model) = model {
                    session["model"] = model.into();
                }
                if let Some(permission) = permission {
                    session["permission"] = json!(permission);
                }
                if lifetime != Default::default() {
                    session["lifetime"] = json!(lifetime.as_str());
                }
                if !prompts.is_empty() {
                    session["prompts"] = json!(prompts);
                }
                json!({"session":session})
            }
            NodeDraftKind::Fanout { children } => {
                json!({"fanout":{"children":self.children(children, "fanout")?}})
            }
            NodeDraftKind::Sequence { children } => {
                json!({"sequence":{"children":self.children(children, "sequence")?}})
            }
        };
        if let Some(id) = draft.artifact {
            result["artifact"] = self.schema_name(id, 0)?.into();
        }
        if !draft.input.is_empty() {
            let mut params = Vec::new();
            for id in draft.input {
                let input = self.host.inputs[id].clone();
                params.push(match input.contract {
                    Some(schema) => json!({(input.name):self.schema_name(schema,0)?}),
                    None => input.name.into(),
                });
            }
            result["input"] = Value::Array(params);
        }
        if draft.approval {
            result["approval"] = true.into();
        }
        if draft.isolated {
            result["isolated"] = true.into();
        }
        Ok(result)
    }

    fn source(&self, index: usize) -> Result<String, LuaWorkflowError> {
        let (mut name, path) = match &self.host.sources[index] {
            SourceDraft::Request => ("request".to_owned(), None),
            SourceDraft::Items => ("item".to_owned(), None),
            SourceDraft::ItemField(path) => ("item".to_owned(), Some(*path)),
            SourceDraft::Node {
                node,
                path,
                location,
            } => (
                self.names.get(node).cloned().ok_or_else(|| {
                    build_error(
                        DiagnosticKind::Definition(DefinitionErrorKind::UnresolvedReference).code(),
                        "unresolved node reference",
                        Some(location.clone()),
                    )
                })?,
                Some(*path),
            ),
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
        for field in path
            .map(|path| self.host.source_paths.fields(path))
            .into_iter()
            .flatten()
        {
            name.push('.');
            name.push_str(&field);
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

    fn children(&self, ids: Vec<usize>, kind: &str) -> Result<Vec<Value>, LuaWorkflowError> {
        ids.into_iter()
            .enumerate()
            .map(|(index, id)| {
                let child = &self.host.children[id];
                super::super::schema::check_child_fields(
                    kind,
                    [
                        ("each", child.each.is_some()),
                        ("next", child.next.is_some()),
                        ("loop_guard", child.guard.is_some()),
                    ]
                    .into_iter()
                    .filter_map(|(key, present)| present.then_some(key)),
                )
                .map_err(|(error, message)| {
                    build_error(error.code(), message, Some(child.location.clone()))
                })?;
                let name = &self.names[&child.node];
                let mut body = json!({});
                for (key, source) in &child.inputs {
                    body["inputs"][key] = self.source(*source)?.into();
                }
                if let Some(each) = child.each {
                    let source = self.source(each)?;
                    if !matches!(self.host.sources[each], SourceDraft::Input { .. }) {
                        return Err(build_error(
                            DiagnosticKind::Definition(DefinitionErrorKind::UnresolvedReference)
                                .code(),
                            format!("unresolved reference '{source}'"),
                            Some(child.location.clone()),
                        ));
                    }
                    body["each"] = source.into();
                }
                if let Some(next) = &child.next {
                    body["next"] = self.next(next, &child.location)?;
                }
                if let Some(guard) = &child.guard {
                    body["loop_guard"] =
                        self.loop_guard(guard, &child.location)
                            .map_err(|mut error| {
                                error.field = Some(format!("{kind}.children[{index}]"));
                                error
                            })?;
                }
                Ok(json!({(name):body}))
            })
            .collect()
    }
    fn check_fields(
        table: &LuaTableData,
        kind: &str,
        location: &LuaSourceLocation,
    ) -> Result<(), LuaWorkflowError> {
        let keys = table
            .entries
            .keys()
            .map(lua_key_as_case)
            .collect::<Vec<_>>();
        if let Some((error, message)) =
            super::super::schema::block_field_error(kind, keys.iter().map(String::as_str))
        {
            return Err(build_error(
                DiagnosticKind::Definition(error).code(),
                message,
                Some(location.clone()),
            ));
        }
        Ok(())
    }

    fn next(
        &self,
        value: &LuaData,
        location: &LuaSourceLocation,
    ) -> Result<Value, LuaWorkflowError> {
        let LuaData::Table(table) = value else {
            return self.edge(value, "next", location);
        };
        Self::check_fields(table, "next", location)?;
        let mut result = json!({});
        for (key, value) in &table.entries {
            let field = lua_key_as_case(key);
            result[&field] = self.edge(value, &field, location)?;
        }
        Ok(result)
    }

    fn loop_guard(
        &self,
        value: &LuaData,
        location: &LuaSourceLocation,
    ) -> Result<Value, LuaWorkflowError> {
        let invalid = |field: &str| {
            build_error(
                DiagnosticKind::Definition(DefinitionErrorKind::InvalidValue).code(),
                format!("invalid value for '{field}'"),
                Some(location.clone()),
            )
        };
        let LuaData::Table(table) = value else {
            return Err(invalid("loop_guard"));
        };
        Self::check_fields(table, "loop_guard", location)?;
        let Some(LuaData::Integer(n)) = table.get_string("max_iterations") else {
            return Err(invalid("max_iterations"));
        };
        let limit = super::super::schema::max_iterations(&json!(n))
            .ok_or_else(|| invalid("max_iterations"))?;
        let target = table
            .get_string("on_exhausted")
            .expect("check_fields verified the required on_exhausted field");
        Ok(
            json!({"max_iterations":limit, "on_exhausted":self.edge(target,"on_exhausted",location)?}),
        )
    }

    fn edge(
        &self,
        v: &LuaData,
        field: &str,
        location: &LuaSourceLocation,
    ) -> Result<Value, LuaWorkflowError> {
        let invalid = || {
            build_error(
                DiagnosticKind::Definition(DefinitionErrorKind::InvalidValue).code(),
                format!("invalid value for '{field}'"),
                Some(location.clone()),
            )
        };
        if matches!(field, "check" | "match") {
            if let LuaData::Handle(h) = v {
                let source = match h.kind.as_str() {
                    HANDLE_INPUT => return Ok(self.host.inputs[h.index].name.clone().into()),
                    HANDLE_SOURCE
                        if matches!(self.host.sources[h.index], SourceDraft::Node { .. }) =>
                    {
                        return Ok(self.source(h.index)?.into())
                    }
                    HANDLE_SOURCE => self.source(h.index)?,
                    _ => return Err(invalid()),
                };
                return Err(build_error(
                    DiagnosticKind::Definition(DefinitionErrorKind::UnresolvedReference).code(),
                    format!("unresolved reference '{source}'"),
                    Some(location.clone()),
                ));
            }
        }
        match v {
            LuaData::Handle(h) if h.kind == "exit" => Ok(json!("exit")),
            LuaData::Handle(h) if h.kind == HANDLE_NODE => {
                self.names.get(&h.index).map(|n| json!(n)).ok_or_else(|| {
                    build_error(
                        DiagnosticKind::Definition(DefinitionErrorKind::UnresolvedReference).code(),
                        "unresolved node reference",
                        Some(location.clone()),
                    )
                })
            }
            LuaData::Table(table) if field == "cases" => {
                let mut result = json!({});
                for (key, value) in &table.entries {
                    result[lua_key_as_case(key)] = self.edge(value, "target", location)?;
                }
                Ok(result)
            }
            _ => Err(invalid()),
        }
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

    fn schema(&mut self, index: usize, depth: usize) -> Result<SchemaDef, LuaWorkflowError> {
        Self::count_expansion(&mut self.expanded, depth)?;
        Ok(match self.host.schemas[index].kind.clone() {
            SchemaDraftKind::Object {
                properties,
                required,
            } => {
                let mut mapped = BTreeMap::new();
                for (key, id) in properties {
                    let value = if self.host.schemas[id].name.is_some() {
                        let pos = self.register_schema(id, depth + 1)?;
                        let schema = &self.schemas[pos].1;
                        Self::count_inline_schema(schema, &mut self.expanded, depth + 1)?;
                        schema.clone()
                    } else {
                        self.schema(id, depth + 1)?
                    };
                    mapped.insert(key, value);
                }
                SchemaDef::Object {
                    properties: mapped,
                    required,
                }
            }
            SchemaDraftKind::Array { items } => SchemaDef::Array {
                items: self.schema_name(items, depth + 1)?,
            },
            SchemaDraftKind::String { values } => SchemaDef::String { r#enum: values },
            SchemaDraftKind::Boolean => SchemaDef::Boolean,
            SchemaDraftKind::Number => SchemaDef::Number,
            SchemaDraftKind::Integer => SchemaDef::Integer,
        })
    }

    fn count_inline_schema(
        schema: &SchemaDef,
        expanded: &mut usize,
        depth: usize,
    ) -> Result<(), LuaWorkflowError> {
        Self::count_expansion(expanded, depth)?;
        if let SchemaDef::Object { properties, .. } = schema {
            for child in properties.values() {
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
