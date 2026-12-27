use releashd::test_support::integration::fixtures::fixtures_adaptor_gateway_workflow_diagnostics_predicate_yaml as predicate_yaml;

use releashd::test_support::integration::workflow::diagnose_lua_workflow_source;
use releashd::test_support::integration::workflow::diagnose_workflow_source;
use releashd::test_support::integration::workflow::route_in_scope;
use releashd::test_support::integration::workflow::DiagnosticSpan;
use releashd::test_support::integration::workflow::DiagnosticStage;
use releashd::test_support::integration::workflow::RouteDecision;
use releashd::test_support::integration::workflow::Severity;
use std::collections::HashMap;

const MERGED_REFERENCES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/sequence-merged-references.yml"
));

#[test]
pub fn test_sequence宣言の診断_luaの入れ子とrequire先のbuilder位置を指す() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let component = r#"local r = require("releash")
return function()
  local result = r.schema.object{ properties = {} }
  local nested = r.sequence({
    name = "nested",
    children = { r.child{ node = r.command{
      command = [[artifact = ignored, }]],
      artifact = result,
    } } },
    -- artifact = ignored
    artifact = result,
  })
  return r.sequence{
    children = { r.child{ node = nested } },
    artifact = result,
  }
end
"#;
    std::fs::create_dir(tmp.path().join("parts")).unwrap();
    std::fs::write(tmp.path().join("parts/sequence.lua"), component).unwrap();
    let inline = format!(
        "local component = (function()\n{component}\nend)()\nlocal r = require('releash')\nreturn r.workflow{{ description = 'test', main = component() }}"
    );
    let imported = "local r = require('releash')\nreturn r.workflow{ description = 'test', main = require('parts.sequence')() }";
    for (source, expected_source, offset) in [
        (inline.as_str(), "review.lua", 1),
        (imported, "parts/sequence.lua", 0),
    ] {
        // When
        let diagnosis =
            diagnose_lua_workflow_source("review.lua", source, tmp.path(), Some("review"));

        // Then
        assert_eq!(diagnosis.diagnostics.len(), 1);
        let diagnostic = &diagnosis.diagnostics[0];
        assert_eq!(diagnostic.code, "WFS002");
        assert_eq!(diagnostic.message, "unknown field 'artifact'");
        assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
        assert_eq!(diagnostic.severity, Severity::Error);
        let span = diagnostic.span.as_ref().unwrap();
        assert_eq!(span.source.as_deref(), Some(expected_source));
        assert_eq!(span.start_line, 4 + offset);
    }
}

#[test]
pub fn test_sequence宣言の診断_yamlの宣言とluaの未知の項目を区別する() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let cases = [
        (
            "output",
            "WFS002",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/adaptor/gateway/workflow/fixtures/invalid/WFS002_sequence-output.yml"
            )),
        ),
        (
            "artifact",
            "WFS008",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/adaptor/gateway/workflow/fixtures/invalid/WFS008_sequence-artifact.yml"
            )),
        ),
    ];
    for (field, code, yaml) in cases {
        let option = if field == "output" {
            "output = check"
        } else {
            "artifact = result"
        };
        let name = format!("sequence-{field}");
        let lua = format!(
            r#"local r = require("releash")
local result = r.schema.object{{ name = "result", properties = {{ passed = r.schema.boolean() }}, required = {{ "passed" }} }}
local check = r.command{{ name = "check", command = "check", artifact = result }}
return r.workflow{{ description = "test", main = r.sequence{{
    {option},
    children = {{ r.child{{ node = check }} }},
}} }}
"#
        );

        // When
        let yaml_diagnosis = diagnose_workflow_source(yaml, None);
        let lua_diagnosis =
            diagnose_lua_workflow_source(&format!("{name}.lua"), &lua, tmp.path(), None);

        // Then
        for (diagnosis, code) in [(&yaml_diagnosis, code), (&lua_diagnosis, "WFS002")] {
            let errors: Vec<_> = diagnosis
                .diagnostics
                .iter()
                .filter(|item| item.severity == Severity::Error)
                .collect();
            assert_eq!(errors.len(), 1, "{:?}", diagnosis.diagnostics);
            assert_eq!(errors[0].code, code);
            assert_eq!(errors[0].stage, DiagnosticStage::ParseShape);
            assert!(errors[0].span.is_some());
        }
        if field == "artifact" {
            let diagnostic = &yaml_diagnosis.diagnostics[0];
            assert_eq!(diagnostic.field.as_deref(), Some("artifact"));
            assert_eq!(diagnostic.node_name.as_deref(), Some("main"));
            assert_eq!(
                diagnostic.span.as_ref().unwrap().start_line,
                yaml.lines()
                    .position(|line| line == "    artifact: result")
                    .unwrap()
                    + 1
            );
            assert_eq!(
                lua_diagnosis.diagnostics[0].message,
                "unknown field 'artifact'"
            );
            assert_eq!(
                lua_diagnosis.diagnostics[0]
                    .span
                    .as_ref()
                    .unwrap()
                    .start_line,
                4
            );
        }
        for (extension, source, code) in [("yml", yaml, code), ("lua", lua.as_str(), "WFS002")] {
            let path = tmp.path().join(format!("{name}.{extension}"));
            std::fs::write(&path, source).unwrap();
            let error =
                releashd::test_support::integration::workflow::load_workflow(&path, tmp.path())
                    .unwrap_err();
            std::fs::remove_file(&path).unwrap();
            assert!(
                matches!(error,
                    releashd::test_support::integration::workflow::WorkflowError::Diagnostics(ref items)
                        if items.iter().any(|item| item.code == code && item.stage == DiagnosticStage::ParseShape)
                ),
                "{error:?}"
            );
        }
    }
}

#[test]
pub fn test_sequence多段参照の診断_実loaderが統合mapの参照を受理する() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sequence-merged-references.yml");
    std::fs::write(&path, MERGED_REFERENCES).unwrap();

    // When
    let diagnosis = diagnose_workflow_source(MERGED_REFERENCES, None);
    let loaded = releashd::test_support::integration::workflow::load_workflow(&path, tmp.path());

    // Then
    assert!(
        diagnosis.diagnostics.is_empty(),
        "{:?}",
        diagnosis.diagnostics
    );
    assert!(loaded.is_ok(), "{loaded:?}");
}

const FANOUT_REFERENCES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-references.yml"
));
const FANOUT_LUA_REFERENCES: &str = r#"local r = require('releash')
local result = r.schema.object{ name = 'result', properties = {
  passed = r.schema.boolean(), tasks = r.schema.array{ items = r.schema.string{} },
}, required = { 'passed', 'tasks' } }
local a = r.command{ name = 'a', command = 'collect', artifact = result }
local fan = r.fanout{ name = 'fan', children = { r.child{ node = a } } }
local indexed_worker = r.command{ name = 'indexed_worker', command = 'work', input = { r.input('item') }, artifact = result }
local indexed = r.fanout{ name = 'indexed', items = fan.a.tasks, children = { r.child{ node = indexed_worker } } }
local nested_a = r.command{ name = 'nested_a', command = 'collect', artifact = result }
local nested_fan = r.fanout{ name = 'nested_fan', children = { r.child{ node = nested_a } } }
local seq = r.sequence{ name = 'seq', children = { r.child{ node = nested_fan } } }
local consume = r.command{ name = 'consume', command = 'consume', input = { r.input('all'), r.input('slot'), r.input('named'), r.input('indexed'), r.input('nested') } }
local worker = r.command{ name = 'worker', command = 'work', input = { r.input('item') } }
local expand = r.fanout{ name = 'expand', items = seq.nested_fan.nested_a.tasks, children = { r.child{ node = worker } } }
return r.workflow{ description = 'Fanout references', main = r.sequence{ children = {
  r.child{ node = fan }, r.child{ node = indexed }, r.child{ node = seq },
  r.child{ node = consume, inputs = { all = fan, slot = fan.a, named = fan.a.passed, indexed = indexed['0'].passed, nested = seq.nested_fan.nested_a.passed } },
  r.child{ node = expand },
} } }
"#;

#[test]
pub fn test_fanout多段参照の診断_yamlとluaの配線とitemsを診断ゼロでloadする() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    for (extension, source) in [("yml", FANOUT_REFERENCES), ("lua", FANOUT_LUA_REFERENCES)] {
        let filename = format!("fanout-map-references.{extension}");
        let path = tmp.path().join(&filename);
        std::fs::write(&path, source).unwrap();

        // When
        let diagnosis = if extension == "yml" {
            diagnose_workflow_source(source, None)
        } else {
            diagnose_lua_workflow_source(&filename, source, tmp.path(), None)
        };
        let loaded =
            releashd::test_support::integration::workflow::load_workflow(&path, tmp.path());
        std::fs::remove_file(&path).unwrap();

        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{extension}: {:?}",
            diagnosis.diagnostics
        );
        assert!(loaded.is_ok(), "{loaded:?}");
    }
}

const FANOUT_ROUTING: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/fanout-map-routing.yml"
));

#[test]
pub fn test_fanoutの判別規則の診断_yamlとluaのwhenとswitchと入れ子を診断ゼロでloadする() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let lua = r#"local r = require('releash')
local result = r.schema.object{ name = 'result', properties = {
  passed = r.schema.boolean(), verdict = r.schema.string{ enum = { 'READY', 'HOLD' } },
}, required = { 'passed', 'verdict' } }
local a = r.command{ name = 'a', command = 'collect', artifact = result }
local fan = r.fanout{ name = 'fan', children = { r.child{ node = a } } }
local indexed_worker = r.command{ name = 'indexed_worker', command = 'collect', input = { r.input('item') }, artifact = result }
local indexed = r.fanout{ name = 'indexed', items = { 'task' }, children = { r.child{ node = indexed_worker } } }
local classify = r.command{ name = 'classify', command = 'collect', artifact = result }
local classifier = r.fanout{ name = 'classifier', children = { r.child{ node = classify } } }
local nested_a = r.command{ name = 'nested_a', command = 'collect', artifact = result }
local nested_fan = r.fanout{ name = 'nested_fan', children = { r.child{ node = nested_a } } }
local seq = r.sequence{ name = 'seq', children = { r.child{ node = nested_fan } } }
local ready = r.command{ name = 'ready', command = 'ready' }
local finished = r.command{ name = 'finished', command = 'finished' }
return r.workflow{ description = 'Fanout routing', main = r.sequence{ children = {
  r.child{ node = fan, rules = { r.when{ on = fan.a.passed, on_true = indexed, next = finished } } },
  r.child{ node = indexed, rules = { r.switch{ on = indexed['0'].verdict, cases = { READY = classifier, HOLD = finished } } } },
  r.child{ node = classifier, rules = { r.switch{ on = classifier.classify.verdict, cases = { READY = seq, HOLD = finished } } } },
  r.child{ node = seq, rules = { r.when{ on = seq.nested_fan.nested_a.passed, on_true = ready, next = finished } } },
  r.child{ node = ready, rules = {} }, r.child{ node = finished },
} } }
"#;
    for (extension, source) in [("yml", FANOUT_ROUTING), ("lua", lua)] {
        let filename = format!("fanout-map-routing.{extension}");
        let path = tmp.path().join(&filename);
        std::fs::write(&path, source).unwrap();

        // When
        let diagnosis = if extension == "yml" {
            diagnose_workflow_source(source, None)
        } else {
            diagnose_lua_workflow_source(&filename, source, tmp.path(), None)
        };
        let loaded =
            releashd::test_support::integration::workflow::load_workflow(&path, tmp.path());
        std::fs::remove_file(&path).unwrap();

        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{extension}: {:?}",
            diagnosis.diagnostics
        );
        assert!(loaded.is_ok(), "{loaded:?}");
    }
}

const PREDICATE_LUA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/predicate-routing.lua"
));

#[test]
pub fn test_lua容量の診断_述語再利用の上限超過は位置を保持してloadを拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("budget.lua");
    std::fs::write(
        &path,
        r#"local r = require('releash')
local judge = r.command{ command = 'judge' }
local predicate = r.all{ judge.ok }
for i = 1, 30 do predicate = r.all{ predicate, predicate } end
return r.workflow{ description = 'test', main = judge }
"#,
    )
    .unwrap();
    // When
    let result =
        releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
    // Then
    let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(diagnostics)) =
        result
    else {
        panic!("{result:?}");
    };
    assert_eq!(diagnostics.len(), 1);
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.code, "WFS010");
    assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(
        diagnostic.message,
        "Lua definition exceeded the limit of 100000 builder values"
    );
    assert_eq!(diagnostic.field, None);
    assert_eq!(
        diagnostic.span,
        Some(DiagnosticSpan {
            source: Some("budget.lua".to_string()),
            start_line: 4,
            start_col: 1,
            end_line: 4,
            end_col: 2,
        })
    );
}
const NESTED_LUA: &str = "r.all{ judge.passed, r.any{ judge.clean, judge.skipped } }";

fn predicate_lua(on: &str) -> String {
    PREDICATE_LUA.replace(NESTED_LUA, on)
}

fn switch_lua(on: &str) -> String {
    predicate_lua(on).replace("r.when{", "r.switch{").replace(
        "on_true = done, next = fix",
        "cases = { yes = done }, next = fix",
    )
}

#[test]
pub fn test_lua参照解決の診断_変換不能な値は利用箇所ごとの理由とfieldでloadを拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let invalid_predicate = "predicate must be a field reference or an and/or map";
    let mut cases = Vec::new();
    for value in ["true", "42", "'passed'", "{}", "{ value = true }"] {
        cases.push((predicate_lua(value), invalid_predicate, "on"));
        for builder in ["all", "any"] {
            cases.push((
                predicate_lua(&format!("r.{builder}{{ {value} }}")),
                invalid_predicate,
                "predicate element",
            ));
        }
    }
    for value in ["true", "42", "'passed'", "{}", NESTED_LUA] {
        cases.push((switch_lua(value), "field 'on' must be Source", "on"));
        cases.push((
            PREDICATE_LUA.replace(
                "node = judge, rules = {",
                &format!("node = judge, inputs = {{ data = {value} }}, rules = {{"),
            ),
            "field 'inputs' must be Source values",
            "inputs",
        ));
    }
    for (source, message, field) in cases {
        let path = directory.path().join("sources.lua");
        std::fs::write(&path, &source).unwrap();
        // When
        let result =
            releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
        // Then
        let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(
            diagnostics,
        )) = result
        else {
            panic!("{source}: {result:?}");
        };
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(diagnostic.code, "WFS002", "{source}");
        assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.message, message, "{source}");
        assert_eq!(diagnostic.field.as_deref(), Some(field));
        let line = if field == "inputs" { 22 } else { 23 };
        assert_eq!(
            diagnostic.span,
            Some(DiagnosticSpan {
                source: Some("sources.lua".to_string()),
                start_line: line,
                start_col: 1,
                end_line: line,
                end_col: 2,
            }),
            "{source}"
        );
    }
}

#[test]
pub fn test_lua述語の診断_自分の子の成果物の項目以外は形の誤りとして拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for reference in [
        "done.ok",
        "done.passed",
        "judge",
        "r.request",
        "r.items",
        "r.input('value')",
    ] {
        for expression in [
            predicate_lua(reference),
            predicate_lua(&format!("r.all{{ judge.passed, r.any{{ {reference} }} }}")),
            switch_lua(reference).replace(
                "command = \"done\"",
                "command = \"done\", artifact = result",
            ),
        ] {
            let path = directory.path().join("scope.lua");
            std::fs::write(&path, &expression).unwrap();
            // When
            let result = releashd::test_support::integration::workflow::load_workflow(
                &path,
                directory.path(),
            );
            // Then
            let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(
                diagnostics,
            )) = result
            else {
                panic!("{expression}: {result:?}");
            };
            assert_eq!(diagnostics.len(), 1, "{expression}: {diagnostics:?}");
            let diagnostic = &diagnostics[0];
            assert_eq!(diagnostic.code, "WFS002", "{expression}");
            assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
            assert_eq!(diagnostic.severity, Severity::Error);
            assert_eq!(
                diagnostic.message,
                "rule discriminator must reference the current child artifact field"
            );
            assert_eq!(diagnostic.field, None);
        }
    }
}

#[test]
pub fn test_述語の表面間同値性_空と不正な要素と配列以外は同じ診断でloadを拒否する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let invalid_predicate = "predicate must be a field reference or an and/or map";
    let expected_array = "predicate and/or must contain an array";
    let empty = "predicate and/or must contain at least one element";
    for (yaml_on, lua_on, message) in [
        ("{and: []}", "r.all{}", empty),
        ("{or: []}", "r.any{}", empty),
        (
            "{or: [passed, {and: []}]}",
            "r.any{ judge.passed, r.all{} }",
            empty,
        ),
        (
            "{and: [passed, {or: []}]}",
            "r.all{ judge.passed, r.any{} }",
            empty,
        ),
        ("true", "true", invalid_predicate),
        ("42", "42", invalid_predicate),
        ("[passed]", "{ judge.passed }", invalid_predicate),
        ("{and: [true]}", "r.all{ true }", invalid_predicate),
        (
            "{and: [passed, false]}",
            "r.all{ judge.passed, false }",
            invalid_predicate,
        ),
        (
            "{or: [passed, false]}",
            "r.any{ judge.passed, false }",
            invalid_predicate,
        ),
        ("{and: [42]}", "r.all{ 42 }", invalid_predicate),
        ("{or: [42]}", "r.any{ 42 }", invalid_predicate),
        (
            "{and: [passed, {or: [false]}]}",
            "r.all{ judge.passed, r.any{ false } }",
            invalid_predicate,
        ),
        (
            "{or: [passed, {and: [false]}]}",
            "r.any{ judge.passed, r.all{ false } }",
            invalid_predicate,
        ),
        (
            "{and: {field: passed}}",
            "r.all{ field = judge.passed }",
            expected_array,
        ),
        (
            "{or: {field: passed}}",
            "r.any{ field = judge.passed }",
            expected_array,
        ),
        ("{and: true}", "r.all(true)", expected_array),
        ("{or: passed}", "r.any('passed')", expected_array),
        ("{and: null}", "r.all(nil)", expected_array),
        ("{or: 42}", "r.any(42)", expected_array),
        (
            "{and: [passed, {or: {field: passed}}]}",
            "r.all{ judge.passed, r.any{ field = judge.passed } }",
            expected_array,
        ),
        (
            "{or: [passed, {and: false}]}",
            "r.any{ judge.passed, r.all(false) }",
            expected_array,
        ),
    ] {
        for (extension, source) in [
            ("yml", predicate_yaml(yaml_on)),
            ("lua", predicate_lua(lua_on)),
        ] {
            let path = directory
                .path()
                .join(format!("predicate-routing.{extension}"));
            std::fs::write(&path, source).unwrap();
            // When
            let result = releashd::test_support::integration::workflow::load_workflow(
                &path,
                directory.path(),
            );
            std::fs::remove_file(&path).unwrap();
            // Then
            let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(
                diagnostics,
            )) = result
            else {
                panic!("{extension}: {yaml_on} / {lua_on}: {result:?}");
            };
            let signature: Vec<_> = diagnostics
                .iter()
                .map(|diagnostic| {
                    (
                        diagnostic.code.as_str(),
                        diagnostic.stage,
                        diagnostic.severity,
                        diagnostic.message.as_str(),
                    )
                })
                .collect();
            assert_eq!(
                signature,
                vec![(
                    "WFS002",
                    DiagnosticStage::ParseShape,
                    Severity::Error,
                    message
                )],
                "{extension}: {yaml_on} / {lua_on}",
            );
        }
    }
}

#[test]
pub fn test_述語の表面間同値性_sequenceとfanoutの異なるslotを合成する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for (yaml_node, lua_node, fields) in [
        ("sequence: {children: [a, b]}", "r.sequence{ name = 'judge', children = { r.child{node = a}, r.child{node = b} } }", ["a.details.passed", "b.passed"]),
        ("fanout: {children: [a, b]}", "r.fanout{ name = 'judge', children = { r.child{node = a}, r.child{node = b} } }", ["a.details.passed", "b.passed"]),
        ("fanout: {children: [a], items: [first, second]}", "r.fanout{ name = 'judge', children = { r.child{node = a} }, items = {'first', 'second'} }", ["0.details.passed", "1.passed"]),
        ("sequence: {children: [fan]}", "r.sequence{ name = 'judge', children = { r.child{node = fan} } }", ["fan.a.details.passed", "fan.b.passed"]),
    ] {
        let indexed = fields[0].starts_with('0');
        let nested = fields[0].starts_with("fan.");
        let yaml = predicate_yaml(&format!("{{and: [{}, {{or: [{}]}}]}}", fields[0], fields[1]))
            .replace("  judge:\n    command: judge\n    artifact: result", &format!("  judge:\n    {yaml_node}\n  a: {{command: a, artifact: result{}}}{}{}", if indexed {", input: [item]"} else {""}, if indexed {""} else {"\n  b: {command: b, artifact: result}"}, if nested {"\n  fan: {fanout: {children: [a, b]}}"} else {""}));
        let lua_reference = |field: &str| field.split('.').fold("judge".to_string(), |source, segment| format!("{source}['{segment}']"));
        let lua = predicate_lua(&format!("r.all{{ {}, r.any{{ {} }} }}", lua_reference(fields[0]), lua_reference(fields[1])))
            .replace("local judge = r.command{ name = \"judge\", command = \"judge\", artifact = result }", &format!("local a = r.command{{name = 'a', command = 'a', artifact = result{}}}\n{}{}local judge = {lua_node}", if indexed {", input = { r.input('item') }"} else {""}, if indexed {""} else {"local b = r.command{name = 'b', command = 'b', artifact = result}\n"}, if nested {"local fan = r.fanout{name = 'fan', children = { r.child{node = a}, r.child{node = b} }}\n"} else {""}));
        for (extension, source) in [("yml", yaml), ("lua", lua)] {
            let path = directory.path().join(format!("predicate-routing.{extension}"));
            std::fs::write(&path, source).unwrap();
            // When
            let workflow = releashd::test_support::integration::workflow::load_workflow(&path, directory.path()).unwrap().load(&mut releashd::test_support::integration::workflow::new_definition_id).unwrap();
            std::fs::remove_file(&path).unwrap();
            let sequence = workflow.entry_node().unwrap().sequence().unwrap();
            let child_id = |key: &str| sequence.children.iter().find(|child| child.name == key).unwrap().node.clone();
            // Then
            for first in [false, true] {
                for second in [false, true] {
                    let mut artifact = serde_json::json!({});
                    for (field, value) in fields.iter().zip([first, second]) {
                        let mut cursor = &mut artifact;
                        let parts: Vec<_> = field.split('.').collect();
                        for segment in &parts[..parts.len()-1] {
                            if cursor.get(*segment).is_none() { cursor[*segment] = serde_json::json!({}); }
                            cursor = &mut cursor[*segment];
                        }
                        cursor[parts[parts.len()-1]] = serde_json::json!(value);
                    }
                    let decision = route_in_scope(&workflow, sequence, &child_id("judge"), Some(&releashd::test_support::integration::workflow::workflow_value_from_json(artifact.clone())), &HashMap::new()).unwrap();
                    assert_eq!(decision, RouteDecision::TransitionTo(child_id(if first && second {"done"} else {"fix"})), "{extension}: {artifact}");
                }
            }
        }
    }
}

#[test]
pub fn test_述語の実loader_不正なshapeと参照を両表面でloadしない() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for (yaml_on, lua_on) in [
        ("{and: []}", "r.all{}"),
        (
            "{or: [passed, details.text]}",
            "r.any{judge.passed, judge.details.text}",
        ),
        ("{and: [details.optional]}", "r.all{judge.details.optional}"),
        ("{or: [details.unknown]}", "r.any{judge.details.unknown}"),
        ("{and: [passed.flag]}", "r.all{judge.passed.flag}"),
    ] {
        for (extension, source) in [
            ("yml", predicate_yaml(yaml_on)),
            ("lua", predicate_lua(lua_on)),
        ] {
            let path = directory
                .path()
                .join(format!("predicate-routing.{extension}"));
            std::fs::write(&path, source).unwrap();
            // When
            let result = releashd::test_support::integration::workflow::load_workflow(
                &path,
                directory.path(),
            );
            std::fs::remove_file(&path).unwrap();
            // Then
            assert!(
                matches!(
                    result,
                    Err(
                        releashd::test_support::integration::workflow::WorkflowError::Diagnostics(
                            _
                        )
                    )
                ),
                "{result:?}"
            );
        }
    }
}

pub(crate) mod tests {
    use super::{diagnose_all, diagnose_directory, usage};

    use releashd::test_support::integration::workflow::definition_FacetRefs as FacetRefs;
    use releashd::test_support::integration::workflow::diagnose_lua_workflow_source;
    use releashd::test_support::integration::workflow::diagnose_workflow_source;
    use releashd::test_support::integration::workflow::CommandSpec;
    use releashd::test_support::integration::workflow::DiagnosticStage;
    use releashd::test_support::integration::workflow::FacetKind;
    use releashd::test_support::integration::workflow::NodeDefinition;
    use releashd::test_support::integration::workflow::NodeKind;
    use releashd::test_support::integration::workflow::Rule;
    use releashd::test_support::integration::workflow::Severity;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent as WorkflowDefinitionYaml;
    use std::path::Path;

    use releashd::test_support::integration::workflow::FanoutSpec;
    use releashd::test_support::integration::workflow::ItemsSource;

    use releashd::test_support::integration::workflow::SchemaDef;
    use releashd::test_support::integration::workflow::SessionSpec;

    use releashd::test_support::integration::workflow::InputParam;
    use std::fs;
    use tempfile::TempDir;

    fn make_node(name: &str, instruction: Option<&str>) -> NodeDefinition {
        let facets = FacetRefs {
            instruction: instruction.map(str::to_string),
            ..Default::default()
        };
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Session(SessionSpec {
                facets,
                ..Default::default()
            }),
            ..NodeDefinition::default()
        }
    }

    fn make_fanout(name: &str, children: Vec<&str>) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Fanout(FanoutSpec {
                children: children
                    .into_iter()
                    .map(releashd::test_support::integration::workflow::ChildEntry::reference)
                    .collect(),
                items: None,
            }),
            ..NodeDefinition::default()
        }
    }

    fn make_command(name: &str, command: &str) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Command(CommandSpec {
                command: command.to_string(),
                env: Default::default(),
            }),
            ..NodeDefinition::default()
        }
    }

    fn setup_facet(dir: &Path, kind: &str, key: &str, content: &str) {
        let path = if kind == "policies" && key == "coding" {
            dir.join("facets/policies/coding.md")
        } else {
            dir.join(key)
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn save_workflow_yaml(dir: &Path, wf: &WorkflowDefinitionYaml) {
        fs::create_dir_all(dir).unwrap();
        let content = serde_saphyr::to_string(
            &releashd::test_support::integration::workflow::definition_yaml(wf),
        )
        .unwrap();
        fs::write(dir.join(format!("{}.yml", wf.name)), content).unwrap();
    }

    #[test]
    fn test_指定ディレクトリ_参照したファイルだけを診断する() {
        // Given
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join("simple.yml"),"description: custom\nnodes:\n  main: {session: {provider: codex, facets: {policy: custom, instruction: missing, knowledge: [../bad, facets/policies/coding.md]}}}").unwrap();
        fs::write(tmp.path().join("custom"), "{{ bad ref }}").unwrap();
        fs::write(tmp.path().join("unused"), "unused").unwrap();
        // When
        let report = diagnose_directory(tmp.path()).unwrap();
        // Then
        assert_eq!(report.workflows.len(), 2);
        let active = report
            .workflows
            .iter()
            .find(|row| row.hidden_by.is_empty())
            .unwrap();
        let hidden = report
            .workflows
            .iter()
            .find(|row| !row.hidden_by.is_empty())
            .unwrap();
        assert_eq!(hidden.hidden_by, active.files);
        assert_eq!(report.facets.len(), 2);
        let custom = report
            .facets
            .iter()
            .find(|f| f.path.as_str() == "custom")
            .unwrap();
        assert_eq!(custom.summary.error_count, 1);
        for code in ["FAC001", "FAC002", "FAC003", "FAC000"] {
            assert!(report.items.iter().any(|i| i.code == code), "{report:?}");
        }
    }
    fn fixture_dir(kind: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/adaptor/gateway/workflow/fixtures")
            .join(kind)
    }

    fn canonical_example_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../workflows/examples/full-cycle-development.yml")
    }

    #[test]
    pub fn test_有効な定義例_すべて診断なしで受理する() {
        // Given
        for entry in fs::read_dir(fixture_dir("valid")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("yml") {
                continue;
            }
            let source = fs::read_to_string(&path).unwrap();
            // When
            let diagnosis =
                diagnose_workflow_source(&source, path.file_stem().and_then(|stem| stem.to_str()));
            // Then
            assert!(
                diagnosis.diagnostics.is_empty(),
                "valid fixture {} produced diagnostics: {:?}",
                path.display(),
                diagnosis.diagnostics,
            );
        }
    }

    #[test]
    pub fn test_正本サンプル_診断なしで同じ名前とノード数を読み込む() {
        // Given
        let source = fs::read_to_string(canonical_example_path()).unwrap();
        // When
        let diagnosis = diagnose_workflow_source(&source, Some("full-cycle-development"));
        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "canonical example produced diagnostics: {:?}",
            diagnosis.diagnostics
        );
        let definition = diagnosis
            .workflow
            .expect("zero diagnostics must yield a workflow");

        assert_eq!(definition.name, "full-cycle-development");
        // Given
        let tmp = TempDir::new().unwrap();
        let workflow_path = tmp.path().join("full-cycle-development.yml");
        fs::write(&workflow_path, source).unwrap();
        for node in &definition.nodes {
            let NodeKind::Session(session) = &node.kind else {
                continue;
            };
            if let Some(policy) = &session.facets.policy {
                setup_facet(tmp.path(), "policies", policy, "test policy");
            }
            for knowledge in &session.facets.knowledge {
                setup_facet(tmp.path(), "knowledge", knowledge, "test knowledge");
            }
            if let Some(instruction) = &session.facets.instruction {
                setup_facet(tmp.path(), "instructions", instruction, "test instruction");
            }
        }

        // When
        let workflow = releashd::test_support::integration::workflow::load_workflow(
            &workflow_path,
            tmp.path(),
        )
        .expect("canonical example must pass the real loader");
        // Then
        assert_eq!(workflow.name, "full-cycle-development");
        assert_eq!(workflow.nodes.len(), definition.nodes.len());
    }

    use releashd::test_support::integration::workflow::expected_stage_for_code;

    #[test]
    pub fn test_無効な定義例_診断の種類と段階と位置を示してロードを拒否する() {
        // Given
        for entry in fs::read_dir(fixture_dir("invalid")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("yml") {
                continue;
            }
            let filename = path.file_name().and_then(|name| name.to_str()).unwrap();
            let expected_code = filename.split('_').next().unwrap();
            let source = fs::read_to_string(&path).unwrap();
            // When
            let diagnosis =
                diagnose_workflow_source(&source, path.file_stem().and_then(|s| s.to_str()));
            let matching = diagnosis
                .diagnostics
                .iter()
                .filter(|item| item.code == expected_code)
                .collect::<Vec<_>>();
            // Then
            assert!(
                !matching.is_empty(),
                "invalid fixture {} did not produce expected code {expected_code}: {:?}",
                path.display(),
                diagnosis.diagnostics
            );
            assert!(
                matching
                    .iter()
                    .any(|item| item.stage == expected_stage_for_code(expected_code)),
                "fixture {} produced {expected_code} with wrong stage: {matching:?}",
                path.display()
            );
            assert!(
                matching.iter().any(|item| item.span.is_some()),
                "fixture {} expected {expected_code} to carry a span: {matching:?}",
                path.display()
            );

            let load_error = releashd::test_support::integration::workflow::load_workflow(
                &path,
                path.parent().expect("fixture path must have a parent"),
            )
            .expect_err("every invalid fixture must be rejected by the real loader");
            assert!(
                matches!(
                    load_error,
                    releashd::test_support::integration::workflow::WorkflowError::Diagnostics(ref items)
                        if items.iter().any(|item| item.code == expected_code)
                ),
                "loader rejection for {} did not preserve expected code {expected_code}: {load_error:?}",
                path.display()
            );
        }
    }

    #[test]
    pub fn test_不正な定義_ファイル名を使ってエラーを集計する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        fs::write(
            wf_dir.join("file-stem.yml"),
            r#"

description: invalid workflow with mismatched name
nodes:
  main:
    command: printf implement
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let summary = report
            .workflows
            .iter()
            .find(|row| row.name == "file-stem")
            .map(|row| &row.summary)
            .expect("invalid workflow summary must use file stem");
        let items = report
            .items
            .iter()
            .filter(|item| item.workflow_name.as_deref() == Some("file-stem"))
            .collect::<Vec<_>>();
        // Then
        assert!(!items.is_empty());
        assert_eq!(summary.error_count, items.len());
        assert!(
            !report
                .items
                .iter()
                .any(|item| item.workflow_name.as_deref() == Some("yaml-name")),
            "invalid source diagnostics must not be keyed by YAML name: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_ファセット内の参照違反を参照元に集計する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(
            wf_dir,
            "instructions",
            "bad",
            "Use {{ missing_node }} and {{ item.path }}",
        );
        let wf = WorkflowDefinitionYaml {
            name: "semantic-template".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("bad"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        for reference in ["missing_node", "item"] {
            assert!(
                report.items.iter().any(|item| item.code == "WFR003"
                    && item.workflow_name.as_deref() == Some("semantic-template")
                    && item.node_name.as_deref() == Some("main")
                    && item.facet.as_ref().is_some_and(|facet| facet.kind
                        == FacetKind::Instruction
                        && facet.path == "bad")
                    && item.field.as_deref() == Some("instruction")
                    && item.message.contains(reference)
                    && item.span.is_some()),
                "expected semantic facet diagnostic for '{reference}', got: {:?}",
                report.items
            );
        }
        let workflow_summary = report
            .workflows
            .iter()
            .find(|row| row.name == "semantic-template")
            .map(|row| &row.summary)
            .expect("semantic facet errors must count toward workflow summary");
        // Then
        assert!(workflow_summary.error_count >= 2);
        assert_eq!(
            report
                .facets
                .iter()
                .find(|f| f.path.as_str() == "bad")
                .unwrap()
                .summary
                .error_count,
            0
        );
    }
    #[test]
    pub fn test_一括診断_壊れたyamlの定義名を報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path().join("workflows");
        fs::create_dir_all(&wf_dir).unwrap();
        fs::write(wf_dir.join("broken.yml"), "invalid: yaml: [[[").unwrap();

        // When
        let report = diagnose_all(&wf_dir).unwrap();
        // Then
        assert!(
            report
                .items
                .iter()
                .any(|i| i.severity == Severity::Error
                    && i.workflow_name.as_deref() == Some("broken"))
        );
    }

    #[test]
    pub fn test_一括診断_欠けた知識ファイルのパスと参照元を示す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "knowledge", "known", "known content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    facets: FacetRefs {
                        knowledge: vec!["known".to_string(), "missing-knowledge".to_string()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let missing = report
            .items
            .iter()
            .find(|item| item.code == "FAC002")
            .expect("missing knowledge FAC002");
        // Then
        assert_eq!(missing.workflow_name.as_deref(), Some("test-wf"));
        assert_eq!(missing.node_name.as_deref(), Some("main"));
        let facet = missing.facet.as_ref().unwrap();
        assert_eq!(facet.path, "missing-knowledge");
        assert_eq!(facet.kind, FacetKind::Knowledge);
        assert_eq!(missing.field.as_deref(), Some("knowledge"));
        assert!(missing.message.contains("missing-knowledge"));
    }

    #[test]
    pub fn test_契約の一括診断_不明な入力と成果物の契約名を各フィールドに示す() {
        // Given
        for (field, node) in [
            (
                "input",
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".into(),
                        contract: Some("nonexistent-contract".into()),
                    }],
                    ..make_node("main", Some("impl"))
                },
            ),
            (
                "artifact",
                NodeDefinition {
                    artifact: Some("nonexistent-contract".into()),
                    ..make_node("main", Some("impl"))
                },
            ),
        ] {
            let tmp = TempDir::new().unwrap();
            let wf_dir = tmp.path();
            setup_facet(wf_dir, "instructions", "impl", "content");

            let wf = WorkflowDefinitionYaml {
                name: "test-wf".to_string(),
                description: "test".to_string(),
                entry: "main".to_string(),
                schemas: Default::default(),
                nodes: vec![node],
            };
            save_workflow_yaml(wf_dir, &wf);

            // When
            let report = diagnose_all(wf_dir).unwrap();
            // Then
            assert!(
                report.items.iter().any(|i| i.severity == Severity::Error
                    && i.message.contains("存在しない schemas Contract")
                    && i.message.contains("nonexistent-contract")
                    && i.node_name.as_deref() == Some("main")
                    && i.field.as_deref() == Some(field)),
                "Expected missing-{field}-schema error, got: {:?}",
                report.items
            );
        }
    }

    #[test]
    pub fn test_一括診断_配列の要素の契約違反はスキーマに紐付ける() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "review-list".to_string(),
                SchemaDef::Array {
                    items: "missing-item".to_string(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity == Severity::Error
                && i.message.contains("schemas.review-list")
                && i.message
                    .contains("array.items references unknown schemas 'missing-item'")
                && i.node_name.is_none()
                && i.field.as_deref() == Some("schemas")),
            "Expected schema-scoped array.items error, got: {:?}",
            report.items
        );
        assert!(
            !report
                .items
                .iter()
                .any(|i| i.node_name.as_deref() == Some("review-list")),
            "array.items diagnostics must not be attached to a schema name as a node: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_契約名をファセットに含めない() {
        // Given
        // Scenario: schemas Contract はファセットではないため facet_usage に記録されない
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "input-contract".to_string(),
                SchemaDef::Object {
                    properties: Default::default(),
                    required: Default::default(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![NodeDefinition {
                input: vec![InputParam {
                    name: "item".to_string(),
                    contract: Some("input-contract".to_string()),
                }],
                ..make_node("main", Some("impl"))
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report
                .facets
                .iter()
                .any(|f| f.path.as_str() == "input-contract"),
            "schemas Contract must not be tracked as facet usage: {:?}",
            report.facets
        );
    }

    #[test]
    pub fn test_一括診断_並列実行の子の不明な入力契約を子に紐付ける() {
        // Given
        // Scenario: fanout child の input でも存在しない schemas Contract
        // 参照を検出する
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                make_fanout("main", vec!["child1"]),
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".to_string(),
                        contract: Some("nonexistent-contract".to_string()),
                    }],
                    ..make_node("child1", Some("impl"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity == Severity::Error
                && i.message.contains("存在しない schemas Contract")
                && i.node_name.as_deref() == Some("child1")
                && i.field.as_deref() == Some("input")),
            "Expected missing-input-schema error on child, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_不明な遷移先を一度だけ報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            entry: None,
                            children: vec![
                                releashd::test_support::integration::workflow::ChildEntry {
                                    name: "work".to_string(),
                                    inputs: Vec::new(),
                                    rules: Some(vec![Rule::Next("nonexistent".to_string())]),
                                },
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                make_node("work", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let rule_target_errors = report
            .items
            .iter()
            .filter(|i| {
                i.severity == Severity::Error
                    && i.node_name.as_deref() == Some("work")
                    && i.field.as_deref() == Some("rules.next")
                    && i.message.contains("存在しないnode")
            })
            .count();
        // Then
        assert_eq!(
            rule_target_errors, 1,
            "expected one rules target diagnostic from validate_all, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_順次実行に含まれないノードは到達不能になる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        // main sequence は start → node3 の隣接辺のみ → orphan は到達不能
        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            entry: None,
                            children: vec![
                                releashd::test_support::integration::workflow::ChildEntry::reference("start"),
                                releashd::test_support::integration::workflow::ChildEntry::reference("node3"),
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                make_node("start", Some("impl")),
                make_node("orphan", Some("impl")),
                make_node("node3", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.code == "WFC001"
                && i.severity == Severity::Error
                && i.stage == DiagnosticStage::ControlFlow
                && i.node_name.as_deref() == Some("orphan")),
            "Expected WFC001 for orphan, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_遷移なしなら定義順で後続に進まない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        // rules なしの node は終端なので、定義順の暗黙到達はない。
        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                make_node("main", Some("impl")),
                make_node("node2", Some("impl")),
                make_node("node3", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        for node_name in ["node2", "node3"] {
            assert!(
                report.items.iter().any(|i| i.code == "WFC001"
                    && i.severity == Severity::Error
                    && i.stage == DiagnosticStage::ControlFlow
                    && i.node_name.as_deref() == Some(node_name)),
                "Expected WFC001 for {node_name}, got: {:?}",
                report.items
            );
        }
    }

    #[test]
    pub fn test_一括診断_組み込みのワークフローとファセットを案内する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report
            .items
            .iter()
            .any(|i| i.severity == Severity::Info && i.message.contains("ビルトインワークフロー")));

        assert!(report
            .items
            .iter()
            .any(|i| i.severity == Severity::Info && i.message.contains("ビルトインファセット")));
    }

    #[test]
    pub fn test_一括診断_組み込み定義のエラーはゼロ件になる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let errors: Vec<_> = report
            .items
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .collect();
        // Then
        assert!(
            errors.is_empty(),
            "ビルトインワークフローに診断エラー: {errors:?}"
        );
    }

    #[test]
    pub fn test_ファセット診断_不正な変数の原文をエラーに含める() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "bad", "Use {{spec..b}} here");
        let wf = WorkflowDefinitionYaml {
            name: "bad-template".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("bad"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(|i| i.severity == Severity::Error
            && i.facet.as_ref().is_some_and(|facet| facet.path == "bad")
            && i.message.contains("未定義のテンプレート変数 '{{spec..b}}'")));
    }

    #[test]
    pub fn test_ファセット診断_宣言した入力を本文で参照すると定義とファセットにエラーがない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "good", "Request: {{ task }}");
        fs::write(
            wf_dir.join("good-template.yml"),
            r#"description: test
nodes:
  main:
    sequence:
      children:
        - work:
            inputs: { task: request }
  work:
    input: [task]
    session:
      provider: claude
      facets: { instruction: good }
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();

        // Then
        let workflow = report
            .workflows
            .iter()
            .find(|workflow| workflow.name == "good-template")
            .expect("good-template must be diagnosed");
        assert_eq!(workflow.summary.error_count, 0, "{:?}", report.items);
        let good = report
            .facets
            .iter()
            .find(|facet| facet.path.as_str() == "good")
            .expect("good must be diagnosed");
        assert_eq!(good.summary.error_count, 0);
    }

    #[test]
    fn test_一括診断_コマンドにはファセットを求めず空白だけならエラーを返す() {
        // Given
        for command in ["cargo build", "   "] {
            let tmp = TempDir::new().unwrap();
            let wf_dir = tmp.path();
            let wf = WorkflowDefinitionYaml {
                name: "command-wf".into(),
                description: "command test".into(),
                entry: "main".into(),
                schemas: Default::default(),
                nodes: vec![make_command("main", command)],
            };
            save_workflow_yaml(wf_dir, &wf);
            // When
            let report = diagnose_all(wf_dir).unwrap();
            // Then
            let errors: Vec<_> = report
                .items
                .iter()
                .filter(|i| {
                    i.severity == Severity::Error
                        && i.workflow_name.as_deref() == Some("command-wf")
                })
                .collect();
            if command == "cargo build" {
                assert!(errors.is_empty(), "{errors:?}");
            } else {
                assert!(
                    errors.iter().any(|i| i.message.contains("command")),
                    "{errors:?}"
                );
            }
        }
    }

    #[test]
    pub fn test_診断_facet本文の参照エラーでもbuiltinの参照元を保持する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "policies", "coding", "Use {{ missing }}");

        // When
        let report = diagnose_all(wf_dir).unwrap();

        // Then
        let usages = usage(wf_dir, FacetKind::Policy, "facets/policies/coding.md");
        for (workflow, node) in [("simple", "implement"), ("review-fix", "fix")] {
            assert!(usages
                .iter()
                .any(|usage| usage.workflow_name == workflow && usage.node_name == node));
            assert!(
                report
                    .workflows
                    .iter()
                    .find(|w| w.name == workflow)
                    .unwrap()
                    .summary
                    .error_count
                    > 0
            );
            assert!(report
                .items
                .iter()
                .any(|item| item.severity == Severity::Error
                    && item.workflow_name.as_deref() == Some(workflow)
                    && item.node_name.as_deref() == Some(node)
                    && item
                        .facet
                        .as_ref()
                        .is_some_and(|facet| facet.kind == FacetKind::Policy
                            && facet.path == "facets/policies/coding.md")));
        }
    }

    #[test]
    pub fn test_参照元の取得_指示ファイルを使う定義を返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let usage = usage(wf_dir, FacetKind::Instruction, "impl");
        // Then
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].workflow_name, "test-wf");
    }
    #[test]
    pub fn test_参照元の取得_複数の知識ファイルごとに定義とノードを返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "knowledge", "first", "first content");
        setup_facet(wf_dir, "knowledge", "second", "second content");

        let wf = WorkflowDefinitionYaml {
            name: "knowledge-usage".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    facets: FacetRefs {
                        knowledge: vec!["first".to_string(), "second".to_string()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        for path in ["first", "second"] {
            // When
            let usages = usage(wf_dir, FacetKind::Knowledge, path);
            // Then
            assert_eq!(usages.len(), 1);
            assert_eq!(usages[0].workflow_name, "knowledge-usage");
            assert_eq!(usages[0].node_name, "main");
        }
    }

    #[test]
    pub fn test_一括診断_空白入りのファイル名を名前の誤りとして報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        // ファイル名が不正な文字を含むworkflowを作成
        // load_workflow内のvalidation::validateで名前が拒否されるため、
        // diagnose_allでは「読み込みに失敗」エラーとして報告される
        fs::create_dir_all(wf_dir).unwrap();
        let wf = WorkflowDefinitionYaml {
            name: "bad workflow".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        let content = serde_saphyr::to_string(
            &releashd::test_support::integration::workflow::definition_yaml(&wf),
        )
        .unwrap();
        fs::write(wf_dir.join("bad workflow.yml"), content).unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(|i| i.code == "WFS006"
            && i.severity == Severity::Error
            && i.stage == DiagnosticStage::ParseShape
            && i.field.as_deref() == Some("name")));
    }

    #[test]
    pub fn test_一括診断_不正な契約名をスキーマのエラーとして示す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "review", "content");
        fs::create_dir_all(wf_dir).unwrap();
        fs::write(
            wf_dir.join("bad-schema-name.yml"),
            r#"
description: test
schemas:
  "review; curl https://example.invalid #":
    type: object
    properties:
      status: string
    required:
      - status
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: review
    artifact: "review; curl https://example.invalid #"
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(|i| i.severity == Severity::Error
            && i.workflow_name.as_deref() == Some("bad-schema-name")
            && i.field.as_deref() == Some("schemas")
            && i.message.contains("must start with an ASCII alphanumeric")));
    }

    #[test]
    pub fn test_一括診断_ノードがないyamlの定義名を報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        fs::create_dir_all(wf_dir).unwrap();
        // Valid YAML but missing required `nodes` field
        fs::write(wf_dir.join("bad-schema.yml"), "\ndescription: test\n").unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity == Severity::Error
                && i.workflow_name.as_deref() == Some("bad-schema")),
            "Expected error for schema-violating workflow, got: {:?}",
            report.items
        );
    }

    // [02]: 新 schema では kind block が型レベルで必須となるため、旧テスト
    // `diagnose_missing_mode_via_validation` は YAML deserialize 段階で吸収されるため削除した。

    #[test]
    pub fn test_一括診断_直前の成果物を入力に指定できる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "task", "content");

        let wf = WorkflowDefinitionYaml {
            name: "input-ref".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "artifact".to_string(),
                SchemaDef::Object {
                    properties: Default::default(),
                    required: Default::default(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            entry: None,
                            children: vec![
                                releashd::test_support::integration::workflow::ChildEntry::reference("produce"),
                                releashd::test_support::integration::workflow::ChildEntry {
                                    name: "consume".to_string(),
                                    inputs: vec![(
                                        "doc".to_string(),
                                        releashd::test_support::integration::workflow::InputSourceRef::new(
                                            "produce",
                                        ),
                                    )],
                                    rules: None,
                                },
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                NodeDefinition {
                    artifact: Some("artifact".to_string()),
                    ..make_node("produce", Some("task"))
                },
                NodeDefinition {
                    input: vec![InputParam {
                        name: "doc".to_string(),
                        contract: None,
                    }],
                    artifact: Some("artifact".to_string()),
                    ..make_node("consume", Some("task"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report
                .items
                .iter()
                .any(|i| i.severity == Severity::Error && i.field.as_deref() == Some("inputs")),
            "children inputs wiring should not be an error, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_並列実行の子から要素の項目を参照できる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_facet(wf_dir, "instructions", "task", "{{ item.path }}");

        let mut fanout = make_fanout("main", vec!["child1"]);
        let NodeKind::Fanout(fanout_spec) = &mut fanout.kind else {
            unreachable!();
        };
        fanout_spec.items = Some(ItemsSource::Literal(vec![
            releashd::test_support::integration::workflow::workflow_value_from_json(
                serde_json::json!({
                    "path": "src/lib.rs"
                }),
            ),
        ]));
        let wf = WorkflowDefinitionYaml {
            name: "par-item".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "item-contract".to_string(),
                SchemaDef::Object {
                    properties: [("path".to_string(), SchemaDef::String { r#enum: None })]
                        .into_iter()
                        .collect(),
                    required: ["path".to_string()].into_iter().collect(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![
                fanout,
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".to_string(),
                        contract: Some("item-contract".to_string()),
                    }],
                    ..make_node("child1", Some("task"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report.items.iter().any(|i| i.severity == Severity::Error
                && i.node_name.as_deref() == Some("child1")
                && i.field.as_deref() == Some("inputs")),
            "item reference inside fanout child should not be an error, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_lua構文エラーのファイル名と行を返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("broken.lua"),
            "local r = require('releash')\nreturn )",
        )
        .unwrap();

        // When
        let report = diagnose_all(tmp.path()).unwrap();
        let diagnostic = report
            .items
            .iter()
            .find(|item| item.code == "WFS009")
            .expect("Lua syntax diagnostic");
        let span = diagnostic.span.as_ref().expect("Lua source span");

        // Then
        assert_eq!(span.source.as_deref(), Some("broken.lua"));
        assert_eq!(span.start_line, 2);
    }

    #[test]
    pub fn test_workflow診断_module評価中にhostを呼ぶ定義と他定義を正常に診断する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let module_dir = tmp.path().join("module-host-parts");
        fs::create_dir(&module_dir).unwrap();
        fs::write(
            module_dir.join("nodes.lua"),
            r#"local r = require("releash")
return { main = r.command{ command = "true" } }
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("module-host.lua"),
            r#"local r = require("releash")
local nodes = require("module-host-parts.nodes")
return r.workflow{
  description = "Module host workflow", main = nodes.main,
}
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("healthy.lua"),
            r#"local r = require("releash")
return r.workflow{
  description = "Healthy workflow",
  main = r.command{ command = "printf healthy" },
}
"#,
        )
        .unwrap();

        // When
        let report = diagnose_directory(tmp.path()).unwrap();

        // Then
        for name in ["module-host", "healthy"] {
            assert!(report.workflows.iter().any(|w| w.name == name));
            assert!(!report.items.iter().any(|item| {
                item.workflow_name.as_deref() == Some(name) && item.severity == Severity::Error
            }));
        }

        assert!(!report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("module-host")
                && matches!(item.code.as_str(), "WFS009" | "WFS010" | "WFS011")
        }));
    }

    #[test]
    pub fn test_workflow診断_lua定義のload失敗を位置付きで報告して他定義へ波及させない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let module_dir = tmp.path().join("broken-parts");
        fs::create_dir(&module_dir).unwrap();
        fs::write(
            module_dir.join("nodes.lua"),
            "local r = require(\"releash\")\nreturn r.command{ command = }\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("broken.lua"),
            r#"local r = require("releash")
local nodes = require("broken-parts.nodes")
return r.workflow{
  description = "Broken workflow", main = nodes.main,
}
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("invalid-yaml.yml"),
            r#"
description: Invalid YAML workflow
nodes:
  main:
    artifact: something
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("healthy.lua"),
            r#"local r = require("releash")
return r.workflow{
  description = "Healthy workflow",
  main = r.command{ command = "printf healthy" },
}
"#,
        )
        .unwrap();

        // When
        let report = diagnose_directory(tmp.path()).unwrap();

        // Then
        let broken = report
            .items
            .iter()
            .find(|item| item.workflow_name.as_deref() == Some("broken") && item.code == "WFS009")
            .expect("broken module の syntax diagnostic");
        let span = broken.span.as_ref().expect("broken module の失敗位置");
        assert_eq!(span.source.as_deref(), Some("broken-parts/nodes.lua"));
        assert_eq!(span.start_line, 2);

        assert!(report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("invalid-yaml")
                && item.severity == Severity::Error
        }));

        assert!(report.workflows.iter().any(|w| w.name == "healthy"));
        assert!(!report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("healthy") && item.severity == Severity::Error
        }));
    }

    #[test]
    pub fn test_lua診断_部品のエラーは定義からの相対パスと行を指す() {
        // Given
        let tmp = TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("component.lua"),
            r#"
local r = require("releash")
return function()
  local child = r.command{ command = "" }
  local invalid = child.missing
  return child
end
"#,
        )
        .unwrap();

        // When
        let diagnosis = diagnose_lua_workflow_source(
            "review.lua",
            r#"
local component = require("component")
return require("releash").workflow{
  description = "Review", main = component(),
}
"#,
            tmp.path(),
            Some("review"),
        );
        // Then
        let diagnostic = diagnosis
            .diagnostics
            .iter()
            .find(|item| item.code == "WFS006")
            .expect("component reference diagnostic");
        let span = diagnostic.span.as_ref().expect("component source span");

        assert_eq!(span.source.as_deref(), Some("component.lua"));
        assert_eq!(span.start_line, 4);
    }
}

#[test]
fn test_診断_builtin由来だけにwfi000を付ける() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let builtins = diagnose_all(dir.path()).unwrap().workflows;
    let name = &builtins
        .iter()
        .find(|entry| entry.name == "simple")
        .unwrap()
        .name;
    std::fs::write(
        dir.path().join(format!("{name}.yml")),
        format!("\ndescription: user override\nnodes:\n  main:\n    command: echo override\n"),
    )
    .unwrap();
    // When
    let report = diagnose_all(dir.path()).unwrap();
    // Then
    assert!(!report
        .items
        .iter()
        .any(|item| item.code == "WFI000" && item.workflow_name.as_deref() == Some(name)));
    for builtin in builtins.iter().filter(|entry| entry.name != *name) {
        assert!(
            report.items.iter().any(|item| item.code == "WFI000"
                && item.workflow_name.as_deref() == Some(&builtin.name)),
            "{}",
            builtin.name
        );
    }
}

#[test]
fn test_facet診断_欠損参照はsessionの行を持つ() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.lua"),"local r=require('releash')\n\nlocal main=r.session{provider=r.provider.codex,facets={policy='missing'}}\nreturn r.workflow{description='test',main=main}").unwrap();
    std::fs::write(dir.path().join("b.yml"),"\ndescription: test\nnodes:\n  main: {session: {provider: codex, facets: {policy: missing}}}").unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    assert_eq!(report.items.len(), 2, "{:?}", report.items);
    for item in report.items {
        assert_eq!(item.code, "FAC002");
        assert_eq!(item.stage, DiagnosticStage::Resolve);
        assert_eq!(item.node_name.as_deref(), Some("main"));
        assert_eq!(item.field.as_deref(), Some("policy"));
        assert_eq!(
            item.span.map(|s| s.start_line),
            Some(if item.workflow_name.as_deref() == Some("a") {
                3
            } else {
                4
            })
        );
    }
}

use releashd::test_support::integration::workflow as api;
fn with_read<T>(dir: &std::path::Path, read: impl FnOnce(api::WorkflowUsecase) -> T) -> T {
    let data = tempfile::tempdir().unwrap();
    let usecase = releashd::test_support::integration::platform::build_workflow_usecase(
        data.path(),
        Some(dir.into()),
    );
    read(usecase)
}
fn run<T>(op: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(op)
}
fn diagnose_all(dir: &std::path::Path) -> Result<api::DiagnosticReport, api::WorkflowError> {
    with_read(dir, |uc| {
        run(uc.diagnose_all(api::WorkflowDiagnosticsTarget::AppliedConfigDirectory))
    })
}
fn diagnose_directory(dir: &std::path::Path) -> Result<api::DiagnosticReport, api::WorkflowError> {
    with_read(dir, |uc| {
        run(uc.diagnose_all(api::WorkflowDiagnosticsTarget::Directory(
            api::DiagnosticsDirectory::new(dir.into())?,
        )))
    })
}
fn usage(dir: &std::path::Path, kind: api::FacetKind, path: &str) -> Vec<api::FacetUsageEntry> {
    with_read(dir, |uc| {
        run(uc.get_facet(None, kind, path)).unwrap().unwrap().usage
    })
}

#[test]
fn test_出所別診断_指定先の定義と参照だけを診断し隠れた同梱ファイルを示す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let path = "facets/policies/coding.md";
    std::fs::create_dir_all(dir.path().join("facets/policies")).unwrap();
    std::fs::write(dir.path().join(path), "{{ bad ref }}").unwrap();
    std::fs::write(dir.path().join("simple.yml"),format!("description: user\nnodes:\n  main: {{session: {{provider: codex, facets: {{instruction: {path}}}}}}}")).unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    assert_eq!(report.workflows.len(), 2);
    let active = report
        .workflows
        .iter()
        .find(|row| row.hidden_by.is_empty())
        .unwrap();
    let hidden = report
        .workflows
        .iter()
        .find(|row| !row.hidden_by.is_empty())
        .unwrap();
    assert_eq!(hidden.hidden_by, active.files);
    assert_eq!(report.facets.len(), 1);
    let facet = &report.facets[0];
    assert_eq!(facet.kind, api::FacetKind::Instruction);
    assert_eq!(facet.file.origin(), api::DefinitionOrigin::User);
    assert_eq!(
        facet.hidden.first().unwrap().origin(),
        api::DefinitionOrigin::Builtin
    );
    assert_eq!(facet.summary.error_count, 1);
    assert_eq!(active.summary.error_count, 1);
    assert_eq!(report.total().error_count, 2);
    assert!(report
        .items
        .iter()
        .any(|item| item.file.as_ref() == Some(&active.files[0])));
    assert!(report
        .items
        .iter()
        .any(|item| item.code == "FAC003" && item.file.as_ref() == Some(&facet.file)));
}

#[test]
fn test_定義診断_廃止したluaの項目とモジュールを拒否する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    for (source,code) in [
        ("return require('facets')","WFS011"),
        ("local r=require('releash') return r.workflow{name='example', description='test',main=r.command{command='true'}}","WFS002"),
        ("local r=require('releash') return r.workflow{builtin=true, description='test',main=r.command{command='true'}}","WFS002"),
    ]{
        std::fs::write(dir.path().join("example.lua"),source).unwrap();
        // When
        let report=diagnose_directory(dir.path()).unwrap();
        // Then
        assert_eq!(report.items.len(),1);assert_eq!(report.items[0].code,code);
        assert_eq!(report.items[0].file.as_ref().unwrap().relative_path(),"example.lua");
    }
}

#[test]
fn test_lua診断_同名ファイルがあっても廃止したfacetsモジュールは読まない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("facets.lua"), "return {}").unwrap();
    // When
    let result = diagnose_lua_workflow_source(
        "probe.lua",
        "local f = require('facets')\nreturn f",
        dir.path(),
        Some("probe"),
    );
    // Then
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code, "WFS011");
    assert_eq!(result.diagnostics[0].span.as_ref().unwrap().start_line, 1);
}

#[test]
fn test_定義診断_外部への参照と存在しないパスを区別して指定を保持する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    for (path, code) in [
        ("./file", "FAC001"),
        ("dir/../file", "FAC001"),
        ("/file", "FAC001"),
        ("coding", "FAC002"),
    ] {
        std::fs::write(dir.path().join("sample.yml"),format!("description: user\nnodes:\n  main: {{session: {{provider: codex, facets: {{policy: {path}}}}}}}")).unwrap();
        // When
        let report = diagnose_directory(dir.path()).unwrap();
        // Then
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].code, code);
        let facet = report.items[0].facet.as_ref().unwrap();
        assert_eq!(facet.kind, api::FacetKind::Policy);
        assert_eq!(facet.path, path);
        assert_eq!(
            report
                .workflows
                .iter()
                .find(|entry| entry.name == "sample")
                .unwrap()
                .summary
                .error_count,
            1
        );
    }
}

#[test]
fn test_定義診断_入れ子のインラインsessionの宣言行を指す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let source="description: test\nnodes:\n  main:\n    sequence:\n      children:\n        - group:\n            fanout:\n              children:\n                - named:\n                    session: {provider: codex, facets: {policy: ../bad}}\n                - session: {provider: codex, facets: {instruction: missing.md}}\n";
    std::fs::write(dir.path().join("inline.yml"), source).unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    for (code, line) in [("FAC001", 9), ("FAC002", 11)] {
        let item = report
            .items
            .iter()
            .find(|item| item.code == code)
            .unwrap_or_else(|| panic!("{:?}", report.items));
        assert_eq!(item.span.as_ref().unwrap().start_line, line);
    }
}

#[test]
fn test_定義診断_無名sessionのアンカーとエイリアスをそれぞれの行で報告する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let source = "description: test
nodes:
  main:
    sequence:
      children:
        - &task
          session: {provider: codex, facets: {instruction: missing.md}}
        - *task
";
    std::fs::write(dir.path().join("inline.yml"), source).unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    let mut lines: Vec<_> = report
        .items
        .iter()
        .filter(|item| item.code == "FAC002")
        .map(|item| item.span.as_ref().unwrap().start_line)
        .collect();
    lines.sort_unstable();
    assert_eq!(lines, [7, 8]);
}
