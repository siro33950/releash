use super::super::span_map::{ancestors, child_path, index_path, YamlSpanMap};
use super::*;
use crate::usecase::workflow::diagnostic_dto::DiagnosticItem;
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
    inline: HashMap<usize, (usize, usize)>,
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
            inline: HashMap::new(),
            reserved,
            expanded: 0,
            source_bytes: source_bytes.into(),
        }
    }

    pub(super) fn build(mut self, index: usize) -> Result<LuaDocument, LuaWorkflowError> {
        let workflow = self
            .host
            .workflows
            .get(index)
            .cloned()
            .ok_or_else(|| build_error("WFS010", "invalid workflow handle", None))?;
        self.collect_nodes(workflow.main)?;
        let mut locations = BTreeMap::new();
        let mut nodes = Entries(Vec::new());
        let mut bodies = HashMap::new();
        let mut paths = HashMap::new();
        for &id in &self.order {
            let name = self.names[&id].clone();
            locations.insert(name.clone(), self.host.nodes[id].location.clone());
            let path = match self.inline.get(&id) {
                Some(&(owner, pos)) => {
                    let kind =
                        if matches!(self.host.nodes[owner].kind, NodeDraftKind::Sequence { .. }) {
                            "sequence"
                        } else {
                            "fanout"
                        };
                    index_path(&format!("{}.{kind}.children", paths[&owner]), pos)
                }
                None => child_path("nodes", &name),
            };
            paths.insert(id, path);
        }
        for id in std::mem::take(&mut self.order).into_iter().rev() {
            let body = self.node(id, self.host.nodes[id].clone(), &mut bodies)?;
            if let Some(key) = self.inline.get(&id) {
                bodies.insert(*key, body);
            } else {
                nodes.0.push((self.names[&id].clone(), body));
            }
        }
        nodes.0.reverse();
        let mut node_paths = BTreeMap::new();
        for (id, path) in paths {
            node_paths
                .entry(path)
                .and_modify(|name| *name = None)
                .or_insert_with(|| Some(self.names[&id].clone()));
        }
        self.schemas.sort_by(|a, b| a.0.cmp(&b.0));
        #[derive(serde::Serialize)]
        struct Document<'a> {
            name: &'a str,
            description: &'a str,
            #[serde(skip_serializing_if = "Entries::is_empty")]
            schemas: Entries<SchemaDef>,
            nodes: Entries<Value>,
        }
        let yaml = serde_saphyr::to_string(&Document {
            name: &workflow.name,
            description: &workflow.description,
            schemas: Entries(self.schemas),
            nodes,
        })
        .map_err(|e| build_error("WFS010", e.to_string(), None))?;
        Ok(LuaDocument {
            yaml,
            name: workflow.name,
            node_locations: locations,
            node_paths,
        })
    }

    fn collect_nodes(&mut self, main: usize) -> Result<(), LuaWorkflowError> {
        let mut seen = HashSet::from([main]);
        self.order.push(main);
        let mut targets: Vec<usize> = Vec::new();
        let mut sources = HashSet::new();
        let mut child_entries = 0;
        let mut cursor = 0;
        loop {
            if cursor == self.order.len() {
                let Some(target) = targets.pop() else {
                    break;
                };
                if !seen.insert(target) {
                    continue;
                }
                self.order.push(target);
            }
            let id = self.order[cursor];
            cursor += 1;
            let children = match &self.host.nodes[id].kind {
                NodeDraftKind::Sequence { children, .. }
                | NodeDraftKind::Fanout { children, .. } => children.clone(),
                _ => continue,
            };
            for (pos, child) in children.iter().enumerate() {
                let node = self.host.children[*child].node;
                if !seen.insert(node) {
                    continue;
                }
                if self.host.nodes[node].name.is_none() {
                    self.inline.insert(node, (id, pos));
                }
                self.order.push(node);
            }
            if let NodeDraftKind::Fanout {
                items: Some(FanoutItemsDraft::Source(source)),
                ..
            } = self.host.nodes[id].kind
            {
                if let SourceDraft::Node { node, .. } = self.host.sources[source] {
                    sources.insert(node);
                    targets.push(node);
                }
            }

            if let NodeDraftKind::Sequence {
                entry: Some(entry), ..
            } = self.host.nodes[id].kind
            {
                targets.push(entry)
            }
            for child in children {
                let child = &self.host.children[child];
                let mut count = |entries: usize| {
                    child_entries += entries;
                    if child_entries > MAX_HOST_ARENA_ENTRIES {
                        return Err(build_error(
                            "WFS010",
                            "child expansion limit exceeded",
                            Some(child.location.clone()),
                        ));
                    }
                    Ok(())
                };
                count(1 + child.inputs.len())?;
                for (_, source) in &child.inputs {
                    if let SourceDraft::Node { node, .. } = self.host.sources[*source] {
                        sources.insert(node);
                        targets.push(node);
                    }
                }
                for rule in child.rules.iter().flatten() {
                    count(1)?;
                    match &self.host.rules[*rule] {
                        RuleDraft::Next(n) => targets.push(*n),
                        RuleDraft::When {
                            predicate_size,
                            on_true,
                            next,
                            ..
                        } => {
                            count(*predicate_size)?;
                            targets.extend([on_true, next]);
                        }
                        RuleDraft::Switch { cases, next, .. } => {
                            count(cases.len())?;
                            targets.extend(cases.values());
                            targets.extend(next)
                        }
                        RuleDraft::LoopGuard { on_exhausted, .. } => targets.push(*on_exhausted),
                    }
                }
            }
        }
        let mut namespace = NodeNamespace::default();
        let mut depths = HashMap::new();
        self.names.insert(main, namespace.register_distinct("main"));
        for &id in self.order.iter().skip(1) {
            let draft = &self.host.nodes[id];
            if sources.contains(&id) {
                self.inline.remove(&id);
            }
            let name = if let Some(&(owner, pos)) = self.inline.get(&id) {
                let depth = depths.get(&owner).copied().unwrap_or(0) + 1;
                if depth > crate::infrastructure::lua::evaluator::MAX_TABLE_DEPTH {
                    return Err(build_error(
                        "WFS010",
                        "node nesting limit exceeded",
                        Some(draft.location.clone()),
                    ));
                }
                depths.insert(id, depth);
                namespace
                    .register_synthesized(&self.names[&owner], pos)
                    .unwrap_or_else(|error| {
                        use crate::domain::workflow::value_objects::NodeNamespaceError;
                        let (NodeNamespaceError::Duplicate(name)
                        | NodeNamespaceError::Reserved(name)) = error;
                        namespace.register_distinct(name)
                    })
            } else {
                namespace.register_distinct(draft.name.as_deref().unwrap_or("node"))
            };
            self.names.insert(id, name);
        }
        Ok(())
    }

    fn node(
        &mut self,
        owner: usize,
        draft: NodeDraft,
        bodies: &mut HashMap<(usize, usize), Value>,
    ) -> Result<Value, LuaWorkflowError> {
        let mut result = match draft.kind {
            NodeDraftKind::Command { command, env } => {
                let mut v = json!({"command":command});
                for (key, source) in env {
                    v["env"][key] = self.source(source)?.into();
                }
                v
            }
            NodeDraftKind::Session {
                provider,
                model,
                permission,
                lifetime,
                facets,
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
                if !facets.is_empty() {
                    session["facets"] = json!(facets);
                }
                json!({"session":session})
            }
            NodeDraftKind::Fanout { children, items } => {
                let mut spec = json!({});
                spec["children"] = self.children(owner, children, bodies)?;
                if let Some(items) = items {
                    spec["items"] = match items {
                        FanoutItemsDraft::Literal(v) => Value::Array(v),
                        FanoutItemsDraft::Source(id) => self.source(id)?.into(),
                    };
                }
                Value::Object([("fanout".to_owned(), spec)].into_iter().collect())
            }
            NodeDraftKind::Sequence { children, entry } => {
                let mut spec = json!({});
                spec["children"] = self.children(owner, children, bodies)?;
                if let Some(id) = entry {
                    spec["entry"] = json!(self.names[&id]);
                }
                Value::Object([("sequence".to_owned(), spec)].into_iter().collect())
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
        if !draft.completion.is_empty() {
            result["completion"] = json!(draft.completion);
        }
        if let Some(mode) = draft.worktree {
            result["worktree"] = json!(mode);
        }
        Ok(result)
    }

    fn source(&self, index: usize) -> Result<String, LuaWorkflowError> {
        let (mut name, path) = match &self.host.sources[index] {
            SourceDraft::Request => ("request".to_owned(), None),
            SourceDraft::Items => ("items".to_owned(), None),
            SourceDraft::Node { node, path, .. } => (self.names[node].clone(), Some(*path)),
            SourceDraft::Input { input, path, .. } => {
                (self.host.inputs[*input].name.clone(), Some(*path))
            }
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
        let remaining = self
            .source_bytes
            .get()
            .checked_sub(len)
            .ok_or_else(|| build_error("WFS010", "source expansion limit exceeded", None))?;
        self.source_bytes.set(remaining);
        Ok(())
    }

    fn children(
        &self,
        owner: usize,
        ids: Vec<usize>,
        bodies: &mut HashMap<(usize, usize), Value>,
    ) -> Result<Value, LuaWorkflowError> {
        ids.into_iter()
            .enumerate()
            .map(|(pos, id)| {
                let child = &self.host.children[id];
                let name = &self.names[&child.node];
                let inline = bodies.remove(&(owner, pos));
                let is_inline = inline.is_some();
                let mut body = inline.unwrap_or_else(|| json!({}));
                for (key, source) in &child.inputs {
                    body["inputs"][key] = self.source(*source)?.into();
                }
                if let Some(rules) = &child.rules {
                    body["rules"] = Value::Array(
                        rules
                            .iter()
                            .map(|rule| self.rule(&self.host.rules[*rule], child))
                            .collect::<Result<_, _>>()?,
                    );
                }
                Ok(if is_inline {
                    body
                } else if body == json!({}) {
                    json!(name)
                } else {
                    json!({(name):body})
                })
            })
            .collect::<Result<_, _>>()
            .map(Value::Array)
    }

    fn rule(&self, rule: &RuleDraft, child: &ChildDraft) -> Result<Value, LuaWorkflowError> {
        let names = &self.names;
        Ok(match rule {
            RuleDraft::Next(n) => json!({"next":names[n]}),
            RuleDraft::When {
                on, on_true, next, ..
            } => {
                let predicate = self.build_rule_predicate(on, child.node, &child.location)?;
                json!({"when": {"on":predicate,"then":names[on_true]}, "next": names[next]})
            }
            RuleDraft::Switch { on, cases, next } => {
                let field = self.rule_field(*on, child.node, &child.location)?;
                let cases = cases
                    .iter()
                    .map(|(key, id)| (key, &names[id]))
                    .collect::<BTreeMap<_, _>>();
                let mut v = json!({"switch":{"on":field,"cases":cases}});
                if let Some(n) = next {
                    v["next"] = json!(names[n]);
                }
                v
            }
            RuleDraft::LoopGuard {
                max_iterations,
                on_exhausted,
            } => {
                json!({"loop_guard":{"max_iterations":max_iterations,"on_exhausted":names[on_exhausted]}})
            }
        })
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
                "WFS010",
                "schema expansion limit exceeded",
                None,
            ));
        }
        Ok(())
    }

    fn build_rule_predicate(
        &self,
        predicate: &Predicate<usize>,
        child_node: usize,
        location: &LuaSourceLocation,
    ) -> Result<Predicate<String>, LuaWorkflowError> {
        match predicate {
            Predicate::Ref(source) => self
                .rule_field(*source, child_node, location)
                .map(Predicate::Ref),
            Predicate::And(elements) => elements
                .iter()
                .map(|element| self.build_rule_predicate(element, child_node, location))
                .collect::<Result<_, _>>()
                .map(Predicate::And),
            Predicate::Or(elements) => elements
                .iter()
                .map(|element| self.build_rule_predicate(element, child_node, location))
                .collect::<Result<_, _>>()
                .map(Predicate::Or),
        }
    }

    fn rule_field(
        &self,
        source: usize,
        child_node: usize,
        location: &LuaSourceLocation,
    ) -> Result<String, LuaWorkflowError> {
        match self.host.sources.get(source) {
            Some(SourceDraft::Node { node, path, .. })
                if *node == child_node && !self.host.source_paths.is_root(*path) =>
            {
                let field = self.host.source_paths.fields(*path).join(".");
                self.charge_source_bytes(field.len())?;
                Ok(field)
            }
            invalid => Err(build_error(
                "WFS002",
                RULE_FIELD_ERROR,
                Some(
                    match invalid {
                        Some(
                            SourceDraft::Input { location, .. }
                            | SourceDraft::Node { location, .. },
                        ) => location,
                        _ => location,
                    }
                    .clone(),
                ),
            )),
        }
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
