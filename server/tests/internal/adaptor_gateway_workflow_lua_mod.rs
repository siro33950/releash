use releashd::test_support::integration::platform::evaluate;
use releashd::test_support::integration::platform::LuaData;
use releashd::test_support::integration::platform::LuaEvaluationRequest;
use releashd::test_support::integration::platform::LuaHost;
use releashd::test_support::integration::platform::LuaLimits;
use releashd::test_support::integration::platform::LuaSourceLocation;
use releashd::test_support::integration::platform::LuaTableData;
use releashd::test_support::integration::platform::LuaTableKey;
use releashd::test_support::integration::workflow::handle;
use releashd::test_support::integration::workflow::load_lua_workflow;
use releashd::test_support::integration::workflow::test_handle_index;
use releashd::test_support::integration::workflow::LuaWorkflowDefinition;
use releashd::test_support::integration::workflow::LuaWorkflowError;
use releashd::test_support::integration::workflow::Predicate;
use releashd::test_support::integration::workflow::RuleDraft;
use releashd::test_support::integration::workflow::SourceDraft;
use releashd::test_support::integration::workflow::SourceRoot;
use releashd::test_support::integration::workflow::WorkflowLuaHost;
use releashd::test_support::integration::workflow::FN_ALL;
use releashd::test_support::integration::workflow::FN_ANY;
use releashd::test_support::integration::workflow::FN_WHEN;
use releashd::test_support::integration::workflow::HANDLE_CHILD;
use releashd::test_support::integration::workflow::HANDLE_NODE;
use releashd::test_support::integration::workflow::HANDLE_PREDICATE;
use releashd::test_support::integration::workflow::HANDLE_RULE;
use releashd::test_support::integration::workflow::HANDLE_SOURCE;
use releashd::test_support::integration::workflow::MAX_HOST_ARENA_ENTRIES;

fn load_unconsumed_source(source: &str) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    let directory = tempfile::tempdir().unwrap();
    load_lua_workflow("review.lua", source, directory.path())
}

#[test]
pub fn test_lua未消費参照_sequenceのchildの予約fieldを受理する() {
    // Given
    let source = r#"local r = require('releash')
local c = r.command{ name = 'check', command = 'true' }
local s = r.sequence{ children = { r.child{ node = c } } }
local ref = s.check.ok
return r.workflow{ name = 'example', description = 'example', main = s }
"#;

    // When
    let loaded = load_unconsumed_source(source).unwrap();

    // Then
    releashd::test_support::integration::workflow::validate(&loaded.workflow).unwrap();
}

#[test]
pub fn test_lua未消費参照_入れ子のsequenceとartifactの多段fieldを受理する() {
    // Given
    let source = r#"local r = require('releash')
local result = r.schema.object{ properties = {
  nested = r.schema.object{ properties = { passed = r.schema.boolean() } },
} }
local c = r.command{ name = 'check', command = 'true', artifact = result }
local s = r.sequence{ name = 'part', children = { r.child{ node = c } } }
local main = r.sequence{ children = { r.child{ node = s } } }
local ref = main.part.check.nested.passed
return r.workflow{ name = 'example', description = 'example', main = main }
"#;

    // When
    let loaded = load_unconsumed_source(source).unwrap();

    // Then
    releashd::test_support::integration::workflow::validate(&loaded.workflow).unwrap();
}

#[test]
pub fn test_lua未消費参照_sequenceの未使用のfieldは定義に含めない() {
    // Given
    for path in ["s.missing.ok", "s.check.missing", "s.check.ok.missing"] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', command = 'true' }}
local s = r.sequence{{ children = {{ r.child{{ node = c }} }} }}
local ref = {path}
return r.workflow{{ name = 'example', description = 'example', main = s }}
"#
        );

        // When
        let loaded = load_unconsumed_source(&source).unwrap();
        // Then
        assert_eq!(loaded.workflow.nodes.len(), 2);
    }
}

#[test]
pub fn test_lua未消費参照_mainから到達しないdraftは検証しない() {
    // Given
    let source = r#"local r = require('releash')
local draft = r.command{ name = 'draft', command = 'true' }
local ref = draft.missing
return r.workflow{ name = 'example', description = 'example', main = r.command{ command = 'true' } }
"#;

    // When
    let loaded = load_unconsumed_source(source).unwrap();

    // Then
    assert_eq!(loaded.workflow.nodes.len(), 1);
    releashd::test_support::integration::workflow::validate(&loaded.workflow).unwrap();
}

#[test]
pub fn test_lua未消費参照_fanoutのchildの未配線参照を従来どおり受理する() {
    // Given
    let source = r#"local r = require('releash')
local c = r.command{ name = 'check', command = 'true' }
local ref = c.ok
return r.workflow{ name = 'example', description = 'example', main = r.fanout{ children = { r.child{ node = c } } } }
"#;

    // When
    let loaded = load_unconsumed_source(source).unwrap();

    // Then
    releashd::test_support::integration::workflow::validate(&loaded.workflow).unwrap();
}

#[test]
pub fn test_lua未消費参照_未使用のinputは定義に含めない() {
    // Given
    for (contract, field) in [
        (
            ", r.schema.object{ properties = { valid = r.schema.boolean() } }",
            "valid",
        ),
        (
            ", r.schema.object{ properties = { valid = r.schema.boolean() } }",
            "missing",
        ),
        ("", "missing"),
    ] {
        let source = format!(
            r#"local r = require('releash')
local input = r.input('data'{contract})
local ref = input.{field}
return r.workflow{{ name = 'example', description = 'example', main = r.command{{ command = 'true' }} }}
"#
        );

        // When
        let result = load_unconsumed_source(&source);

        // Then
        assert!(result.unwrap().workflow.schemas.is_empty());
    }
}

#[test]
pub fn test_lua未消費参照_fanoutの名前キーと添字キーと入れ子を受理する() {
    // Given
    for (items, path) in [
        ("", "main.fan.check.ok"),
        ("items = {'one'},", "main.fan['0'].ok"),
        ("items = {'one'},", "main.fan['100'].ok"),
        ("", "main.fan"),
    ] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', command = 'true', input = {{ r.input('item') }} }}
local fan = r.fanout{{ name = 'fan', {items} children = {{ r.child{{ node = c }} }} }}
local main = r.sequence{{ children = {{ r.child{{ node = fan }} }} }}
local ref = {path}
return r.workflow{{ name = 'example', description = 'example', main = main }}
"#
        );

        // When
        let loaded = load_unconsumed_source(&source);

        // Then
        assert!(loaded.is_ok(), "{path}: {loaded:?}");
    }
}

#[test]
pub fn test_lua未消費参照_fanoutの未使用のfieldは定義に含めない() {
    // Given
    for (items, path) in [
        ("", "fan.missing.ok"),
        ("items = {'one'},", "fan['007'].ok"),
        ("", "fan.check.ok.missing"),
    ] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', command = 'true' }}
local fan = r.fanout{{ {items} children = {{ r.child{{ node = c }} }} }}
local ref = {path}
return r.workflow{{ name = 'example', description = 'example', main = fan }}
"#
        );

        // When
        let loaded = load_unconsumed_source(&source).unwrap();
        // Then
        assert_eq!(loaded.workflow.nodes.len(), 2);
    }
}

const PREDICATE_SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/predicate-routing.lua"
));
const PREDICATE_EXPRESSION: &str = "r.all{ judge.passed, r.any{ judge.clean, judge.skipped } }";

#[test]
pub fn test_lua参照解決_三つの利用箇所で参照起点と位置と容量計上を保持する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for value in ["source", "producer", "input"] {
        for (builder, expression) in [
            (
                "child",
                format!("r.child{{ node = producer, inputs = {{ data = {value} }} }}"),
            ),
            (
                "switch",
                format!("r.switch{{ on = {value}, cases = {{ yes = producer }} }}"),
            ),
            (
                "when",
                format!("r.when{{ on = {value}, on_true = producer, next = producer }}"),
            ),
        ] {
            let source = format!(
                r#"local r = require('releash')
local producer = r.command{{ command = 'true' }}
local input = r.input('data')
local source = producer.passed
return {expression}
"#
            );
            // When
            let evaluation = evaluate(
                LuaEvaluationRequest {
                    source_name: "sources.lua",
                    source: &source,
                    workflows_dir: directory.path(),
                    limits: LuaLimits::default(),
                },
                WorkflowLuaHost::new(),
            );
            // Then
            if builder != "child" && value != "source" {
                let error = evaluation.err().expect("条件には成果物の項目が必要");
                assert_eq!(error.category.as_deref(), Some("WFS002"));
                assert_eq!(error.location.unwrap().line, 5);
                continue;
            }
            let evaluation = evaluation.unwrap();
            let host = evaluation.host;
            let index = match builder {
                "child" => {
                    assert_eq!(evaluation.value, handle(HANDLE_CHILD, 0));
                    assert_eq!(host.test_child_inputs(0).len(), 1);
                    assert_eq!(host.test_child_inputs(0)[0].0, "data");
                    host.test_child_inputs(0)[0].1
                }
                _ => {
                    assert_eq!(evaluation.value, handle(HANDLE_RULE, 0));
                    match &host.test_rules()[0] {
                        RuleDraft::Switch { on, .. } => *on,
                        RuleDraft::When {
                            on: Predicate::Ref(index),
                            ..
                        } => *index,
                        other => panic!("{other:?}"),
                    }
                }
            };
            let added_sources = usize::from(value != "source");
            assert_eq!(index, if value == "source" { 2 } else { 3 });
            assert_eq!(host.test_sources().len(), 3 + added_sources);
            assert_eq!(host.test_predicate_entries(), 0);
            assert_eq!(host.arena_entries(), 6 + added_sources);
            let (root, path, location) = match &host.test_sources()[index] {
                SourceDraft::Node {
                    node,
                    path,
                    location,
                } => (SourceRoot::Node(*node), path, location),
                SourceDraft::Input {
                    input,
                    path,
                    location,
                } => (SourceRoot::Input(*input), path, location),
                other => panic!("{other:?}"),
            };
            assert_eq!(
                root,
                if value == "input" {
                    SourceRoot::Input(0)
                } else {
                    SourceRoot::Node(0)
                }
            );
            let expected_fields: Vec<&str> = if value == "source" {
                vec!["passed"]
            } else {
                vec![]
            };
            assert_eq!(host.test_source_fields(*path), expected_fields);
            assert_eq!(location.source, "sources.lua");
            assert_eq!(location.line, if value == "source" { 4 } else { 5 });
        }
    }
}

fn predicate_budget_host(expression: &str) -> (WorkflowLuaHost, LuaData) {
    let directory = tempfile::tempdir().unwrap();
    let source = format!(
        "local r = require('releash')\n\
         local judge = r.command{{ command = 'judge' }}\n\
         local done = r.command{{ command = 'done' }}\n\
         local fix = r.command{{ command = 'fix' }}\n\
         local source = judge.passed\n\
         return {expression}\n"
    );
    let evaluation = evaluate(
        LuaEvaluationRequest {
            source_name: "budget.lua",
            source: &source,
            workflows_dir: directory.path(),
            limits: LuaLimits::default(),
        },
        WorkflowLuaHost::new(),
    )
    .unwrap();
    (evaluation.host, evaluation.value)
}

fn when_arguments(on: LuaData) -> Vec<LuaData> {
    vec![LuaData::Table(LuaTableData {
        entries: [
            ("on", on),
            ("on_true", handle(HANDLE_NODE, 1)),
            ("next", handle(HANDLE_NODE, 2)),
        ]
        .into_iter()
        .map(|(key, value)| (LuaTableKey::String(key.to_string()), value))
        .collect(),
    })]
}

#[test]
pub fn test_lua述語解決_存在しないhandleは利用箇所のfieldと位置で拒否する() {
    // Given
    let location = LuaSourceLocation {
        source: "missing-predicate.lua".to_string(),
        line: 7,
    };
    for function in [FN_WHEN, FN_ALL, FN_ANY] {
        let (mut host, _) = predicate_budget_host("source");
        let before = host.arena_entries();
        let value = handle(HANDLE_PREDICATE, host.test_predicates().len());
        let (arguments, field) = if function == FN_WHEN {
            (when_arguments(value), "on")
        } else {
            (
                vec![LuaData::Table(LuaTableData {
                    entries: [(LuaTableKey::Integer(1), value)].into_iter().collect(),
                })],
                "predicate element",
            )
        };

        // When
        let error = host
            .call(function, arguments, location.clone())
            .unwrap_err();

        // Then
        assert_eq!(error.category, "WFS002");
        assert_eq!(
            error.message,
            "predicate must be a field reference or an and/or map"
        );
        assert_eq!(error.field.as_deref(), Some(field));
        assert_eq!(error.location, Some(location.clone()));
        assert_eq!(host.arena_entries(), before);
        assert_eq!(host.test_predicate_entries(), 0);
        assert!(host.test_predicates().is_empty());
        assert!(host.test_rules().is_empty());
    }
}

#[test]
pub fn test_lua単一参照のwhen_rule一件だけ計上してbaseの容量境界を保つ() {
    // Given
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 7,
    };
    for current in [None, Some(99_999), Some(100_000)] {
        let (mut host, source) = predicate_budget_host("source");
        let source_index = test_handle_index(&source, HANDLE_SOURCE).unwrap();
        if let Some(current) = current {
            *host.test_predicate_entries_mut() = current - host.arena_entries();
        }
        let before = host.arena_entries();
        let predicate_entries = host.test_predicate_entries();
        let sources = host.test_sources().len();

        // When
        let result = host.call(FN_WHEN, when_arguments(source), location.clone());

        // Then
        assert_eq!(host.test_sources().len(), sources);
        assert!(host.test_predicates().is_empty());
        assert_eq!(host.test_predicate_entries(), predicate_entries);
        if before < MAX_HOST_ARENA_ENTRIES {
            assert_eq!(result.unwrap(), handle(HANDLE_RULE, 0));
            assert_eq!(host.arena_entries(), before + 1);
            assert_eq!(host.test_rules().len(), 1);
            let RuleDraft::When {
                on,
                on_true,
                next,
                predicate_size,
            } = &host.test_rules()[0]
            else {
                panic!("expected when rule");
            };
            assert_eq!(*on, Predicate::Ref(source_index));
            assert_eq!(*predicate_size, 1);
            assert_eq!((*on_true, *next), (1, 2));
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.category, "WFS010");
            assert_eq!(
                error.message,
                "Lua definition exceeded the limit of 100000 builder values"
            );
            assert_eq!(error.field, None);
            assert_eq!(error.location, Some(location.clone()));
            assert_eq!(host.arena_entries(), before);
            assert!(host.test_rules().is_empty());
        }
    }
}

#[test]
pub fn test_lua合成述語_同じsourceの各refと根を計上して上限で拒否する() {
    // Given
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 7,
    };
    for function in [FN_ALL, FN_ANY] {
        for count in [1, 3] {
            for remaining in [None, Some(count + 1), Some(count)] {
                let (mut host, source) = predicate_budget_host("source");
                let source_index = test_handle_index(&source, HANDLE_SOURCE).unwrap();
                if let Some(remaining) = remaining {
                    *host.test_predicate_entries_mut() =
                        MAX_HOST_ARENA_ENTRIES - remaining - host.arena_entries();
                }
                let before = host.arena_entries();
                let predicate_entries = host.test_predicate_entries();
                let sources = host.test_sources().len();
                let arguments = vec![LuaData::Table(LuaTableData {
                    entries: (1..=count)
                        .map(|index| (LuaTableKey::Integer(index as i64), source.clone()))
                        .collect(),
                })];

                // When
                let result = host.call(function, arguments, location.clone());

                // Then
                assert_eq!(host.test_sources().len(), sources);
                assert!(host.test_rules().is_empty());
                if remaining != Some(count) {
                    assert_eq!(result.unwrap(), handle(HANDLE_PREDICATE, 0));
                    assert_eq!(host.arena_entries(), before + count + 1);
                    assert_eq!(host.test_predicate_entries(), predicate_entries + count + 1);
                    let refs = vec![Predicate::Ref(source_index); count];
                    let expected = if function == FN_ALL {
                        Predicate::And(refs)
                    } else {
                        Predicate::Or(refs)
                    };
                    assert_eq!(*host.test_predicates(), vec![(expected, count + 1)]);
                } else {
                    let error = result.unwrap_err();
                    assert_eq!(error.category, "WFS010");
                    assert_eq!(
                        error.message,
                        "Lua definition exceeded the limit of 100000 builder values"
                    );
                    assert_eq!(error.field, None);
                    assert_eq!(error.location, Some(location.clone()));
                    assert_eq!(host.arena_entries(), MAX_HOST_ARENA_ENTRIES);
                    assert!(host.test_predicates().is_empty());
                }
            }
        }
    }
}

#[test]
pub fn test_lua述語再利用_合成とwhenは複製全体と一件を計上して上限で拒否する() {
    // Given
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 7,
    };
    for function in [FN_ALL, FN_ANY, FN_WHEN] {
        for remaining in [None, Some(6), Some(5), Some(4)] {
            let (mut host, value) =
                predicate_budget_host("r.all{ source, r.any{ source, source } }");
            let (predicate, size) = host.test_predicates()[1].clone();
            assert_eq!(size, 5);
            assert_eq!(host.test_predicate_entries(), 8);
            if let Some(remaining) = remaining {
                *host.test_predicate_entries_mut() +=
                    MAX_HOST_ARENA_ENTRIES - remaining - host.arena_entries();
            }
            let before = host.arena_entries();
            let predicate_entries = host.test_predicate_entries();
            let sources = host.test_sources().len();
            let arguments = if function == FN_WHEN {
                when_arguments(value)
            } else {
                vec![LuaData::Table(LuaTableData {
                    entries: [(LuaTableKey::Integer(1), value)].into_iter().collect(),
                })]
            };

            // When
            let result = host.call(function, arguments, location.clone());

            // Then
            assert_eq!(host.test_sources().len(), sources);
            if remaining.is_none_or(|remaining| remaining > size) {
                assert_eq!(host.arena_entries(), before + size + 1);
                if function == FN_WHEN {
                    assert_eq!(result.unwrap(), handle(HANDLE_RULE, 0));
                    assert_eq!(host.test_predicate_entries(), predicate_entries + size);
                    assert_eq!(host.test_predicates().len(), 2);
                    assert_eq!(host.test_rules().len(), 1);
                    let RuleDraft::When {
                        on,
                        on_true,
                        next,
                        predicate_size,
                    } = &host.test_rules()[0]
                    else {
                        panic!("expected when rule");
                    };
                    assert_eq!(*on, predicate);
                    assert_eq!(*predicate_size, size);
                    assert_eq!((*on_true, *next), (1, 2));
                } else {
                    assert_eq!(result.unwrap(), handle(HANDLE_PREDICATE, 2));
                    assert_eq!(host.test_predicate_entries(), predicate_entries + size + 1);
                    assert!(host.test_rules().is_empty());
                    let expected = if function == FN_ALL {
                        Predicate::And(vec![predicate])
                    } else {
                        Predicate::Or(vec![predicate])
                    };
                    assert_eq!(host.test_predicates()[2], (expected, size + 1));
                }
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.category, "WFS010");
                assert_eq!(
                    error.message,
                    "Lua definition exceeded the limit of 100000 builder values"
                );
                assert_eq!(error.field, None);
                assert_eq!(error.location, Some(location.clone()));
                let added = if remaining == Some(size) { size } else { 0 };
                assert_eq!(host.arena_entries(), before + added);
                assert_eq!(host.test_predicate_entries(), predicate_entries + added);
                assert!(host.test_rules().is_empty());
                assert_eq!(host.test_predicates().len(), 2);
            }
        }
    }
}

#[test]
pub fn test_lua述語_不正な要素と自child以外の参照起点を拒否する() {
    // Given
    for expression in [
        "r.all{ true }",
        "r.any{ 'passed' }",
        "r.all{ 3 }",
        "r.any{ {} }",
        "r.all{ judge.passed, r.any{ false } }",
        "r.all{ field = judge.passed }",
        "r.all{ judge.passed, r.any{ done.ok } }",
        "r.any{ judge.passed, r.request }",
        "r.all{ judge.passed, r.items }",
        "r.any{ r.input('value') }",
        "r.any{ r.input('value', r.schema.object{properties = {passed = r.schema.boolean()}, required = {'passed'}}).passed }",
        "r.all{ judge }",
    ] {
        let source = PREDICATE_SOURCE.replace(PREDICATE_EXPRESSION, expression);
        // When
        let error = load_unconsumed_source(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS002", "{expression}: {error:?}");
    }
}

#[test]
pub fn test_lua述語_switchのsourceには述語を受理しない() {
    // Given
    let source = PREDICATE_SOURCE.replace("r.when{", "r.switch{").replace(
        "on_true = done, next = fix",
        "cases = { yes = done }, next = fix",
    );
    // When
    let error = load_unconsumed_source(&source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS002");
    assert_eq!(error.message, "field 'on' must be Source");
}

#[test]
pub fn test_lua述語_再利用による展開もarena上限に数える() {
    // Given
    let source = r#"local r = require('releash')
local judge = r.command{ command = 'judge' }
local predicate = r.all{ judge.ok }
for i = 1, 30 do predicate = r.all{ predicate, predicate } end
return r.workflow{ name = 'budget', description = 'test', main = judge }
"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert!(error.message.contains("builder values"));
}

#[test]
pub fn test_completion要求_luaのrequire値は承認handleだけを受理する() {
    // Given
    for value in ["'approval'", "r.provider.claude"] {
        let source = format!("local r = require('releash')\nreturn r.workflow{{ name = 'completion', description = 'test', main = r.command{{ command = 'true', completion = {{ require = {value} }} }} }}");
        // When
        let error = load_unconsumed_source(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS002");
        assert_eq!(error.message, "completion require must be approval");
        assert_eq!(error.field.as_deref(), Some("completion"));
    }
}

pub(crate) mod tests {

    use std::fs;

    use tempfile::TempDir;

    use releashd::test_support::integration::platform::LuaLimits;
    use releashd::test_support::integration::workflow::load_lua_workflow;
    use releashd::test_support::integration::workflow::load_lua_workflow_with_limits;
    use releashd::test_support::integration::workflow::LuaWorkflowDefinition;
    use releashd::test_support::integration::workflow::LuaWorkflowError;
    use releashd::test_support::integration::workflow::NodeCompletion;
    use releashd::test_support::integration::workflow::Rule;
    use releashd::test_support::integration::workflow::SessionPermission;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
    use std::collections::HashMap;

    fn load(source: &str) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
        let directory = TempDir::new().unwrap();
        load_lua_workflow("review.lua", source, directory.path())
    }

    #[test]
    pub fn builds_a_workflow_and_synthesizes_child_names() {
        let loaded = load(
            r#"
local r = require("releash")
local first = r.command{ command = "echo first" }
local second = r.command{ command = "echo second" }
return r.workflow{
  name = "review",
  description = "Review",
  main = r.sequence{
    children = {
      r.child{ node = first },
      r.child{ node = second },
    },
  },
}
"#,
        )
        .unwrap();

        assert_eq!(loaded.workflow.entry, "main");
        assert_eq!(loaded.workflow.nodes[0].name, "main");
        assert!(loaded.workflow.node_by_name("main#0").is_some());
        assert!(loaded.workflow.node_by_name("main#1").is_some());
    }

    #[test]
    pub fn test_lua定義_同じ子の再利用を共通検査で拒否する() {
        // Given
        use releashd::test_support::integration::workflow::{load_workflow, StorageError};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("review.lua");
        std::fs::write(
            &path,
            r#"
local r = require("releash")
local child = r.command{ command = "echo" }
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = child }, r.child{ node = child },
  } },
}
"#,
        )
        .unwrap();
        // When
        let result = load_workflow(&path, directory.path());
        // Then
        let Err(StorageError::Diagnostics(errors)) = result else {
            panic!("{result:?}")
        };
        assert!(errors.iter().any(|e| e.code == "WFC007"), "{errors:?}");
    }

    #[test]
    pub fn rejects_unknown_builder_field_at_call_line() {
        let error = load(
            r#"
local r = require("releash")
local child = r.command{ command = "echo", unknown = true }
return r.workflow{ name = "review", description = "Review", main = child }
"#,
        )
        .unwrap_err();

        assert_eq!(error.code, "WFS002");
        assert_eq!(error.location.unwrap().line, 3);
    }

    #[test]
    pub fn test_lua_session_permission_4値からworkflow_definitionを構築する() {
        for (value, expected) in [
            ("manual", SessionPermission::Manual),
            ("auto", SessionPermission::Auto),
            ("bypass", SessionPermission::Bypass),
            ("read-only", SessionPermission::ReadOnly),
        ] {
            let source = format!(
                r#"
local r = require("releash")
return r.workflow{{ name = "review", description = "Review", main = r.session{{ provider = r.provider.claude, permission = "{value}" }} }}
"#
            );

            let loaded = load(&source).unwrap();
            assert_eq!(
                loaded
                    .workflow
                    .node_by_name("main")
                    .unwrap()
                    .session()
                    .unwrap()
                    .permission,
                Some(expected)
            );
        }
    }

    #[test]
    pub fn test_lua_session_permission_未知値とprovider固有値をwfs002で拒否する() {
        for invalid in [
            "unknown",
            "acceptEdits",
            "danger-full-access",
            "workspace-write",
            "bypassPermissions",
            "plan",
        ] {
            let source = format!(
                r#"
local r = require("releash")
return r.workflow{{ name = "review", description = "Review", main = r.session{{ provider = r.provider.claude, permission = "{invalid}" }} }}
"#
            );

            let error = load(&source).unwrap_err();
            assert_eq!(error.code, "WFS002");
            assert_eq!(error.field.as_deref(), Some("permission"));
            assert!(error.message.contains(invalid));
            assert_eq!(error.location.unwrap().line, 3);
        }
    }

    #[test]
    pub fn test_lua定義_require失敗と不正な戻り値を別の診断にする() {
        // Given
        let directory = TempDir::new().unwrap();
        // When
        let require_error = load_lua_workflow(
            "review.lua",
            "local value = require('../outside')\nreturn value",
            directory.path(),
        )
        .unwrap_err();
        let return_error =
            load_lua_workflow("review.lua", "return {}", directory.path()).unwrap_err();

        // Then
        assert_eq!(require_error.code, "WFS011");
        assert_eq!(require_error.location.unwrap().line, 1);
        assert_eq!(return_error.code, "WFS010");
        assert_eq!(return_error.location.unwrap().line, 1);
    }

    #[test]
    pub fn test_lua定義_未使用のfieldを読み飛ばす() {
        // Given
        let source = r#"
local r = require("releash")
local child = r.command{
  command = "echo",
  artifact = r.schema.object{ properties = { ok = r.schema.boolean() } },
}
local invalid = child.missing
return r.workflow{ name = "review", description = "Review", main = child }
"#;
        // When
        let loaded = load(source).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua定義_未解決のfacet名を共通検査に渡す() {
        // Given
        let directory = TempDir::new().unwrap();
        let source = r#"
local r = require("releash")
local f = require("facets")
local child = r.session{
  provider = r.provider.claude,
  facets = { instruction = f.instruction.missing },
}
return r.workflow{ name = "review", description = "Review", main = child }
"#;
        // When
        let loaded = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        // Then
        assert_eq!(
            loaded
                .workflow
                .entry_node()
                .unwrap()
                .session()
                .unwrap()
                .facets
                .instruction
                .as_deref(),
            Some("missing")
        );
    }

    #[test]
    pub fn test_lua定義_require先の未使用の参照を読み飛ばす() {
        // Given
        let directory = TempDir::new().unwrap();
        let component = directory.path().join("component.lua");
        fs::write(
            &component,
            r#"
local r = require("releash")
return function()
  local child = r.command{ command = "echo" }
  local invalid = child.missing
  return child
end
"#,
        )
        .unwrap();

        let source = r#"
local r = require("releash")
local component = require("component")
return r.workflow{ name = "review", description = "Review", main = component() }
"#;
        // When
        let loaded = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua定義_同じ部品の呼び出しごとに独立した子を作る() {
        // Given
        let directory = TempDir::new().unwrap();
        fs::write(
            directory.path().join("component.lua"),
            r#"
local r = require("releash")
return function(command)
  local leaf = r.command{ command = command }
  return r.sequence{
    completion = { require = r.completion.approval },
    children = { r.child{ node = leaf } },
  }
end
"#,
        )
        .unwrap();
        // When
        let loaded = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
local component = require("component")
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = component("one") },
    r.child{ node = component("two") },
  } },
}
"#,
            directory.path(),
        )
        .unwrap();

        // Then
        assert_eq!(loaded.workflow.nodes.len(), 5);
        assert_eq!(
            loaded
                .workflow
                .nodes
                .iter()
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>(),
            ["main", "main#0#0", "main#0", "main#1#0", "main#1"]
        );
        assert_eq!(
            loaded.workflow.node_by_name("main#0").unwrap().completion,
            NodeCompletion::require_approval()
        );
        assert!(loaded
            .workflow
            .node_by_name("main#0")
            .unwrap()
            .is_sequence());
    }

    #[test]
    pub fn test_lua定義_配列の契約とfanoutの要素の配線を読み込む() {
        // Given
        let directory = TempDir::new().unwrap();
        // When
        let loaded = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
local f = require("facets")
local topic = r.schema.string{}
local detail = r.schema.object{
  name = "topic-detail",
  properties = { label = r.schema.string{} },
}
local payload = r.schema.object{
  properties = {
    topics = r.schema.array{ items = topic },
    detail = detail,
  },
  required = { "topics" },
}
local scan = r.command{
  command = "scan",
  artifact = r.schema.object{
    properties = { payload = payload },
  },
}
local worker = r.session{
  provider = r.provider.codex,
  facets = { instruction = f.instruction.review },
  input = { r.input("topic", topic) },
}
local spread = r.fanout{
  items = scan.payload.topics,
  children = {
    r.child{ node = worker, inputs = { topic = r.items } },
  },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = scan },
    r.child{ node = spread },
  } },
}
"#,
            directory.path(),
        )
        .unwrap();

        // Then
        assert_eq!(
            loaded
                .workflow
                .nodes
                .iter()
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>(),
            ["main", "node", "main#1#0", "main#1"]
        );
        let validation_errors =
            releashd::test_support::integration::workflow::validate_all(&loaded.workflow);
        assert!(validation_errors.is_empty(), "{validation_errors:#?}");
        assert!(loaded.workflow.schemas.contains_key("topic-detail"));
    }

    #[test]
    pub fn test_lua定義_遷移先にだけ使う二つの無名ノードに連番の名前を付ける() {
        // Given
        let source = r#"
local r = require("releash")
local check = r.command{ name = "check", command = "check" }
local yes = r.command{ command = "yes" }
local no = r.command{ command = "no" }
return r.workflow{ name = "review", description = "Review", main = r.sequence{ children = {
  r.child{ node = check, rules = {
    r.when{ on = check.ok, on_true = yes, next = no },
  } },
} } }
"#;

        // When
        let loaded = load(source).unwrap();

        // Then
        let main = loaded.workflow.root_sequence().unwrap();
        let Some([Rule::When { then, next, .. }]) = main.children[0].rules.as_deref() else {
            panic!("expected a when rule");
        };
        let mut targets = [then.as_str(), next.as_str()];
        targets.sort_unstable();
        assert_eq!(targets, ["node", "node-2"]);
        assert_eq!(
            loaded
                .workflow
                .node_by_name(then)
                .unwrap()
                .command_spec()
                .unwrap()
                .command,
            "yes"
        );
        assert_eq!(
            loaded
                .workflow
                .node_by_name(next)
                .unwrap()
                .command_spec()
                .unwrap()
                .command,
            "no"
        );
    }

    #[test]
    pub fn test_lua多段参照_whenとswitchを共有domain検証へ渡せる() {
        // Given
        let source = r#"
local r = require("releash")
local route = r.schema.object{ properties = {
  flag = r.schema.boolean(),
  status = r.schema.string{ enum = { "A" } },
}, required = { "flag", "status" } }
local result = r.schema.object{ properties = { route = route } }
local yes = r.command{ name = "yes", command = "yes" }
local no = r.command{ name = "no", command = "no" }
local when_source = r.command{ name = "when-source", command = "source", artifact = result }
local switch_source = r.command{ name = "switch-source", command = "source", artifact = result }
return r.workflow{ name = "routing", description = "routing", main = r.sequence{ children = {
  r.child{ node = when_source, rules = {
    r.when{ on = when_source.route.flag, on_true = switch_source, next = switch_source },
  } },
  r.child{ node = switch_source, rules = {
    r.switch{ on = switch_source.route.status, cases = { A = yes }, next = no },
  } },
  r.child{ node = yes },
  r.child{ node = no },
} } }
"#;
        // When
        let loaded = load(source).unwrap();

        let errors = releashd::test_support::integration::workflow::validate_all(&loaded.workflow);

        // Then
        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    pub fn test_lua定義_範囲外のinputを共通検査で拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local outer = r.input("outer")
local leaf = r.command{ command = "echo", input = { r.input("value") } }
local inner = r.sequence{
  children = { r.child{ node = leaf, inputs = { value = outer } } },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{
    input = { outer },
    children = { r.child{ node = inner } },
  },
}
"#;
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("review.lua");
        fs::write(&path, source).unwrap();
        // When
        let result =
            releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
        // Then
        let Err(releashd::test_support::integration::workflow::StorageError::Diagnostics(errors)) =
            result
        else {
            panic!("{result:?}")
        };
        assert!(
            errors.iter().any(|e| e.code == "WFR007"
                && e.severity == releashd::test_support::integration::workflow::Severity::Error),
            "{errors:?}"
        );
    }

    #[test]
    pub fn accepts_field_reference_from_composite_input_contract() {
        let loaded = load(
            r#"
local r = require("releash")
local payload = r.input("payload", r.schema.object{
  properties = { message = r.schema.string{} },
  required = { "message" },
})
local leaf = r.command{ command = "echo", input = { r.input("value") } }
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{
    input = { payload },
    children = { r.child{ node = leaf, inputs = { value = payload.message } } },
  },
}
"#,
        )
        .unwrap();

        let sequence = loaded.workflow.entry_node().unwrap().sequence().unwrap();
        assert_eq!(sequence.children[0].inputs[0].1.raw(), "payload.message");
    }

    #[test]
    pub fn test_lua多段参照_child配線を保持して実行時に末端値を解決する() {
        // Given
        let loaded = load(
            r#"
local r = require("releash")
local result = r.schema.object{ properties = {
  payload = r.schema.object{ properties = {
    nested = r.schema.object{ properties = { title = r.schema.string{} } },
  } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target", input = { r.input("title") } }
return r.workflow{ name = "wiring", description = "wiring", main = r.sequence{ children = {
  r.child{ node = source },
  r.child{ node = target, inputs = { title = source.payload.nested.title } },
} } }
"#,
        )
        .unwrap();
        let validation_errors =
            releashd::test_support::integration::workflow::validate_all(&loaded.workflow);
        let sequence = loaded.workflow.entry_node().unwrap().sequence().unwrap();
        let target_entry = &sequence.children[1];
        use releashd::test_support::integration::workflow as wf;
        let definition = loaded.workflow.load(&mut wf::new_definition_id).unwrap();
        let source = definition.ids_by_display_name("source").pop().unwrap();
        let artifacts = HashMap::from([(
            source,
            wf::workflow_value_from_json(
                serde_json::json!({"payload": {"nested": {"title": "resolved"}}}),
            ),
        )]);
        // When
        let bindings = wf::resolve_entry_bindings(
            Some(
                &definition
                    .entry_node()
                    .unwrap()
                    .sequence()
                    .unwrap()
                    .children[1],
            ),
            &wf::WorkflowValue::Null,
            &HashMap::new(),
            &artifacts,
        );

        // Then
        assert!(validation_errors.is_empty(), "{validation_errors:#?}");
        assert_eq!(
            target_entry.inputs[0].1.raw(),
            "source.payload.nested.title"
        );
        assert_eq!(
            bindings,
            vec![(
                "title".to_string(),
                wf::WorkflowValue::String("resolved".into())
            )]
        );
    }

    #[test]
    pub fn test_lua配線_型なしinputのfieldを保持する() {
        // Given
        let source = r#"
local r = require("releash")
local payload = r.input("payload")
local leaf = r.command{ command = "echo", input = { r.input("value") } }
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{
    input = { payload },
    children = { r.child{ node = leaf, inputs = { value = payload.message } } },
  },
}
"#;
        // When
        let loaded = load(source).unwrap();
        // Then
        assert_eq!(
            loaded.workflow.root_sequence().unwrap().children[0].inputs[0]
                .1
                .raw(),
            "payload.message"
        );
    }

    #[test]
    pub fn test_lua配線_範囲外の型なしinputを共通検査で拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local payload = r.input("payload")
local leaf = r.command{ command = "echo", input = { r.input("value") } }
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{
    children = { r.child{ node = leaf, inputs = { value = payload.message } } },
  },
}
"#;
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("review.lua");
        fs::write(&path, source).unwrap();
        // When
        let result =
            releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
        // Then
        let Err(releashd::test_support::integration::workflow::StorageError::Diagnostics(errors)) =
            result
        else {
            panic!("{result:?}")
        };
        assert!(
            errors.iter().any(|e| e.code == "WFR007"
                && e.severity == releashd::test_support::integration::workflow::Severity::Error),
            "{errors:?}"
        );
    }

    #[test]
    pub fn test_lua定義_名前付きの起点もmainとして読み込む() {
        // Given
        let source = r#"
local r = require("releash")
return r.workflow{
  name = "review", description = "Review",
  main = r.command{ name = "root", command = "true" },
}
"#;
        // When
        let loaded = load(source).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua定義_mainの省略は必須引数の診断になる() {
        // Given
        let source = r#"
local r = require("releash")
return r.workflow{ name = "review", description = "Review" }
"#;
        // When
        let error = load(source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS002");
        assert_eq!(error.field.as_deref(), Some("main"));
        assert_eq!(error.message, "missing required field 'main'");
        let location = error.location.unwrap();
        assert_eq!(location.source, "review.lua");
        assert_eq!(location.line, 3);
    }

    #[test]
    pub fn test_lua未消費参照_全段が存在する多段fieldを受理する() {
        let loaded = load(
            r#"
local r = require("releash")
local child = r.command{
  command = "echo",
  artifact = r.schema.object{ properties = {
    nested = r.schema.object{ properties = { value = r.schema.string{} } },
  } },
}
local nested = child.nested.value
return r.workflow{ name = "review", description = "Review", main = child }
"#,
        )
        .unwrap();

        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua未消費参照_多段の未使用の参照を読み飛ばす() {
        // Given
        let source = r#"
local r = require("releash")
local child = r.command{
  command = "echo",
  artifact = r.schema.object{ properties = {
    nested = r.schema.object{ properties = { value = r.schema.string{} } },
  } },
}
local invalid = child.nested.missing
return r.workflow{ name = "review", description = "Review", main = child }
"#;
        // When
        let loaded = load(source).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua消費済み参照_多段artifactとinputを共有domain検証へ渡す() {
        // Given
        let source = r#"
local r = require("releash")
local text = r.schema.string{}
local payload = r.schema.object{
  name = "payload",
  properties = { nested = r.schema.object{ properties = { value = text } } },
}
local source = r.command{
  name = "source", command = "source",
  artifact = r.schema.object{ properties = { payload = payload } },
}
local input = r.input("input", payload)
local target = r.command{
  name = "target", command = "echo {{ input.nested.value }}",
  input = { input }, env = { VALUE = input.nested.value },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = source },
    r.child{ node = target, inputs = { input = source.payload } },
  } },
}
"#;
        // When
        let loaded = load(source).unwrap();

        let errors = releashd::test_support::integration::workflow::validate_all(&loaded.workflow);
        // Then
        assert!(errors.is_empty(), "{errors:#?}");
        let target = loaded.workflow.node_by_name("target").unwrap();
        assert_eq!(
            target
                .command_spec()
                .unwrap()
                .env
                .values()
                .next()
                .unwrap()
                .as_string(),
            "input.nested.value"
        );
    }

    #[test]
    pub fn test_lua定義_fanoutのitemsにfieldなしの参照を渡すと宣言行で拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local source = r.command{ command = "source" }
local child = r.command{ command = "child" }
local spread = r.fanout{
  items = source,
  children = { r.child{ node = child } },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = source }, r.child{ node = spread },
  } },
}
"#;
        // When
        let loaded = load(source).unwrap_err();
        // Then
        assert_eq!(loaded.location.as_ref().unwrap().line, 5);
        assert_eq!(loaded.code, "WFS002");
        assert!(loaded.message.contains(
            "fanout.items must be a literal array or a <node>.<field> Artifact reference"
        ));
    }

    #[test]
    pub fn test_lua定義_fanoutのitemsに不正なfield名を使うと拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local source = r.command{
  name = "source",
  command = "source",
  artifact = r.schema.object{ properties = {
    ["legacy values"] = r.schema.array{ items = r.schema.string{} },
  } },
}
local child = r.command{ name = "child", command = "child" }
local spread = r.fanout{
  name = "spread",
  items = source["legacy values"],
  children = { r.child{ node = child } },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = source }, r.child{ node = spread },
  } },
}
"#;
        // When
        let loaded = load(source).unwrap_err();
        // Then
        assert_eq!(loaded.code, "WFS002");
        assert!(loaded.message.contains(
            "fanout.items must be a literal array or a <node>.<field> Artifact reference"
        ));
    }

    #[test]
    pub fn lua_definition_equals_the_same_yaml_definition_without_origin_metadata() {
        let loaded = load(
            r#"
local r = require("releash")
local result = r.schema.object{
  name = "result",
  properties = { message = r.schema.string{} },
  required = { "message" },
}
local inspect = r.command{
  name = "inspect",
  command = "echo inspect",
  artifact = result,
  input = { r.input("request_text") },
  completion = { require = r.completion.approval },
}
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = inspect, inputs = { request_text = r.request } },
  } },
}
"#,
        )
        .unwrap();
        let yaml: WorkflowDefinitionContent =
            releashd::test_support::integration::workflow::parse_workflow_yaml(
                r#"
name: review
description: Review
schemas:
  result:
    type: object
    properties:
      message: string
    required:
      - message
nodes:
  main:
    sequence:
      children:
        - inspect:
            command: echo inspect
            artifact: result
            input:
              - request_text
            completion:
              require: approval
            inputs:
              request_text: request
"#,
            )
            .unwrap();

        assert_eq!(loaded.workflow, yaml);

        use releashd::test_support::integration::workflow as wf;
        use releashd::test_support::integration::workflow::workflow_execution_ExecutionTree as ExecutionTree;
        use releashd::test_support::integration::workflow::ExecutionTreeRestore;
        let definition_ids = || {
            let mut id = 0;
            move || {
                id += 1;
                wf::NodeDefinitionId::new(format!("00000000-0000-4000-8000-{id:012x}")).unwrap()
            }
        };
        let mut lua_ids = definition_ids();
        let mut yaml_ids = definition_ids();
        let mut lua_execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution".into(),
            loaded.workflow.load(&mut lua_ids).unwrap(),
        ));
        let mut yaml_execution = ExecutionTree::restore_runtime(ExecutionTreeRestore::started(
            "execution".into(),
            yaml.load(&mut yaml_ids).unwrap(),
        ));
        let mut lua_index = 0_u32;
        let mut yaml_index = 0_u32;
        let lua_started = lua_execution
            .start_root(
                &mut || {
                    lua_index += 1;
                    releashd::test_support::integration::workflow::NodeExecutionId::new(format!(
                        "node-{lua_index}"
                    ))
                    .unwrap()
                },
                &mut lua_ids,
                1.0,
            )
            .unwrap();
        let yaml_started = yaml_execution
            .start_root(
                &mut || {
                    yaml_index += 1;
                    releashd::test_support::integration::workflow::NodeExecutionId::new(format!(
                        "node-{yaml_index}"
                    ))
                    .unwrap()
                },
                &mut yaml_ids,
                1.0,
            )
            .unwrap();

        assert_eq!(lua_started, yaml_started);
        assert_eq!(lua_execution, yaml_execution);
    }

    #[test]
    pub fn builds_all_rule_and_completion_variants() {
        let loaded = load(
            r#"
local r = require("releash")
local check = r.command{
  command = "check",
}
local classify = r.command{
  command = "classify",
  completion = { require = r.completion.approval },
  artifact = r.schema.object{
    properties = { status = r.schema.string{ enum = { "done", "retry" } } },
    required = { "status" },
  },
}
local retry = r.command{ command = "retry" }
local done = r.command{ command = "done" }
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{
      node = check,
      rules = { r.when{ on = check.ok, on_true = classify, next = retry } },
    },
    r.child{
      node = classify,
      rules = { r.switch{ on = classify.status, cases = {
        done = done,
        retry = retry,
      }, next = done } },
    },
    r.child{
      node = retry,
      rules = {
        r.loop_guard{ max_iterations = 3, on_exhausted = done },
        r.next(check),
      },
    },
    r.child{ node = done, rules = {} },
  } },
}
"#,
        )
        .unwrap();

        let main = loaded.workflow.root_sequence().unwrap();
        assert!(matches!(
            main.children[0].rules.as_deref(),
            Some([Rule::When { .. }])
        ));
        assert!(matches!(
            main.children[1].rules.as_deref(),
            Some([Rule::Switch { .. }])
        ));
        assert!(matches!(
            main.children[2].rules.as_deref(),
            Some([Rule::LoopGuard { .. }, Rule::Next(_)])
        ));
        assert_eq!(main.children[3].rules.as_deref(), Some(&[][..]));
        assert_eq!(
            loaded.workflow.node_by_name("main#1").unwrap().completion,
            NodeCompletion::require_approval()
        );
        let errors = releashd::test_support::integration::workflow::validate_all(&loaded.workflow);
        assert!(errors.is_empty(), "{errors:#?}");
    }

    #[test]
    pub fn test_lua定義_補完ファイルがなくても古くても同じ定義を読み込む() {
        // Given
        let directory = TempDir::new().unwrap();
        let source = r#"
local r = require("releash")
local f = require("facets")
return r.workflow{
  name = "review", description = "Review",
  main = r.session{
    provider = r.provider.claude,
    facets = { instruction = f.instruction.live },
  },
}
"#;

        let without_stubs = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        fs::create_dir_all(directory.path().join(".releash")).unwrap();
        fs::write(
            directory.path().join(".releash/releash.lua"),
            "error('stale runtime stub must not run')",
        )
        .unwrap();
        fs::write(
            directory.path().join(".releash/facets.lua"),
            "return { instruction = {} }",
        )
        .unwrap();

        // When
        let with_stale_stubs = load_lua_workflow("review.lua", source, directory.path()).unwrap();

        // Then
        assert_eq!(with_stale_stubs.workflow, without_stubs.workflow);
    }

    #[test]
    pub fn test_lua定義_同じファイル群を繰り返し読むと同じ定義になる() {
        // Given
        let directory = TempDir::new().unwrap();
        fs::write(
            directory.path().join("component.lua"),
            r#"
local r = require("releash")
return function(label)
  return r.command{ command = "echo " .. label }
end
"#,
        )
        .unwrap();
        let source = r#"
local r = require("releash")
local component = require("component")
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = {
    r.child{ node = component("one") },
    r.child{ node = component("two") },
  } },
}
"#;

        // When
        let first = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        let second = load_lua_workflow("review.lua", source, directory.path()).unwrap();

        // Then
        assert_eq!(second.workflow, first.workflow);
    }

    #[test]
    pub fn test_lua容量制限_builderの総数が上限を超える定義を拒否する() {
        // Given
        let directory = TempDir::new().unwrap();

        // When
        let error = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
for _ = 1, 200000 do
  r.command{ command = "x" }
end
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = { r.child{ node = r.command{ command = "true" } } } },
}
"#,
            directory.path(),
        )
        .unwrap_err();

        // Then
        assert_eq!(error.code, "WFS010");
        assert!(error.message.contains("builder values"));
    }

    #[test]
    pub fn test_lua容量制限_一つの子のinputsで上限を超える定義を拒否する() {
        // Given
        let directory = TempDir::new().unwrap();

        // When
        let error = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
local target = r.command{ command = "x" }
-- arena を上限の手前まで埋めてから、1 回の r.child で残りを超える inputs を渡す。
for _ = 1, 99000 do
  r.command{ command = "x" }
end
local inputs = {}
for i = 1, 5000 do
  inputs["p" .. i] = target
end
return r.workflow{
  name = "review", description = "Review",
  main = r.sequence{ children = { r.child{ node = target, inputs = inputs } } },
}
"#,
            directory.path(),
        )
        .unwrap_err();

        // Then
        assert_eq!(error.code, "WFS010");
        assert!(error.message.contains("builder values"));
    }

    #[test]
    pub fn test_lua容量制限_命令数とメモリの上限を超えても次の読み込みは成功する() {
        // Given
        let directory = TempDir::new().unwrap();
        // When
        let infinite = load_lua_workflow_with_limits(
            "infinite.lua",
            "while true do end",
            directory.path(),
            LuaLimits {
                memory_bytes: 64 * 1024 * 1024,
                instructions: 20_000,
            },
        )
        .unwrap_err();
        let oversized = load_lua_workflow_with_limits(
            "oversized.lua",
            "return string.rep('x', 16777216)",
            directory.path(),
            LuaLimits {
                memory_bytes: 4 * 1024 * 1024,
                instructions: 50_000_000,
            },
        )
        .unwrap_err();
        let following = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
return r.workflow{
  name = "review", description = "Review",
  main = r.command{ command = "true" },
}
"#,
            directory.path(),
        );

        // Then
        assert_eq!(infinite.code, "WFS010");
        assert!(infinite.message.contains("instruction limit"));
        assert_eq!(oversized.code, "WFS010");
        assert!(oversized.message.contains("memory limit"));
        assert!(following.is_ok());
    }
}

#[test]
pub fn test_luaのsession_成果のfieldは辺で参照でき関数として呼ぶと実行エラーになる() {
    // Given
    let source = r#"local r = require('releash')
local f = require('facets')
local result = r.schema.object{ name = 'result', properties = { child = r.schema.boolean(), check = r.schema.boolean() }, required = {'child','check'} }
local work = r.session{ name = 'work', provider = r.provider.codex, facets = {policy = f.policy.coding}, artifact = result }
local yes = r.command{ name = 'yes', command = 'true' }
local no = r.command{ name = 'no', command = 'true' }
local main = r.sequence{ children = {
  r.child{ node = work, rules = { r.when{ on = r.all{work.child, work.check}, on_true = yes, next = no } } },
  r.child{ node = yes }, r.child{ node = no },
} }
return r.workflow{ name = 'fields', description = 'test', main = main }
"#;
    let directory = tempfile::tempdir().unwrap();
    let load = |source: &str| load_lua_workflow("fields.lua", source, directory.path());
    // When
    let loaded = load(source).unwrap();
    let call = load(&source.replace("local yes", "work.check{}\nlocal yes")).unwrap_err();
    // Then
    releashd::test_support::integration::workflow::validate(&loaded.workflow).unwrap();
    assert_eq!(call.code, "WFS010");
}

#[test]
pub fn test_luaの完了要求_未知のキーがあれば承認の有無によらず拒否する() {
    // Given
    for fields in [
        "extra = true",
        "require = r.completion.approval, extra = true",
    ] {
        let source = format!("local r = require('releash')\nreturn r.workflow{{name='shape', description='test', main=r.session{{provider=r.provider.codex, completion={{{fields}}}}}}}");
        // When
        let error = load_unconsumed_source(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS002");
        assert_eq!(error.field.as_deref(), Some("completion"));
        assert_eq!(
            error.message,
            "completion map only accepts the key 'require'"
        );
    }
}

#[test]
pub fn test_builtin変換_luaから生成したyamlが同梱した定義と一致する() {
    // Given
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../workflows/lua");
    let root = dir.parent().unwrap();
    for name in ["development", "simple", "bugfix", "review", "review-fix"] {
        let file = format!("{name}.lua");
        let source = std::fs::read_to_string(dir.join(&file)).unwrap();
        let yaml = std::fs::read_to_string(root.join(format!("{name}.yml"))).unwrap();
        // When
        let loaded = load_lua_workflow(&file, &source, &dir).unwrap();
        // Then
        assert_eq!(loaded.yaml, yaml, "{name}");
        assert_eq!(loaded.workflow.name, name);
    }
}

#[test]
pub fn test_lua変換_深いcontractの展開を容量エラーで打ち切る() {
    // Given
    let source = r#"local r=require('releash')
local item=r.schema.string{}
for i=1,1000 do item=r.schema.array{items=item} end
return r.workflow{name='deep',description='test',main=r.command{command='true',artifact=item}}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "schema expansion limit exceeded");
}

#[test]
pub fn test_lua定義_128キビバイトを超える定義を読み込んで一覧に表示する() {
    use releashd::test_support::integration::workflow::{
        WorkflowDefinitionFileQueryService, WorkflowDefinitionQueryService,
    };
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("example.lua");
    let source = format!(
        r#"local r = require('releash')
return r.workflow{{ name = 'example', description = 'large definition', main = r.sequence{{
  children = {{ r.child{{ node = r.command{{ name = 'check', command = 'true' }} }} }},
}} }}
--{}
"#,
        " ".repeat(128 * 1024)
    );
    std::fs::write(&path, &source).unwrap();

    // When
    let loaded =
        releashd::test_support::integration::workflow::load_workflow(&path, tmp.path()).unwrap();
    let summaries = WorkflowDefinitionFileQueryService::new(tmp.path(), tmp.path())
        .list_workflows(&[])
        .unwrap();

    // Then
    assert!(source.len() > 128 * 1024);
    assert_eq!(loaded.name, "example");
    let custom: Vec<_> = summaries
        .iter()
        .filter(|summary| !summary.builtin)
        .collect();
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].name, "example");
    assert_eq!(custom[0].description, "large definition");
}

#[test]
pub fn test_lua定義_無名の子の入れ子が展開上限を超えると評価エラーを返す() {
    // Given
    let source = r#"local r=require('releash')
local node=r.command{command='true'}
for i=1,100 do node=r.sequence{children={r.child{node=node}}} end
return r.workflow{name='review',description='test',main=node}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "node nesting limit exceeded");
}

#[test]
fn test_lua容量制限_入力を持つ子の再利用で展開上限を超えたら拒否する() {
    // Given
    let source = r#"local r=require('releash')
local inputs={}
for i=1,100 do inputs['key'..i]=r.request end
local child=r.child{node=r.command{command='true'},inputs=inputs}
local children={}
for i=1,991 do children[i]=child end
return r.workflow{name='review',description='test',main=r.sequence{children=children}}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_lua契約_名前を付けたオブジェクトを二十段入れ子にしても読み込める() {
    // Given
    let source = r#"local r=require('releash')
local item=r.schema.string{}
for i=1,20 do item=r.schema.object{name='level'..i,properties={value=item}} end
return r.workflow{name='review',description='test',main=r.command{command='true',artifact=item}}"#;
    // When
    let loaded = load_unconsumed_source(source).unwrap();
    // Then
    assert_eq!(loaded.workflow.schemas.len(), 20);
}

#[test]
fn test_lua容量制限_名前付き契約を複数の項目で再利用しても展開量を制限する() {
    // Given
    let source = r#"local r=require('releash')
local item=r.schema.string{}
for i=1,20 do item=r.schema.object{name='level'..i,properties={left=item,right=item}} end
return r.workflow{name='review',description='test',main=r.command{command='true',artifact=item}}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "schema expansion limit exceeded");
}

#[test]
fn test_lua容量制限_再利用した分岐の選択肢を展開数に含める() {
    // Given
    let source = r#"local r=require('releash')
local judge=r.command{command='judge'}
local done=r.command{command='done'}
local cases={}
for i=1,100 do cases[i]=done end
local rule=r.switch{on=judge.exit_code,cases=cases}
local rules={}
for i=1,991 do rules[i]=rule end
local main=r.sequence{children={r.child{node=judge,rules=rules},r.child{node=done}}}
return r.workflow{name='review',description='test',main=main}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_lua容量制限_再利用した条件式の全要素を展開数に含める() {
    // Given
    let source = r#"local r=require('releash')
local judge=r.command{command='judge'}
local done=r.command{command='done'}
local terms={}
for i=1,98 do terms[i]=judge.ok end
local rule=r.when{on=r.all{r.any(terms),judge.ok},on_true=done,next=done}
local rules={}
for i=1,981 do rules[i]=rule end
local main=r.sequence{children={r.child{node=judge,rules=rules},r.child{node=done}}}
return r.workflow{name='review',description='test',main=main}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_lua容量制限_同じ子を繰り返すときも参照ごとに条件式を数える() {
    // Given
    let source = r#"local r=require('releash')
local judge=r.command{command='judge'}
local done=r.command{command='done'}
local terms={}
for i=1,98 do terms[i]=judge.ok end
local rule=r.when{on=r.all{r.any(terms),judge.ok},on_true=done,next=done}
local child=r.child{node=judge,rules={rule}}
local children={}
for i=1,971 do children[i]=child end
children[972]=r.child{node=done}
return r.workflow{name='review',description='test',main=r.sequence{children=children}}"#;
    // When
    let error = load_unconsumed_source(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}
