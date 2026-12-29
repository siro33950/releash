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
        ("  main: {command: {run: echo}, approval: manual}", "WFS004"),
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
        ("session: {lifetime: 5}", "r.session{lifetime=5}", "WFS003"),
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
            "WFS004",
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
        for result in [yaml(&format!("  main: {{session: {{provider: claude, permission: {permission}}}, approval: true, isolated: true}}")),
            lua(&format!("r.session{{provider='claude',permission='{permission}',approval=true,isolated=true}}"))]{
            // Then
            assert!(result.diagnostics.is_empty(),"{:?}",result.diagnostics);
            let wf=result.workflow.unwrap();
            let main=wf.node_by_name("main").unwrap();
            assert!(main.approval && main.isolated);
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
                expect_error(&result, "WFS004");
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
fn test_子の参照_定義した種類名を配線した場合は予約語として報告する() {
    // Given
    let nodes = "  main: {fanout: {children: [{command: {}}]}}\n  command: {command: {run: echo}}";
    // When
    let result = yaml(nodes);
    // Then
    expect_error(&result, "WFN002");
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
