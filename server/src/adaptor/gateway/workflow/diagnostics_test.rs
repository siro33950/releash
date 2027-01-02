use super::*;
use crate::domain::workflow::value_objects::diagnostic::DiagnosticStage;
#[test]
fn test_分岐の回帰_builtinの各checkは真偽で行き先を選ぶ() {
    // Given
    use crate::domain::workflow::{ResolvedNext, ResolvedTarget};
    type Check<'a> = (&'a str, &'a str, &'a str, &'a str);
    let cases: &[(&str, &[Check<'_>])] = &[
        (
            include_str!("../../../../../workflows/development.yml"),
            &[
                ("choose-investigate", "run", "investigate", "choose-design"),
                ("choose-design", "run", "design", "choose-implement"),
                ("choose-implement", "run", "plan", "choose-verify"),
                ("choose-verify", "run", "verify-only", "choose-correctness"),
                ("choose-correctness", "run", "review-only", "finish"),
            ],
        ),
        (
            include_str!("../../../../../workflows/review.yml"),
            &[("gather", "security", "extended", "reviews")],
        ),
        (
            include_str!("../../../../../workflows/review-fix.yml"),
            &[("decide", "apply", "fix", "finish")],
        ),
        (
            include_str!("../../../../../workflows/examples/full-cycle-development.yml"),
            &[
                (
                    "write_behavior",
                    "behavior_complete",
                    "behavior_report",
                    "refine_requirements",
                ),
                (
                    "write_design",
                    "design_complete",
                    "design_report",
                    "refine_behavior",
                ),
                (
                    "check_integration",
                    "complete",
                    "implementation_report",
                    "fix_integration",
                ),
                ("verify_task", "complete", "task_done", "implement_task"),
                (
                    "review_scan",
                    "check_full_review_threads.has_open_threads",
                    "fix_round",
                    "implementation_confirmation",
                ),
            ],
        ),
    ];
    for &(source, checks) in cases {
        let wf = diagnose_workflow_source(source, Some("sample"))
            .workflow
            .unwrap()
            .load(&mut new_definition_id)
            .unwrap();
        for &(name, field, pass, fail) in checks {
            let child = wf
                .nodes()
                .into_iter()
                .filter_map(|node| node.sequence())
                .flat_map(|s| &s.children)
                .find(|c| c.name == name)
                .unwrap();
            assert!(
                matches!(child.next, ResolvedNext::Check { .. }),
                "{name}: {:?}",
                child.next
            );
            for (value, target) in [(true, pass), (false, fail)] {
                let data = field
                    .split('.')
                    .rev()
                    .fold(serde_json::json!(value), |v, k| serde_json::json!({(k):v}));
                let artifact =
                    crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(data);
                // When
                let actual = child.next.decide(Some(&artifact));
                // Then
                assert_eq!(
                    actual,
                    &ResolvedTarget::Node(wf.ids_by_display_name(target)[0].clone())
                );
            }
        }
    }
}
#[test]
fn test_completion移行_builtin5本と正本サンプルが診断なしで既存の承認要求を保持する() {
    // Given
    for (name, expected) in [
        ("development", vec!["accept", "plan", "unresolved"]),
        ("simple", vec!["accept", "unresolved"]),
        ("bugfix", vec!["accept", "regression", "unresolved"]),
        ("review", vec![]),
        ("review-fix", vec!["accept", "decide", "unresolved"]),
        (
            "full-cycle-development",
            vec!["implementation_confirmation", "spec_confirmation"],
        ),
    ] {
        let source = if name == "full-cycle-development" {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../workflows/examples/full-cycle-development.yml"
            ))
        } else {
            match name {
                "bugfix" => include_str!("../../../../../workflows/bugfix.yml"),
                "simple" => include_str!("../../../../../workflows/simple.yml"),
                "development" => include_str!("../../../../../workflows/development.yml"),
                "review" => include_str!("../../../../../workflows/review.yml"),
                "review-fix" => include_str!("../../../../../workflows/review-fix.yml"),
                _ => unreachable!(),
            }
        };
        // When
        let diagnosis = diagnose_workflow_source(source, Some(name));
        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{name}: {:?}",
            diagnosis.diagnostics
        );
        let workflow = diagnosis.workflow.unwrap();
        let mut required = workflow
            .nodes
            .iter()
            .filter_map(|n| n.sequence())
            .flat_map(|seq| &seq.children)
            .filter(|node| node.approval)
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>();
        required.sort_unstable();
        assert_eq!(required, expected, "{name}");
    }
}

fn diagnose_lua(name: &str, source: &str, hint: Option<&str>) -> WorkflowSourceDiagnostics {
    use crate::domain::workflow::{DefinitionOrigins, WorkflowDirectory};
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    diagnose_lua_source(&origins, name, source, None, hint)
}

fn new_definition_id() -> crate::domain::workflow::NodeDefinitionId {
    crate::domain::workflow::NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
}

fn yaml(nodes: &str) -> WorkflowSourceDiagnostics {
    diagnose_workflow_source(
        &format!("description: example\nnodes:\n{nodes}"),
        Some("example"),
    )
}
fn lua(main: &str) -> WorkflowSourceDiagnostics {
    diagnose_lua(
        "example.lua",
        &format!(
            "local r=require('releash')\nreturn r.workflow{{description='example',main={main}}}"
        ),
        Some("example"),
    )
}
fn expect_error(result: &WorkflowSourceDiagnostics, code: &str) {
    assert!(result.has_errors(), "{result:?}");
    let item = result
        .diagnostics
        .iter()
        .find(|d| d.code() == code)
        .unwrap_or_else(|| panic!("{code}: {:?}", result.diagnostics));
    assert_eq!(item.workflow_name.as_deref(), Some("example"));
    assert_eq!(item.severity(), Severity::Error);
    assert!(!item.message.is_empty());
}

#[test]
fn test_定義診断_廃止した項目とインライン定義は位置を示して拒否する() {
    // Given
    for node in [
        "command: {run: echo}, env: {}",
        "command: {run: echo}, worktree: isolated",
        "session: {provider: codex, facets: {}}",
        "sequence: {entry: step, children: []}",
        "sequence: {children: [{command: echo}]}",
        "sequence: {children: [{step: {rules: []}}]}",
        "sequence: {children: [{step: {command: {run: echo}}}]}",
        "fanout: {items: data, children: [step]}",
        "fanout: {children: [{step: {next: exit}}]}",
        "sequence: {children: []}, artifact: summary",
        "fanout: {children: []}, artifact: summary",
    ] {
        // When
        let result = yaml(&format!("  main: {{{node}}}"));
        // Then
        expect_error(&result, "WFS002");
        let item = &result.diagnostics[0];
        assert_eq!(item.stage(), DiagnosticStage::ParseShape);
        assert_eq!(item.node_name.as_deref(), Some("main"));
        assert_eq!(item.span.as_ref().unwrap().start_line, 3);
    }
}
#[test]
fn test_定義診断_必須項目と値と名前と参照を分類する() {
    // Given
    for (nodes, code) in [
        ("  main: {command: {}}", "WFS003"),
        ("  main: {sequence: {children: [step]}}", "WFS003"),
        ("  main: {command: {run: echo}, approval: manual}", "WFS002"),
        ("  main: {session: {provider: other}}", "WFS004"),
        (
            "  main: {sequence: {children: [{step: {next: exit}}]}}",
            "WFR001",
        ),
        (
            "  main: {fanout: {children: [step]}}\n  step: {input: [data], command: {run: echo}}",
            "WFR002",
        ),
        (
            "  main: {command: {run: echo}}\n  main: {command: {run: second}}",
            "WFN003",
        ),
        (
            "  main: {command: {run: echo}}\n  exit: {command: {run: second}}",
            "WFN002",
        ),
        (
            "  main: {command: {run: echo}}\n  a.b: {command: {run: second}}",
            "WFN001",
        ),
    ] {
        // When
        let result = yaml(nodes);
        // Then
        expect_error(&result, code);
    }
}
#[test]
fn test_定義診断_同じ誤りをyamlとluaで同じ分類と文言で示す() {
    // Given
    for (node, main, code) in [
        (
            "session: {provider: true}",
            "r.session{provider=true}",
            "WFS004",
        ),
        ("sequence: {children: [{step: {next: null}}]}","r.sequence{children={r.child{node=r.command{name='step',run='echo'},next=nil}}}","WFS003"),
        ("sequence: {children: [{step: {next: exit, each: request}}]}","r.sequence{children={r.child{node=r.command{name='step',run='echo'},next=r.exit,each=r.request}}}","WFS002"),
        ("fanout: {children: [{step: {next: {check: request, pass: exit, fail: exit}}}]}","r.fanout{children={r.child{node=r.command{name='step',run='echo'},next={check=r.request,pass=r.exit,fail=r.exit}}}}","WFS002"),
        ("session: {provider: claude, prompts: {extra: []}}", "r.session{provider='claude',prompts={extra={}}}", "WFS002"),
        ("session: {provider: true, zz: 1}", "r.session{provider=true,zz=1}", "WFS002"),
        ("session: {model: 5}", "r.session{model=5}", "WFS003"),
        ("session: {provider: claude, lifetime: singleton}", "r.session{provider='claude',lifetime='singleton'}", "WFS002"),
        ("fanout: {children: [{step: {lifetime: scoped}}]}","r.fanout{children={r.child{node=r.session{name='step',provider='claude'},lifetime='scoped'}}}","WFS002"),
        ("command: {env: 5}", "r.command{env=5}", "WFS003"),
        ("session: {lifetime: 5, provider: claude, zz: 1}", "r.session{lifetime=5,provider='claude',zz=1}", "WFS002"),
        ("command: {run: echo, 'extra`part': 1}", "r.command{run='echo',['extra`part']=1}", "WFS002"),
        ("command: {}", "r.command{}", "WFS003"),
        (
            "command: {run: echo, foo: 1}",
            "r.command{run='echo',foo=1}",
            "WFS002",
        ),
        (
            "session: {provider: codex, foo: 1}",
            "r.session{provider='codex',foo=1}",
            "WFS002",
        ),
        ("command: {run: ''}", "r.command{run=''}", "WFS004"),
        (
            "session: {provider: other}",
            "r.session{provider='other'}",
            "WFS004",
        ),
        (
            "command: {run: echo}, approval: manual",
            "r.command{run='echo',approval='manual'}",
            "WFS002",
        ),
        (
            "command: {run: echo}, completion: {}",
            "r.command{run='echo',completion={}}",
            "WFS002",
        ),
        (
            "session: {provider: codex, facets: {}}",
            "r.session{provider='codex',facets={}}",
            "WFS002",
        ),
    ] {
        // When
        let y = yaml(&format!("  main: {{{node}}}"));
        let l = lua(main);
        // Then
        expect_error(&y, code);
        expect_error(&l, code);
        let a = &y.diagnostics[0];
        let b = &l.diagnostics[0];
        assert_eq!(a.stage(), DiagnosticStage::ParseShape);
        assert_eq!(a.node_name.as_deref(), Some("main"));
        assert_eq!(y.diagnostics.len(), l.diagnostics.len(), "{node}");
        for (yaml_item, lua_item) in y.diagnostics.iter().zip(&l.diagnostics) {
            assert_eq!(
                (yaml_item.code(), yaml_item.stage(), &yaml_item.message),
                (lua_item.code(), lua_item.stage(), &lua_item.message),
                "{node}"
            );
        }
        assert_eq!(a.span.as_ref().unwrap().start_line, 3);
        assert_eq!(b.span.as_ref().unwrap().start_line, 2);
    }
}
#[test]
fn test_定義診断_sessionの権限と承認と隔離を両形式で受理する() {
    // Given
    for permission in ["manual", "auto", "bypass", "read-only"] {
        // When
        let nodes = format!("  main: {{fanout: {{children: [{{work: {{approval: true, isolated: true}}}}]}}}}\n  work: {{session: {{provider: claude, permission: {permission}}}}}");
        let main = format!("r.fanout{{children={{r.child{{node=r.session{{provider='claude',permission='{permission}'}},approval=true,isolated=true}}}}}}");
        for result in [yaml(&nodes), lua(&main)] {
            // Then
            assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
            let wf = result.workflow.unwrap();
            let main = wf.node_by_name("main").unwrap();
            let child = &main.fanout().unwrap().children[0];
            assert!(child.approval && child.isolated);
        }
    }
}
#[test]
fn test_定義診断_sessionの権限と寿命の範囲外を両形式で拒否する() {
    // Given
    for key in ["permission", "lifetime"] {
        for (y, l) in [("unsupported", "'unsupported'"), ("false", "false")] {
            // When
            let yaml = yaml(&format!(
                "  main: {{session: {{provider: codex, {key}: {y}}}}}"
            ));
            let lua = lua(&format!("r.session{{provider='codex',{key}={l}}}"));
            // Then
            for result in [yaml, lua] {
                expect_error(
                    &result,
                    if key == "permission" {
                        "WFS004"
                    } else {
                        "WFS002"
                    },
                );
            }
        }
    }
}
#[test]
fn test_多段参照の診断_配線と分岐と展開元の誤りを子の位置で示す() {
    // Given
    for (source, reference) in [
        (
            include_str!("fixtures/valid/sequence-merged-references.yml"),
            "review_scan.check_full_review_threads.tasks",
        ),
        (
            include_str!("fixtures/valid/fanout-map-references.yml"),
            "indexed.indexed_worker.0.passed",
        ),
        (
            include_str!("fixtures/valid/fanout-map-routing.yml"),
            "fan.a.passed",
        ),
    ] {
        assert!(source.contains(reference));
        // When
        let result = diagnose_workflow_source(
            &source.replace(reference, &format!("{reference}.missing")),
            Some("example"),
        );
        // Then
        expect_error(&result, "WFR001");
        assert!(result
            .diagnostics
            .iter()
            .any(|d| d.node_name.as_deref() == Some("main") && d.span.is_some()));
    }
}

#[test]
fn test_定義の診断_旧構文と欠けた遷移と不正な参照を区別する() {
    // Given
    for (node, code) in [
        ("command: echo", "WFS004"),
        ("sequence: {children: [{child: {}}]}", "WFS003"),
        ("sequence: {children: [{child: {next: absent}}]}", "WFR001"),
        ("fanout: {children: [{child: {each: missing}}]}", "WFR001"),
    ] {
        let source = format!(
            "description: test\nnodes:\n  main: {{{node}}}\n  child: {{command: {{run: echo}}}}\n"
        );

        // When
        let result = diagnose_workflow_source(&source, Some("example"));

        // Then
        assert!(
            result.diagnostics.iter().any(|item| item.code() == code),
            "{node} {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn test_子の参照_種類名と項目名を行き先と配線の供給元に使える() {
    use crate::domain::workflow::ResolvedTarget;

    // Given
    for name in [
        "command",
        "session",
        "fanout",
        "sequence",
        "input",
        "artifact",
        "approval",
        "isolated",
        "children",
        "inputs",
        "next",
        "loop_guard",
        "each",
    ] {
        let nodes = format!(
            "  main:
    sequence:
      children:
        - start: {{next: {name}}}
        - {name}: {{next: end}}
        - end: {{inputs: {{result: {name}.ok}}, next: exit}}
  start: {{command: {{run: echo}}}}
  {name}: {{command: {{run: echo}}}}
  end: {{input: [result], command: {{run: echo}}}}"
        );

        // When
        let result = yaml(&nodes);

        // Then
        assert!(!result.has_errors(), "{name}: {:?}", result.diagnostics);
        let wf = result
            .workflow
            .unwrap()
            .load(&mut new_definition_id)
            .unwrap();
        let children = &wf.entry_node().unwrap().sequence().unwrap().children;
        assert_eq!(children[1].name, name);
        assert_eq!(
            children[0].next.decide(None),
            &ResolvedTarget::Node(children[1].node.clone())
        );
    }
}

#[test]
fn test_定義診断_子の名前に予約語を使うとyamlとluaで同じ誤りになる() {
    // Given
    for name in ["exit", "request", "item", "worktree"] {
        let nodes = format!(
            "  main: {{fanout: {{children: [{name}]}}}}\n  {name}: {{command: {{run: echo}}}}"
        );
        let main = format!(
            "r.fanout{{children={{r.child{{node=r.command{{name='{name}',run='echo'}}}}}}}}"
        );

        // When
        let results = [yaml(&nodes), lua(&main)];

        // Then
        for result in results {
            expect_error(&result, "WFN002");
            assert_eq!(result.diagnostics.len(), 1);
            let item = &result.diagnostics[0];
            assert_eq!(item.stage(), DiagnosticStage::Name);
            assert_eq!(item.message, format!("reserved name '{name}'"));
            assert_eq!(item.node_name.as_deref(), Some(name));
        }
    }
}

#[test]
fn test_配線_同名でも異なる供給元を受理しない() {
    // Given
    for main in [
 "r.sequence{input={flag},children={r.child{node=tested,next={check=flag,pass=r.exit,fail=r.exit}}}}",
 "r.fanout{input={flag},children={r.child{node=tested,each=tested.ok}}}",
 ] {
 let source=format!("local r=require('releash')\nlocal flag=r.input('tested')\nlocal tested=r.command{{name='tested',run='echo'}}\nreturn r.workflow{{description='example',main={main}}}");
 // When
 let result=diagnose_lua("example.lua",&source,Some("example"));
 // Then
 expect_error(&result,"WFR001");
 }
}
#[test]
fn test_配線_配列要素のプロパティを子へ渡す() {
    // Given
    let source = r#"local r=require('releash')
local files=r.input('files')
local worker=r.command{run='echo',input={r.input('path')}}
local main=r.fanout{input={files},children={r.child{node=worker,each=files,inputs={path=r.item.file.path}}}}
return r.workflow{description='example',main=main}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    assert_eq!(
        wf.entry_node().unwrap().fanout().unwrap().children[0].inputs[0]
            .1
            .raw(),
        "item.file.path"
    );
}
#[test]
fn test_繰り返し_項目名と必須項目を値の型より先に両形式で検査する() {
    for (guard, table, code, message) in [
        (
            "max_iterations: 1, on_exhausted: exit, extra: true",
            "max_iterations=1,on_exhausted=r.exit,extra=true",
            "WFS002",
            "unknown field 'extra'",
        ),
        (
            "max_iterations: 1, on_exhausted: exit, extra: request",
            "max_iterations=1,on_exhausted=r.exit,extra=r.request",
            "WFS002",
            "unknown field 'extra'",
        ),
        (
            "max_iterations: false, on_exhausted: exit, zz: 1",
            "max_iterations=false,on_exhausted=r.exit,zz=1",
            "WFS002",
            "unknown field 'zz'",
        ),
        (
            "on_exhausted: exit",
            "on_exhausted=r.exit",
            "WFS003",
            "missing required field 'max_iterations'",
        ),
        (
            "max_iterations: 1",
            "max_iterations=1",
            "WFS003",
            "missing required field 'on_exhausted'",
        ),
        (
            "max_iterations: false",
            "max_iterations=false",
            "WFS003",
            "missing required field 'on_exhausted'",
        ),
        (
            "max_iterations: '3', on_exhausted: exit",
            "max_iterations='3',on_exhausted=r.exit",
            "WFS004",
            "invalid value for 'max_iterations'",
        ),
        (
            "max_iterations: 1, on_exhausted: false",
            "max_iterations=1,on_exhausted=false",
            "WFS004",
            "invalid value for 'on_exhausted'",
        ),
    ] {
        // Given
        let nodes = "  main: {sequence: {children: [{step: {next: exit, loop_guard: {GUARD}}}]}}\n  step: {command: {run: echo}}".replace("GUARD", guard);
        let source = "r.sequence{children={r.child{node=r.command{name='step',run='echo'},next=r.exit,loop_guard={GUARD}}}}".replace("GUARD", table);
        // When
        let results = [yaml(&nodes), lua(&source)];
        // Then
        for (result, line) in results.iter().zip([3, 2]) {
            expect_error(result, code);
            let item = &result.diagnostics[0];
            assert_eq!(item.stage(), DiagnosticStage::ParseShape);
            assert_eq!(item.field.as_deref(), Some("sequence.children[0]"));
            assert_eq!(item.message, message);
            assert_eq!(item.span.as_ref().unwrap().start_line, line);
        }
    }
}

#[test]
fn test_分岐_同名の入力と成果の同じ型のfieldを区別する() {
    for edge in [
        "check=SOURCE.ok,pass=r.exit,fail=r.exit",
        "match=SOURCE.choice,cases={yes=r.exit},default=r.exit",
    ] {
        // Given
        let source = r#"local r=require('releash')
local flag=r.input('tested')
local tested=r.command{name='tested',run='echo',artifact=r.schema.object{properties={choice=r.schema.string{enum={'yes','no'}}}}}
local main=r.sequence{input={flag},children={r.child{node=tested,next={EDGE}}}}
return r.workflow{description='example',main=main}"#.replace("EDGE",edge);
        // When
        let valid = diagnose_lua(
            "example.lua",
            &source.replace("SOURCE", "tested"),
            Some("example"),
        );
        let invalid = diagnose_lua(
            "example.lua",
            &source.replace("SOURCE", "flag"),
            Some("example"),
        );
        // Then
        assert!(!valid.has_errors(), "{:?}", valid.diagnostics);
        expect_error(&invalid, "WFR001");
    }
}

#[test]
fn test_合成子の診断_成果の契約がnullでも未知の項目として拒否する() {
    for block in [
        "sequence: {children: [{step: {next: exit}}]}",
        "fanout: {children: [step]}",
    ] {
        // Given
        let nodes =
            format!("  main: {{{block}, artifact: null}}\n  step: {{command: {{run: echo}}}}");
        // When
        let result = yaml(&nodes);
        // Then
        expect_error(&result, "WFS002");
        assert_eq!(result.diagnostics[0].field.as_deref(), Some("artifact"));
    }
}

#[test]
fn test_繰り返し_二番目の子の回数が範囲外ならその子を指す() {
    for limit in [-1_i64, 0, 1, 4294967295, 4294967296] {
        // Given
        let nodes = "  main: {sequence: {children: [{first: {next: step}}, {step: {next: exit, loop_guard: {max_iterations: LIMIT, on_exhausted: exit}}}]}}\n  first: {command: {run: echo}}\n  step: {command: {run: echo}}".replace("LIMIT", &limit.to_string());
        let source = "(function() local step=r.command{name='step',run='echo'} return r.sequence{children={r.child{node=r.command{name='first',run='echo'},next=step},r.child{node=step,next=r.exit,loop_guard={max_iterations=LIMIT,on_exhausted=r.exit}}}} end)()".replace("LIMIT", &limit.to_string());
        // When
        let results = [yaml(&nodes), lua(&source)];
        // Then
        for result in results {
            if limit == 1 || limit == 4294967295 {
                assert!(!result.has_errors(), "{limit}: {:?}", result.diagnostics);
            } else {
                expect_error(&result, "WFS004");
                let item = &result.diagnostics[0];
                assert_eq!(item.stage(), DiagnosticStage::ParseShape);
                assert_eq!(item.field.as_deref(), Some("sequence.children[1]"));
                assert_eq!(item.message, "invalid value for 'max_iterations'");
            }
        }
    }
}

#[test]
fn test_分岐_nextの必須項目の欠落と未知の項目を両形式で同じように報告する() {
    for (yaml_fields, lua_fields, code, message) in [
        (
            "check: step.ok, fail: exit",
            "check=step.ok,fail=r.exit",
            "WFS003",
            "missing required field 'pass'",
        ),
        (
            "check: step.ok, pass: exit",
            "check=step.ok,pass=r.exit",
            "WFS003",
            "missing required field 'fail'",
        ),
        (
            "match: step.status, default: exit",
            "match=step.status,default=r.exit",
            "WFS003",
            "missing required field 'cases'",
        ),
        (
            "match: step.status, cases: {ok: exit}",
            "match=step.status,cases={ok=r.exit}",
            "WFS003",
            "missing required field 'default'",
        ),
        (
            "check: step.ok, pass: exit, fail: exit, match: step.status",
            "check=step.ok,pass=r.exit,fail=r.exit,match=step.status",
            "WFS002",
            "unknown field 'match'",
        ),
        (
            "pass: exit",
            "pass=r.exit",
            "WFS002",
            "unknown field 'pass'",
        ),
        (
            "cases: {ok: exit}, default: exit",
            "cases={ok=r.exit},default=r.exit",
            "WFS003",
            "missing required field 'match'",
        ),
        (
            "check: step.ok, pass: exit, fail: exit, loop_guard: {}",
            "check=step.ok,pass=r.exit,fail=r.exit,loop_guard={}",
            "WFS002",
            "unknown field 'loop_guard'",
        ),
        (
            "check: step.ok, pass: exit, fail: exit, max_iterations: exit",
            "check=step.ok,pass=r.exit,fail=r.exit,max_iterations=r.exit",
            "WFS002",
            "unknown field 'max_iterations'",
        ),
    ] {
        // Given
        let nodes = "  main: {sequence: {children: [{step: {next: {FIELDS}}}]}}\n  step: {command: {run: echo}}".replace("FIELDS", yaml_fields);
        let source = "(function() local step=r.command{name='step',run='echo'} return r.sequence{children={r.child{node=step,next={FIELDS}}}} end)()".replace("FIELDS",lua_fields);
        // When
        let results = [yaml(&nodes), lua(&source)];
        // Then
        for result in results {
            expect_error(&result, code);
            let item = &result.diagnostics[0];
            assert_eq!(item.code(), code);
            assert_eq!(item.stage(), DiagnosticStage::ParseShape);
            assert_eq!(item.message, message);
        }
    }
}

#[test]
fn test_行き先の診断_子でない行き先を拒みloop_guardのないループを許す() {
    let cases = [
        ("  main: {sequence: {children: [{step: {next: cleanup}}]}}\n  step: {command: {run: echo}}\n  cleanup: {command: {run: echo}}",
        "r.sequence{children={r.child{node=step,next=cleanup}}}",Some("WFR001")),
        ("  main: {sequence: {children: [{step: {next: cleanup}}]}}\n  step: {command: {run: echo}}\n  cleanup: {input: [data], command: {run: echo}}",
        "r.sequence{children={r.child{node=step,next=r.command{name='cleanup',input={r.input('data')},run='echo'}}}}",Some("WFR001")),
        ("  main: {sequence: {children: [{step: {next: step}}, {cleanup: {next: exit}}]}}\n  step: {command: {run: echo}}\n  cleanup: {command: {run: echo}}",
        "r.sequence{children={r.child{node=step,next=step},r.child{node=cleanup,next=r.exit}}}",None),
        ("  main: {sequence: {children: [{group: {next: step}}]}}\n  group: {fanout: {children: [step]}}\n  step: {command: {run: echo}}",
        "r.sequence{children={r.child{node=r.fanout{name='group',children={r.child{node=step}}},next=step}}}",Some("WFR001")),
    ];
    for (nodes, main, code) in cases {
        // Given
        let source=format!("local r=require('releash')\nlocal step=r.command{{name='step',run='echo'}}\nlocal cleanup=r.command{{name='cleanup',run='echo'}}\nreturn r.workflow{{description='example',main={main}}}");
        // When
        for result in [
            yaml(nodes),
            diagnose_lua("example.lua", &source, Some("example")),
        ] {
            // Then
            if let Some(code) = code {
                expect_error(&result, code);
            } else {
                assert!(!result.has_errors(), "{:?}", result.diagnostics);
            }
        }
    }
}

#[test]
fn test_定義診断_luaの参照と入力と合成子の成果をyamlと同じ文言で報告する() {
    let cases = [
        ("sequence: {children: [{step: {each: unused.files, next: exit}}]}","r.sequence{children={r.child{node=step,each=unused.files,next=r.exit}}}",""),
        ("fanout: {children: [{step: {next: {check: unused.ok, pass: exit, fail: exit}}}]}","r.fanout{children={r.child{node=step,next={check=unused.ok,pass=r.exit,fail=r.exit}}}}",""),
        ("fanout: {children: [{step: {each: unused.bad field}}]}","r.fanout{children={r.child{node=step,each=unused['bad field']}}}",""),
        ("fanout: {children: [{step: {each: [unused]}}]}","r.fanout{children={r.child{node=step,each={unused}}}}",""),
        ("fanout: {children: [{step: {each: unused.files}}]}","r.fanout{children={r.child{node=step,each=unused.files}}}",""),
        ("command: {run: echo, env: {DOC: step.doc}}","r.command{run='echo',env={DOC=step.doc}}",""),
        ("input: [''], command: {run: echo}","r.command{input={r.input('')},run='echo'}",""),
        ("fanout: {children: [{step: {inputs: {data: request.body}}}]}","r.fanout{children={r.child{node=step,inputs={data=r.request.body}}}}","input: [data], "),
        ("fanout: {children: [{step: {inputs: {data: exit}}}]}","r.fanout{children={r.child{node=step,inputs={data=r.exit}}}}","input: [data], "),
        ("fanout: {children: [{step: {each: step.ok}}]}","r.fanout{children={r.child{node=step,each=step.ok}}}",""),
        ("input: [flag], sequence: {children: [{step: {next: {check: flag, pass: exit, fail: exit}}}]}","r.sequence{input={flag},children={r.child{node=step,next={check=flag,pass=r.exit,fail=r.exit}}}}",""),
        ("input: [flag], sequence: {children: [{step: {next: {check: flag.ok, pass: exit, fail: exit}}}]}","r.sequence{input={flag},children={r.child{node=step,next={check=flag.ok,pass=r.exit,fail=r.exit}}}}",""),
        ("input: [flag], sequence: {children: [{step: {next: {match: flag.choice, cases: {go: exit}, default: exit}}}]}","r.sequence{input={flag},children={r.child{node=step,next={match=flag.choice,cases={go=r.exit},default=r.exit}}}}",""),
        ("sequence: {children: [{step: {next: exit}}]}, artifact: result","r.sequence{children={r.child{node=step,next=r.exit}},artifact=result}",""),
        ("fanout: {children: [step]}, artifact: result","r.fanout{children={r.child{node=step}},artifact=result}",""),
    ];
    for (node, main, step_decl) in cases {
        // Given
        let mut nodes = format!("  main: {{{node}}}");
        if node.contains("children") {
            nodes.push_str(&format!("\n  step: {{{step_decl}command: {{run: echo}}}}"));
        }
        let input = if step_decl.is_empty() {
            ""
        } else {
            "input={r.input('data')},"
        };
        let source=format!("local r=require('releash')\nlocal unused=r.command{{name='unused',run='echo'}}\nlocal flag=r.input('flag')\nlocal result=r.schema.object{{name='result',properties={{}}}}\nlocal step=r.command{{name='step',{input}run='echo'}}\nreturn r.workflow{{description='example',main={main}}}");
        // When
        let y = yaml(&nodes);
        let l = diagnose_lua("example.lua", &source, Some("example"));
        // Then
        assert!(y.has_errors(), "{node}");
        if node.contains("artifact") {
            expect_error(&y, "WFS002");
        }
        let report = |d: WorkflowSourceDiagnostics| {
            d.diagnostics
                .into_iter()
                .map(|i| (i.code(), i.stage(), i.message))
                .collect::<Vec<_>>()
        };
        assert_eq!(report(y), report(l), "{node}");
    }
}

#[test]
fn test_行き先の診断_分岐で親を行き先にすると拒否する() {
    // Given
    let source="description: recursive\nschemas: {result: {type: object, properties: {done: {type: boolean}}}}\nnodes:\n  main: {sequence: {children: [{a: {next: {check: a.done, pass: exit, fail: main}}}]}}\n  a: {command: {run: echo}, artifact: result}";
    // When
    let result = diagnose_workflow_source(source, Some("example"));
    // Then
    expect_error(&result, "WFR001");
}

#[test]
fn test_子の診断_インライン定義と入力の形式違反を区別する() {
    for (child, code, detail) in [
        (
            "command: {run: echo}, approval: true",
            "WFS002",
            "unknown field",
        ),
        (
            "step: {inputs: {diff: 1}, next: exit}",
            "WFS004",
            "inputs.diff: invalid type",
        ),
        (
            "step: {inputs: {diff: ''}, next: exit}",
            "WFS004",
            "inputs.diff: reference must not be empty",
        ),
        (
            "step: {inputs: [a], next: exit}",
            "WFS004",
            "inputs: expected a mapping",
        ),
    ] {
        // Given
        let nodes = "  main: {sequence: {children: [{CHILD}]}}\n  step: {input: [diff],command: {run: echo}}".replace("CHILD",child);
        // When
        let result = yaml(&nodes);
        // Then
        expect_error(&result, code);
        let item = &result.diagnostics[0];
        assert_eq!(item.node_name.as_deref(), Some("main"));
        assert!(item.message.contains(detail), "{item:?}");
    }
}

#[test]
fn test_providerの診断_値に診断の文言を含んでも形式違反を返す() {
    for provider in ["missing field", "unknown field"] {
        // Given
        let node = format!("  main: {{session: {{provider: '{provider}'}}}}");
        // When
        let result = yaml(&node);
        // Then
        expect_error(&result, "WFS004");
    }
}

#[test]
fn test_luaの診断_文字列へのハンドルと型の上書きを拒む() {
    // Given
    for (main,code) in [
        ("r.command{run=r.exit}","WFS004"),
        ("r.session{provider=r.input('claude')}","WFS004"),
        ("r.command{run='x',artifact=r.schema.object{properties={approved=r.schema.boolean{type='string'}}}}","WFS004"),
        ("r.command{run='x',artifact=r.schema.object{type='string',properties={}}}","WFS002"),
    ] {
        // When
        let result=lua(main);
        // Then
        expect_error(&result,code);
    }
}

#[test]
fn test_luaの診断_子の未知のchildrenを拒む() {
    // Given
    let source = r#"local r=require('releash')
local step=r.command{run='echo'}
local c=r.child{node=step}
for i=1,12 do c=r.child{node=step,children={c,c}} end
return r.workflow{description='example',main=r.fanout{children={c}}}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    expect_error(&result, "WFS002");
}

#[test]
fn test_luaの診断_未使用の同名ノードを子の成果として参照できない() {
    // Given
    let source = r#"local r=require('releash')
local step=r.command{name='step',run='echo'}
local unused=r.command{name='step',run='echo'}
local main=r.sequence{children={r.child{node=step,next={check=unused.ok,pass=r.exit,fail=r.exit}}}}
return r.workflow{description='example',main=main}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    expect_error(&result, "WFR001");
}

#[test]
fn test_luaの配線_inputという名前の入力に型のある参照を渡せる() {
    // Given
    let source = r#"local r=require('releash')
local doc=r.input('doc',r.schema.string{})
local step=r.command{run='echo',input={r.input('input')}}
local main=r.fanout{input={doc},children={r.child{node=step,inputs={input=doc}}}}
return r.workflow{description='example',main=main}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn test_luaの分岐_条件と場合分けと上限の行き先だけに現れるノードを拒否する() {
    // Given
    let source = r#"local r=require('releash')
local function task(name) return r.command{name=name,run='echo'} end
local a=task('a')
local b=r.command{name='b',run='echo',artifact=r.schema.object{properties={choice=r.schema.string{enum={'yes','no'}}}}}
local main=r.sequence{children={
  r.child{node=a,next={check=a.ok,pass=task('good'),fail=task('bad')},loop_guard={max_iterations=1,on_exhausted=task('stop')}},
  r.child{node=b,next={match=b.choice,cases={yes=task('chosen')},default=task('other')}}
}}
return r.workflow{description='example',main=main}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert_eq!(
        result
            .diagnostics
            .iter()
            .filter(|d| d.code() == "WFR001")
            .count(),
        5
    );
}

#[test]
fn test_契約の診断_同名の最上位項目と区別し入れ子でも欠落を報告する() {
    // Given
    for (schema, code, key, path, line) in [
        (
            "type: boolean\n    description: extra",
            "WFS002",
            "description",
            "description",
            5,
        ),
        (
            "type: object\n    properties:\n      xs:\n        type: array",
            "WFS003",
            "items",
            "properties.xs.items",
            7,
        ),
        (
            "type: object\n    properties:\n      xs:\n        type: array\n        items: 42",
            "WFS004",
            "items",
            "properties.xs.items",
            8,
        ),
        ("type: invalid", "WFS004", "type", "type", 4),
    ] {
        let source=format!("description: example\nschemas:\n  result:\n    {schema}\n  other: string\nnodes:\n  main: {{command: {{run: echo}}}}");
        // When
        let result = diagnose_workflow_source(&source, Some("example"));
        // Then
        expect_error(&result, code);
        assert_eq!(result.diagnostics.len(), 1);
        let item = &result.diagnostics[0];
        assert!(item.message.contains(key));
        assert_eq!(item.field, Some(format!("schemas.result.{path}")));
        assert_eq!(item.span.as_ref().unwrap().start_line, line);
    }
}

#[test]
fn test_luaの配線_文字列とマップの入力と同名の子の成果を兄弟と親から参照できる() {
    // Given
    for input in ["'build'", "{build='data'}"] {
        let source = r#"local r=require('releash')
local data=r.schema.object{name='data',properties={}}
local build=r.command{name='build',run='echo',artifact=data}
local consume=r.command{name='consume',run='echo',input={'result'}}
local stage=r.sequence{name='stage',input={INPUT},children={
 r.child{node=build,next=consume},
 r.child{node=consume,inputs={result=build},next=r.exit}
}}
local main=r.sequence{children={r.child{node=stage,inputs={build=r.request},next={check=stage.build.ok,pass=r.exit,fail=r.exit}}}}
return r.workflow{description='example',main=main}"#.replace("INPUT",input);
        // When
        let result = diagnose_lua("example.lua", &source, Some("example"));
        // Then
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
    }
}

#[test]
fn test_luaの分岐_展開した子の添字を保って内側の入力と同名の子を参照する() {
    // Given
    let source = r#"local r=require('releash')
local build=r.command{name='build',run='echo'}
local stage=r.sequence{name='stage',input={'build'},children={r.child{node=build,next=r.exit}}}
local list=r.input('list')
local fan=r.fanout{name='fan',input={list},children={r.child{node=stage,each=list,inputs={build=r.item}}}}
local main=r.sequence{children={r.child{node=fan,inputs={list=r.request},next={check=fan.stage['0'].build.ok,pass=r.exit,fail=r.exit}}}}
return r.workflow{description='example',main=main}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
}

#[test]
fn test_luaの診断_未使用のノードを同名の入力としてeachに渡せない() {
    // Given
    for (input, label, reference) in [
        ("r.input('node')", "", "unused.files"),
        ("r.input('node')", "", "unused"),
        ("'node'", "", "unused.files"),
        ("'node'", "name='node.extra',", "unused.files"),
        ("{node='data'}", "", "unused.files"),
        ("r.exit", "name='exit',", "unused.files"),
    ] {
        let source = r#"local r=require('releash')
local unused=r.command{LABEL run='echo'}
local data=r.schema.object{name='data',properties={files=r.schema.array{items=r.schema.string{}}}}
local step=r.command{name='step',run='echo',artifact=data}
local main=r.fanout{input={INPUT},children={r.child{node=step,each=REFERENCE}}}
return r.workflow{description='example',main=main}"#
            .replace("INPUT", input)
            .replace("LABEL", label)
            .replace("REFERENCE", reference);
        // When
        let result = diagnose_lua("example.lua", &source, Some("example"));
        // Then
        expect_error(&result, "WFR001");
        assert!(
            result.diagnostics.iter().any(|item| item.code() == "WFR001"
                && item.field.as_deref() == Some("children.step.each")),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn test_会話の範囲_sequenceの要素の値と対象を両形式で検査する() {
    // Given
    for (node, builder, value, code) in [
        (
            "command: {run: echo}",
            "r.command{name='step',run='echo'}",
            "transient",
            "WFS002",
        ),
        (
            "session: {provider: codex}",
            "r.session{name='step',provider='codex'}",
            "forever",
            "WFS004",
        ),
        (
            "session: {provider: codex}",
            "r.session{name='step',provider='codex'}",
            "scoped",
            "",
        ),
    ] {
        // When
        let y = yaml(&format!(
            "  main: {{sequence: {{children: [{{step: {{next: exit, lifetime: {value}}}}}]}}}}\n  step: {{{node}}}"
        ));
        let l = lua(&format!(
            "r.sequence{{children={{r.child{{node={builder},next=r.exit,lifetime='{value}'}}}}}}"
        ));
        // Then
        if code.is_empty() {
            for result in [y, l] {
                let resolved = result
                    .workflow
                    .unwrap()
                    .load(&mut new_definition_id)
                    .unwrap();
                assert_eq!(
                    resolved.entry_node().unwrap().sequence().unwrap().children[0]
                        .placement
                        .lifetime,
                    crate::domain::workflow::SessionLifetime::Scoped
                );
            }
        } else {
            expect_error(&y, code);
            expect_error(&l, code);
            let a = &y.diagnostics[0];
            let b = &l.diagnostics[0];
            assert_eq!((a.stage(), &a.message), (b.stage(), &b.message));
        }
    }
}

#[test]
fn test_定義診断_子の真偽値と宣言の未知項目は両形式で同じ誤りになる() {
    for field in ["approval", "isolated"] {
        // Given
        let declaration = format!("  main: {{command: {{run: echo}}, {field}: true}}");
        let builder = format!("r.command{{run='echo',{field}=true}}");
        let placement = format!("  main: {{fanout: {{children: [{{task: {{{field}: bad}}}}]}}}}\n  task: {{command: {{run: echo}}}}");
        let child = format!("r.fanout{{children={{r.child{{node=r.command{{name='task',run='echo'}},{field}='bad'}}}}}}");
        for (nodes, main, code) in [
            (declaration, builder, "WFS002"),
            (placement, child, "WFS004"),
        ] {
            // When
            let a = yaml(&nodes);
            let b = lua(&main);
            // Then
            expect_error(&a, code);
            expect_error(&b, code);
            assert_eq!(a.diagnostics[0].message, b.diagnostics[0].message);
            assert_eq!(a.diagnostics[0].stage(), b.diagnostics[0].stage());
        }
    }
}

#[test]
fn test_luaの参照_名前が衝突した共有の子を両方の親で解決する() {
    // Given
    let source = r#"local r=require('releash')
local unused=r.command{name='unused',run='echo'}
local first=r.command{name='task',run='echo'}
local task=r.command{name='task',run='echo'}
local function parent(name) return r.sequence{name=name,children={r.child{node=task,next=r.exit}}} end
local a,b=parent('a'),parent('b')
return r.workflow{description='example',main=r.sequence{children={
r.child{node=first,next=a},
r.child{node=a,next={check=a.task.ok,pass=b,fail=r.exit}},
r.child{node=b,next={check=b.task.ok,pass=r.exit,fail=r.exit}}
}}}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    assert_eq!(wf.nodes.len(), 5);
    for name in ["a", "b"] {
        assert_eq!(
            wf.node_by_name(name).unwrap().sequence().unwrap().children[0].name,
            "task-2"
        );
    }
}

#[test]
fn test_配線_同じ子のworktreeを隔離しない親でだけ拒否する() {
    // Given
    let nodes = r#"  main: {fanout: {children: [first, second]}}
  first: {sequence: {children: [{build: {isolated: true, next: read}}, {read: {inputs: {path: build.worktree.path}, next: exit}}]}}
  second: {sequence: {children: [{build: {next: read}}, {read: {inputs: {path: build.worktree.path}, next: exit}}]}}
  build: {command: {run: echo}}
  read: {input: [path], command: {run: echo}}"#;
    // When
    let result = yaml(nodes);
    // Then
    expect_error(&result, "WFR001");
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].node_name.as_deref(), Some("second"));
}

#[test]
fn test_luaの行き先_子にない名前を別の入力名で変更しない() {
    // Given
    for (edge, table) in [
        ("next: finish", "next=finish"),
        (
            "next: {check: step.ok, pass: finish, fail: exit}",
            "next={check=step.ok,pass=finish,fail=r.exit}",
        ),
        (
            "next: {check: step.ok, pass: exit, fail: finish}",
            "next={check=step.ok,pass=r.exit,fail=finish}",
        ),
        (
            "next: {match: step.choice, cases: {go: finish}, default: exit}",
            "next={match=step.choice,cases={go=finish},default=r.exit}",
        ),
        (
            "next: {match: step.choice, cases: {go: exit}, default: finish}",
            "next={match=step.choice,cases={go=r.exit},default=finish}",
        ),
        (
            "next: exit, loop_guard: {max_iterations: 1, on_exhausted: finish}",
            "next=r.exit,loop_guard={max_iterations=1,on_exhausted=finish}",
        ),
    ] {
        let source = r#"local r=require('releash')
local finish=r.command{name='finish',run='echo'}
local step=r.command{name='step',run='echo',artifact=r.schema.object{properties={choice=r.schema.string{enum={'go'}}}}}
local other=r.command{name='other',run='echo',input={r.input('finish')}}
return r.workflow{description='example',main=r.sequence{children={
r.child{node=step,EDGE},
r.child{node=other,inputs={finish=r.request},next=r.exit}
}}}"#.replace("EDGE",table);
        let nodes = r#"  main: {sequence: {children: [{step: {EDGE}}, {other: {inputs: {finish: request}, next: exit}}]}}
  step: {command: {run: echo}, artifact: data}
  finish: {command: {run: echo}}
  other: {input: [finish], command: {run: echo}}
schemas: {data: {type: object, properties: {choice: {type: string, enum: [go]}}}}"#.replace("EDGE",edge);
        // When
        let a = diagnose_lua("example.lua", &source, Some("example"));
        let b = yaml(&nodes);
        // Then
        expect_error(&a, "WFR001");
        expect_error(&b, "WFR001");
        assert_eq!(a.diagnostics.len(), 1, "{edge}: {:?}", a.diagnostics);
        assert_eq!(b.diagnostics.len(), 1, "{edge}: {:?}", b.diagnostics);
        assert_eq!(a.diagnostics[0].stage(), b.diagnostics[0].stage(), "{edge}");
        assert_eq!(a.diagnostics[0].message, b.diagnostics[0].message, "{edge}");
    }
}

#[test]
fn test_luaの共有する子_後から辿る親の入力名も避けて配線する() {
    // Given
    let source = r#"local r=require('releash')
local original=r.command{name='task',run='echo'}
local task=r.command{name='task',run='echo'}
local first=r.sequence{name='first',children={r.child{node=task,next=r.exit}}}
local consume=r.command{name='consume',input={r.input('text')},run='echo'}
local second=r.sequence{name='second',input={r.input('task-2')},children={
r.child{node=task,next=consume},r.child{node=consume,inputs={text=task.stdout},next=r.exit}}}
return r.workflow{description='example',main=r.sequence{children={
r.child{node=original,next=first},r.child{node=first,next=second},
r.child{node=second,inputs={['task-2']=r.request},next=r.exit}
}}}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    assert!(!result.has_errors(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    for name in ["first", "second"] {
        assert_eq!(
            wf.node_by_name(name).unwrap().sequence().unwrap().children[0].name,
            "task-3"
        );
    }
    assert_eq!(
        wf.node_by_name("second")
            .unwrap()
            .sequence()
            .unwrap()
            .children[1]
            .inputs[0]
            .1
            .raw(),
        "task-3.stdout"
    );
}

#[test]
fn test_luaの共有する子_別の親の入力名を避けても同じ親での重複を拒否する() {
    // Given
    let source = r#"local r=require('releash')
local task=r.command{name='task',run='echo'}
local duplicate=r.child{node=task,next=r.exit}
local first=r.sequence{name='first',children={duplicate,duplicate}}
local second=r.sequence{name='second',input={r.input('task'),r.input('task-2')},
  children={r.child{node=task,next=r.exit}}}
return r.workflow{description='example',main=r.sequence{children={
  r.child{node=first,next=second},
  r.child{node=second,inputs={task=r.request,['task-2']=r.request},next=r.exit}
}}}"#;
    // When
    let result = diagnose_lua("example.lua", source, Some("example"));
    // Then
    expect_error(&result, "WFN003");
    assert_eq!(result.diagnostics.len(), 1, "{:?}", result.diagnostics);
    assert_eq!(result.diagnostics[0].message, "duplicate child 'task-3'");
}
