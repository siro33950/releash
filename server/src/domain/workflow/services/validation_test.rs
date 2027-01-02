use super::*;
use crate::domain::workflow::{
    CommandSpec, FanoutChild, FanoutSpec, InputParam, LoopGuard, SequenceChild, Target,
};

fn workflow(kind: NodeKind) -> WorkflowDefinitionContent {
    WorkflowDefinitionContent {
        name: "test".into(),
        entry: "main".into(),
        nodes: vec![
            NodeDefinition {
                name: "main".into(),
                kind,
                ..Default::default()
            },
            NodeDefinition {
                name: "step".into(),
                kind: NodeKind::Command {
                    spec: CommandSpec {
                        run: "echo".into(),
                        env: Default::default(),
                    },
                    artifact: None,
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}
fn sequence(next: Next) -> WorkflowDefinitionContent {
    workflow(NodeKind::Sequence(SequenceSpec {
        children: vec![SequenceChild {
            approval: false,
            isolated: false,
            name: "step".into(),
            inputs: vec![],
            next,
            lifetime: None,
            loop_guard: None,
        }],
    }))
}
fn parameter(name: &str, contract: Option<&str>) -> InputParam {
    InputParam {
        name: name.into(),
        contract: contract.map(String::from),
    }
}

#[test]
fn test_定義検査_前提が崩れたら一件だけを返す() {
    // Given
    let mut wf = sequence(Next::To(Target::Exit));
    assert!(validate_all(&wf).is_empty());
    wf.nodes.push(wf.nodes[1].clone());
    // When / Then
    for expected in [DuplicateName, MissingField, InvalidValue, InvalidIdentifier] {
        let errors = validate_all(&wf);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].kind, expected);
        match expected {
            DuplicateName => wf.nodes.remove(0).name.clear(),
            MissingField => wf.nodes.clear(),
            _ => wf.name.clear(),
        }
    }
}

#[test]
fn test_配線_配列の要素と契約を照合し単一の入力にも明示配線を求める() {
    // Given
    let mut wf = workflow(NodeKind::Fanout(FanoutSpec {
        children: vec![FanoutChild {
            approval: false,
            isolated: false,
            name: "step".into(),
            each: Some(ValueRef::new("jobs")),
            inputs: vec![],
        }],
    }));
    wf.schemas = [
        (
            "jobs".into(),
            SchemaDef::Array {
                items: "flag".into(),
            },
        ),
        ("flag".into(), SchemaDef::Boolean),
        ("text".into(), SchemaDef::String { r#enum: None }),
    ]
    .into();
    wf.nodes[0].input.push(parameter("jobs", Some("jobs")));
    wf.nodes[1].input.push(parameter("task", Some("flag")));
    // When / Then
    assert_eq!(validate_all(&wf)[0].kind, UnwiredInput);
    let NodeKind::Fanout(fan) = &mut wf.nodes[0].kind else {
        unreachable!()
    };
    fan.children[0]
        .inputs
        .push(("task".into(), ValueRef::new("item")));
    assert!(validate_all(&wf).is_empty());
    wf.nodes[1].input[0].contract = Some("text".into());
    assert_eq!(validate_all(&wf)[0].kind, UnresolvedReference);
    wf.nodes[0].input[0].contract = Some("flag".into());
    assert_eq!(
        validate_all(&wf)[0].field.as_deref(),
        Some("children.step.each")
    );
}

#[test]
fn test_配線_親の入力と兄弟とrequestを区別し範囲外の参照を拒む() {
    // Given
    for (source, expected) in [
        ("request", None),
        ("arg.a.b", None),
        ("step.ok", None),
        ("step.bad", Some(UnresolvedReference)),
        ("item", Some(UnresolvedReference)),
        ("request.field", Some(UnresolvedReference)),
        ("step..ok", Some(InvalidIdentifier)),
        ("absent", Some(UnresolvedReference)),
    ] {
        let mut wf = sequence(Next::To(Target::Node("consume".into())));
        wf.nodes[0].input.push(parameter("arg", None));
        wf.nodes.push(NodeDefinition {
            name: "consume".into(),
            input: vec![parameter("task", None)],
            ..wf.nodes[1].clone()
        });
        let NodeKind::Sequence(seq) = &mut wf.nodes[0].kind else {
            unreachable!()
        };
        seq.children.push(SequenceChild {
            approval: false,
            isolated: false,
            name: "consume".into(),
            inputs: vec![("task".into(), ValueRef::new(source))],
            next: Next::To(Target::Exit),
            lifetime: None,
            loop_guard: None,
        });
        // When
        let errors = validate_all(&wf);
        // Then
        assert_eq!(errors.first().map(|e| e.kind), expected, "{source}");
    }
}

#[test]
fn test_遷移_条件の型と遷移先とループの上限を確かめる() {
    // Given
    for (field, expected) in [
        ("step.ok", None),
        ("step.stdout", Some(UnresolvedReference)),
        ("missing.ok", Some(UnresolvedReference)),
    ] {
        let mut wf = sequence(Next::Check {
            check: ValueRef::new(field),
            pass: Target::Node("step".into()),
            fail: Target::Exit,
        });
        // When / Then
        assert_eq!(validate_all(&wf).first().map(|e| e.kind), expected);
        let NodeKind::Sequence(seq) = &mut wf.nodes[0].kind else {
            unreachable!()
        };
        seq.children[0].loop_guard = Some(LoopGuard {
            max_iterations: 1.try_into().unwrap(),
            on_exhausted: Target::Exit,
        });
        assert_eq!(validate_all(&wf).first().map(|e| e.kind), expected);
    }
    let wf = sequence(Next::To(Target::Node("missing".into())));
    assert_eq!(validate_all(&wf)[0].kind, UnresolvedReference);
}

#[test]
fn test_包含_子の重複と自己参照と到達不能を区別する() {
    // Given
    for (name, kind) in [
        ("step", DuplicateName),
        ("main", UnresolvedReference),
        ("absent", UnresolvedReference),
    ] {
        let wf = workflow(NodeKind::Fanout(FanoutSpec {
            children: vec![FanoutChild::reference("step"), FanoutChild::reference(name)],
        }));
        // When / Then
        assert_eq!(validate_all(&wf)[0].kind, kind);
    }
}

#[test]
fn test_上限_子と定義の最大数を超えると拒否する() {
    // Given
    let wf = workflow(NodeKind::Fanout(FanoutSpec {
        children: vec![FanoutChild::reference("step"); MAX_FANOUT_CHILDREN + 1],
    }));
    // When / Then
    assert_eq!(validate_all(&wf)[0].kind, InvalidValue);
    let mut wf = sequence(Next::To(Target::Exit));
    wf.nodes
        .extend((0..MAX_NODES_PER_WORKFLOW).map(|i| NodeDefinition {
            name: format!("node{i}"),
            ..Default::default()
        }));
    assert_eq!(validate_all(&wf)[0].kind, InvalidValue);
}
#[test]
fn test_workflow開始_nodeがなければ従来の拒否理由を返す() {
    let error = validate_workflow_shape(&WorkflowDefinitionContent::default()).unwrap_err();
    assert_eq!(error.to_string(), "Workflow has no nodes");
}

#[test]
fn test_環境変数_未宣言の入力と契約にない参照を拒む() {
    use crate::domain::workflow::{EnvironmentVariableName, InputParameterRef};
    for (source, valid) in [
        ("absent", false),
        ("data.absent", false),
        ("data.inner.ok", true),
        ("data.inner.absent", false),
    ] {
        // Given
        let mut wf = sequence(Next::To(Target::Exit));
        wf.nodes[0].input.push(parameter("data", Some("payload")));
        wf.schemas.insert(
            "payload".into(),
            SchemaDef::Object {
                properties: [(
                    "inner".into(),
                    SchemaDef::Object {
                        properties: [("ok".into(), SchemaDef::Boolean)].into(),
                        required: Default::default(),
                    },
                )]
                .into(),
                required: Default::default(),
            },
        );
        let NodeKind::Command { spec: cmd, .. } = &mut wf.nodes[1].kind else {
            unreachable!()
        };
        cmd.env.insert(
            EnvironmentVariableName::new("RESULT").unwrap(),
            InputParameterRef::new(source).unwrap(),
        );
        wf.nodes[1].input.push(parameter("data", Some("payload")));
        let NodeKind::Sequence(seq) = &mut wf.nodes[0].kind else {
            unreachable!()
        };
        seq.children[0]
            .inputs
            .push(("data".into(), ValueRef::new("data")));
        // When
        let errors = validate_all(&wf);
        // Then
        assert_eq!(errors.is_empty(), valid, "{source}: {errors:?}");
        if !valid {
            assert_eq!(errors[0].field.as_deref(), Some("command.env.RESULT"));
            assert_eq!(errors[0].kind, UnresolvedReference);
        }
    }
}

#[test]
fn test_配線_自身の成果を起動時に参照できない() {
    // Given
    let mut wf = sequence(Next::To(Target::Exit));
    wf.nodes[1].input.push(parameter("value", None));
    let NodeKind::Sequence(seq) = &mut wf.nodes[0].kind else {
        unreachable!()
    };
    seq.children[0]
        .inputs
        .push(("value".into(), ValueRef::new("step.ok")));
    // When
    let errors = validate_all(&wf);
    // Then
    assert_eq!(errors[0].kind, UnresolvedReference);
}
#[test]
fn test_展開元の型検査_契約のない入力にrequestを配線できる() {
    // Given
    let mut wf = sequence(Next::To(Target::Exit));
    let NodeKind::Sequence(seq) = &mut wf.nodes[0].kind else {
        unreachable!()
    };
    seq.children[0]
        .inputs
        .push(("files".into(), ValueRef::new("request")));
    wf.nodes[1].input.push(parameter("files", None));
    wf.nodes[1].kind = NodeKind::Fanout(FanoutSpec {
        children: vec![FanoutChild {
            each: Some(ValueRef::new("files")),
            ..FanoutChild::reference("worker")
        }],
    });
    wf.nodes.push(NodeDefinition {
        name: "worker".into(),
        kind: NodeKind::Command {
            spec: CommandSpec {
                run: "echo".into(),
                env: Default::default(),
            },
            artifact: None,
        },
        ..Default::default()
    });
    // When
    let errors = validate_all(&wf);
    // Then
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn test_会話の範囲_並列の異なる枝から共有する要素と展開の下の要素を区別する() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, SessionLifetime,
    };
    // Given
    let child = |name: &str, next: Target, lifetime| SequenceChild {
        approval: false,
        isolated: false,
        name: name.into(),
        inputs: vec![],
        next: Next::To(next),
        loop_guard: None,
        lifetime,
    };
    for (lifetime, each) in [
        (SessionLifetime::Transient, true),
        (SessionLifetime::Scoped, true),
        (SessionLifetime::Singleton, true),
        (SessionLifetime::Singleton, false),
    ] {
        let mut left = FanoutChild::reference("left");
        left.each = each.then(|| ValueRef::new("list"));
        let mut main = fixture::fanout("main", vec![left, FanoutChild::reference("right")]);
        main.input.push(parameter("list", None));
        let mut right = child("b", Target::Exit, None);
        right.next = Next::Check {
            check: ValueRef::new("b.ok"),
            pass: Target::Exit,
            fail: Target::Node("shared".into()),
        };
        let wf = fixture::workflow(
            "example",
            vec![
                main,
                fixture::sequence(
                    "left",
                    vec![
                        child("a", Target::Node("shared".into()), None),
                        child("shared", Target::Exit, None),
                    ],
                ),
                fixture::sequence("right", vec![right, child("shared", Target::Exit, None)]),
                fixture::command("a", "true"),
                fixture::command("b", "true"),
                fixture::sequence("shared", vec![child("agent", Target::Exit, Some(lifetime))]),
                fixture::codex_session("agent"),
            ],
        );
        // When
        let errors = validate_all(&wf);
        // Then
        if lifetime == SessionLifetime::Singleton {
            assert_eq!(
                errors,
                each.then_some("each")
                    .into_iter()
                    .chain(["parallel fanout children"])
                    .map(|reason| ValidationError::new(
                        UnresolvedReference,
                        format!("singleton 'agent' is under {reason}")
                    )
                    .node("shared")
                    .field("children.agent.lifetime"))
                    .collect::<Vec<_>>()
            );
        } else {
            assert!(errors.is_empty(), "{errors:?}");
        }
    }
}

#[test]
fn test_包含_未使用の親からmainを指せるが未使用の循環は各要素を順に報告する() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
    // Given
    let mut wf = sequence(Next::To(Target::Exit));
    for (name, child) in [("spare", "main"), ("b", "c"), ("a", "b"), ("c", "a")] {
        wf.nodes
            .push(fixture::fanout(name, vec![FanoutChild::reference(child)]));
    }
    // When
    let errors = validate_all(&wf);
    // Then
    assert_eq!(
        errors,
        [("b", "c"), ("a", "b"), ("c", "a")].map(|(name, child)| ValidationError::new(
            UnresolvedReference,
            format!("child '{child}' contains itself")
        )
        .node(name)
        .field(format!("children.{child}")))
    );
}
#[test]
fn test_会話の範囲_同じsessionの並列のsingletonだけを拒否する() {
    use crate::domain::workflow::{
        entities::workflow_execution::test_helpers::definition_fixture as fixture, SessionLifetime,
    };
    // Given
    let mut wf = workflow(NodeKind::Fanout(FanoutSpec {
        children: ["left", "right", "other"]
            .map(FanoutChild::reference)
            .into(),
    }));
    wf.nodes[1] = fixture::codex_session("step");
    for name in ["left", "right", "other"] {
        let mut child = sequence(Next::To(Target::Exit)).nodes.remove(0);
        child.name = name.into();
        let NodeKind::Sequence(seq) = &mut child.kind else {
            unreachable!()
        };
        seq.children[0].lifetime = Some(if name == "other" {
            SessionLifetime::Scoped
        } else {
            SessionLifetime::Singleton
        });
        wf.nodes.push(child);
    }
    // When
    let errors = validate_all(&wf);
    // Then
    assert_eq!(
        errors,
        ["left", "right"].map(|name| ValidationError::new(
            UnresolvedReference,
            "singleton 'step' is under parallel fanout children".to_string()
        )
        .node(name)
        .field("children.step.lifetime"))
    );
}
