use crate::domain::workflow::entities::workflow_execution::*;
#[cfg(test)]
pub fn execution_from_definition(
    source: crate::domain::workflow::WorkflowDefinitionContent,
) -> ExecutionTree {
    let mut ids = definition_id_source();
    let definition = source.load(&mut ids).unwrap();
    ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
        "execution".into(),
        definition,
    ))
}
pub fn id_source() -> impl FnMut() -> NodeExecutionId {
    let mut counter = 0;
    move || {
        counter += 1;
        NodeExecutionId::new(format!("node-{counter}")).unwrap()
    }
}
#[cfg(test)]
pub fn definition_id_source() -> impl FnMut() -> NodeDefinitionId {
    new_definition_id
}

#[cfg(test)]
pub fn new_definition_id() -> NodeDefinitionId {
    NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
}
pub fn started_names(facts: &[PendingNodeFact]) -> Vec<String> {
    facts
        .iter()
        .filter(|record| matches!(record.fact, NodeFact::Started(_)))
        .map(|record| record.meta.node_name.clone())
        .collect()
}
pub fn execution_id_of(execution: &ExecutionTree, node_name: &str) -> NodeExecutionId {
    execution
        .node_executions()
        .iter()
        .find(|node| node.node_name == node_name)
        .unwrap_or_else(|| panic!("node execution '{node_name}' must exist"))
        .id
        .clone()
}

#[cfg(test)]
impl ExecutionTree {
    pub(crate) fn start_seeded(
        &mut self,
        count: usize,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
    ) -> AppliedAdvance {
        let started = self
            .start_root(new_id, &mut new_definition_id, 1.0)
            .unwrap();
        let ExecutionAdvanceDecision::StartNodes(nodes) = started.decision else {
            panic!("expected seed")
        };
        assert_eq!(nodes[0].node_name(), "seed");
        let id = nodes[0].node_execution_id();
        self.record_pending_result(
            id,
            None,
            Some(definition_fixture::values(count)),
            None,
            None,
            1.1,
        );
        self.complete_test_leaf(id, new_id, 1.2).unwrap()
    }
    pub(crate) fn complete_test_leaf(
        &mut self,
        id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        timestamp: f64,
    ) -> Result<AppliedAdvance, crate::domain::workflow::WorkflowError> {
        let mut facts = Vec::new();
        let mut starts = Vec::new();
        self.apply_leaf_completion(
            id,
            &mut AdvanceEffects::Live {
                new_id,
                new_definition_id: &mut new_definition_id,
                facts: &mut facts,
                starts: &mut starts,
            },
            timestamp,
        )?;
        let decision = if starts.is_empty() {
            ExecutionAdvanceDecision::Persist
        } else {
            ExecutionAdvanceDecision::StartNodes(starts)
        };
        Ok(AppliedAdvance { decision, facts })
    }
}

#[cfg(test)]
pub(crate) mod definition_fixture {
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workflow::*;

    pub(crate) fn placed(
        mut source: WorkflowDefinitionContent,
        approval: bool,
        isolated: bool,
    ) -> WorkflowDefinitionContent {
        let child = SequenceChild {
            name: source.entry.clone(),
            approval,
            isolated,
            next: Next::To(Target::Exit),
            inputs: vec![],
            lifetime: None,
            loop_guard: None,
        };
        source.nodes.insert(0, sequence("outer", vec![child]));
        source.entry = "outer".into();
        source
    }
    pub(crate) fn isolated_seeded(
        source: WorkflowDefinitionContent,
        approval: bool,
    ) -> WorkflowDefinitionContent {
        let mut source = seeded(source);
        let NodeKind::Sequence(seq) = &mut source.nodes[0].kind else {
            unreachable!()
        };
        seq.children[1].isolated = true;
        seq.children[1].approval = approval;
        source
    }
    pub(crate) fn seeded_sequence(child: &str) -> NodeDefinition {
        sequence(
            "main",
            vec![
                SequenceChild {
                    approval: false,
                    isolated: false,
                    name: "seed".into(),
                    inputs: vec![],
                    next: Next::To(Target::Node(child.into())),
                    lifetime: None,
                    loop_guard: None,
                },
                SequenceChild {
                    approval: false,
                    isolated: false,
                    name: child.into(),
                    inputs: vec![("list".into(), ValueRef::new("seed.values"))],
                    next: Next::To(Target::Exit),
                    lifetime: None,
                    loop_guard: None,
                },
            ],
        )
    }
    pub(crate) fn seeded(mut source: WorkflowDefinitionContent) -> WorkflowDefinitionContent {
        let fan = source.nodes.iter_mut().find(|n| n.name == "main").unwrap();
        fan.name = "dispatch".into();
        fan.input.push(InputParam {
            name: "list".into(),
            contract: None,
        });
        source.nodes.insert(0, seeded_sequence("dispatch"));
        source.nodes.push(command("seed", "true"));
        source
    }
    pub(crate) fn values(count: usize) -> WorkflowValue {
        WorkflowValue::Object(
            [(
                "values".into(),
                WorkflowValue::List(
                    (0..count)
                        .map(|i| WorkflowValue::String(i.to_string()))
                        .collect(),
                ),
            )]
            .into(),
        )
    }
    pub(crate) fn workflow(name: &str, nodes: Vec<NodeDefinition>) -> WorkflowDefinitionContent {
        WorkflowDefinitionContent {
            name: name.into(),
            description: "test".into(),
            nodes,
            ..Default::default()
        }
    }
    pub(crate) fn with_artifact(mut node: NodeDefinition, name: &str) -> NodeDefinition {
        match &mut node.kind {
            NodeKind::Session { artifact, .. } | NodeKind::Command { artifact, .. } => {
                *artifact = Some(name.into())
            }
            _ => panic!("expected leaf"),
        }
        node
    }
    pub(crate) fn codex_session(name: &str) -> NodeDefinition {
        session(name, ProviderKind::Codex)
    }
    pub(crate) fn session(name: &str, provider: ProviderKind) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Session {
                spec: SessionSpec {
                    provider,
                    ..Default::default()
                },
                artifact: None,
            },
            ..Default::default()
        }
    }
    pub(crate) fn command(name: &str, command: &str) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Command {
                spec: CommandSpec {
                    run: command.into(),
                    env: Default::default(),
                },
                artifact: None,
            },
            ..Default::default()
        }
    }
    pub(crate) fn sequence(name: &str, children: Vec<SequenceChild>) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Sequence(SequenceSpec { children }),
            ..Default::default()
        }
    }
    pub(crate) fn fanout(name: &str, children: Vec<FanoutChild>) -> NodeDefinition {
        NodeDefinition {
            name: name.into(),
            kind: NodeKind::Fanout(FanoutSpec { children }),
            ..Default::default()
        }
    }
}

pub fn node_session_launch(
    spec: &crate::domain::workflow::SessionSpec,
    workspace: &str,
    path: &str,
    tree: &str,
    node: &str,
    instruction: &str,
) -> crate::domain::workflow::NodeSessionLaunch {
    node_session_launch_with_system(spec, workspace, path, tree, node, None, instruction)
}

pub fn node_session_launch_with_system(
    spec: &crate::domain::workflow::SessionSpec,
    workspace: &str,
    path: &str,
    tree: &str,
    node: &str,
    system: Option<String>,
    instruction: &str,
) -> crate::domain::workflow::NodeSessionLaunch {
    crate::domain::workflow::NodeSessionLaunch::new(
        spec,
        workspace,
        path,
        crate::domain::workflow::ExecutionTreeId::new(tree).unwrap(),
        &NodeExecutionId::new(node.to_owned()).unwrap(),
        system,
        instruction.to_owned(),
    )
}

pub fn prepared_session(
    launch: &crate::domain::workflow::NodeSessionLaunch,
    id: String,
) -> crate::domain::workflow::PreparedNodeSession {
    crate::domain::workflow::PreparedNodeSession::new(
        launch.execution_tree_id().clone(),
        launch.node_execution_id().clone(),
        id,
    )
}

pub fn continuation(
    session_id: &str,
    node_execution_id: &str,
    instruction: &str,
) -> SessionContinuation {
    SessionContinuation {
        session_id: session_id.to_owned(),
        node_execution_id: NodeExecutionId::new(node_execution_id.into()).unwrap(),
        instruction: instruction.to_owned(),
    }
}

pub fn instruction_for(tree: &ExecutionTree) -> StartedPrompts<'_> {
    let contents = tree
        .workflow_definition()
        .unwrap()
        .referenced_prompts()
        .into_iter()
        .map(|path| (path, "test".into()))
        .collect();
    tree.started_prompts(contents).unwrap()
}

pub fn prepared_for_node(
    tree: &ExecutionTree,
    node: &NodeExecutionId,
    id: String,
) -> crate::domain::workflow::PreparedNodeSession {
    crate::domain::workflow::PreparedNodeSession::new(
        crate::domain::workflow::ExecutionTreeId::new(&tree.id).unwrap(),
        node.clone(),
        id,
    )
}

#[cfg(test)]
pub(crate) fn startup_leaf(id: NodeExecutionId, kind: LeafKind) -> NodeStart {
    NodeStart::Leaf(LeafStart {
        node_execution_id: id,
        node_name: "work".into(),
        kind,
        bindings: Vec::new(),
    })
}
