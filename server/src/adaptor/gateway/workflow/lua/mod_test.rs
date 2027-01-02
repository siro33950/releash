use super::*;

#[test]
fn test_lua参照パス_分岐とルートを正しい段順に復元する() {
    let mut paths = SourcePaths::new();
    let node = paths.root(SourceRoot::Node(0));
    let input = paths.root(SourceRoot::Input(0));
    let prefix = paths.child(node, "outer");
    let left = paths.child(prefix, "left");
    let right = paths.child(prefix, "right");
    let input_field = paths.child(input, "outer");

    assert_eq!(paths.child(prefix, "left"), left);
    assert_eq!(paths.fields(left), ["outer", "left"]);
    assert_eq!(paths.fields(right), ["outer", "right"]);
    assert_eq!(paths.fields(input_field), ["outer"]);
    for root in [
        node,
        input,
        SourceDraft::Request.path(),
        SourceDraft::Items.path(),
    ] {
        assert!(paths.fields(root).is_empty());
    }
    assert_eq!(SourceDraft::Request.path(), SourcePaths::REQUEST);
    assert_eq!(SourceDraft::Items.path(), SourcePaths::ITEMS);
}

#[test]
fn test_lua参照パス_共有しても参照ごとの位置を保持する() {
    for kind in [HANDLE_NODE, HANDLE_INPUT] {
        let mut host = WorkflowLuaHost::new();
        let root = LuaHostHandle {
            kind: kind.to_string(),
            index: 0,
        };
        for line in [3, 7] {
            host.index(
                &root,
                "field",
                LuaSourceLocation {
                    source: "review.lua".to_string(),
                    line,
                },
            )
            .unwrap();
        }
        let first = &host.sources[2];
        let second = &host.sources[3];
        assert_eq!(first.path(), second.path());
        for (source, line) in [(first, 3), (second, 7)] {
            let location = match source {
                SourceDraft::Node { location, .. } | SourceDraft::Input { location, .. } => {
                    location
                }
                _ => panic!("expected indexed source"),
            };
            assert_eq!(location.line, line);
            assert_eq!(location.source, "review.lua");
        }
    }
}

#[test]
fn test_lua参照パス_深いチェーンを線形に保持してarena上限で拒否する() {
    for kind in [HANDLE_NODE, HANDLE_INPUT] {
        let mut host = WorkflowLuaHost::new();
        let mut current = LuaHostHandle {
            kind: kind.to_string(),
            index: 0,
        };
        let location = LuaSourceLocation {
            source: "review.lua".to_string(),
            line: 4,
        };
        let roots = host.source_paths.parents.len() + 1;
        let depth = MAX_HOST_ARENA_ENTRIES - host.arena_entries();
        for _ in 0..depth {
            let LuaData::Handle(next) = host.index(&current, "field", location.clone()).unwrap()
            else {
                panic!("expected source handle");
            };
            current = next;
        }
        let path = host.sources[current.index].path();
        assert_eq!(host.source_paths.parents.len(), depth + roots);
        assert_eq!(host.source_paths.fields(path), vec!["field"; depth]);
        let error = host.index(&current, "field", location.clone()).unwrap_err();
        assert_eq!(error.category, "WFS010");
        assert_eq!(error.location, Some(location));
        assert_eq!(host.arena_entries(), MAX_HOST_ARENA_ENTRIES);
        assert_eq!(host.source_paths.parents.len(), depth + roots);
    }
}

use crate::domain::workflow as wf;
use crate::domain::workflow::WorkflowDefinitionContent;

fn load_with_limits(
    name: &str,
    source: &str,
    limits: LuaLimits,
) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    load_with_origins(name, source, &WorkflowLuaHost::new().origins, limits)
}

fn load(source: &str) -> Result<LuaWorkflowDefinition, LuaWorkflowError> {
    load_with_limits("review.lua", source, LuaLimits::default())
}

#[test]
fn test_lua未消費参照_sequenceのchildの予約fieldを受理する() {
    // Given
    let source = r#"local r = require('releash')
local c = r.command{ name = 'check', run = 'true' }
local s = r.sequence{ children = { r.child{node=c,next=r.exit} } }
local ref = s.check.ok
return r.workflow{ description = 'example', main = s }
"#;

    // When
    let loaded = load(source).unwrap();

    // Then
    assert!(wf::validation::validate_all(&loaded.workflow).is_empty());
}

#[test]
fn test_lua未消費参照_入れ子のsequenceとartifactの多段fieldを受理する() {
    // Given
    let source = r#"local r = require('releash')
local result = r.schema.object{ properties = {
  nested = r.schema.object{ properties = { passed = r.schema.boolean() } },
} }
local c = r.command{ name = 'check', run = 'true', artifact = result }
local s = r.sequence{ name = 'part', children = { r.child{ node = c,next=r.exit } } }
local main = r.sequence{ children = { r.child{ node = s,next=r.exit } } }
local ref = main.part.check.nested.passed
return r.workflow{ description = 'example', main = main }
"#;

    // When
    let loaded = load(source).unwrap();

    // Then
    assert!(wf::validation::validate_all(&loaded.workflow).is_empty());
}

#[test]
fn test_lua未消費参照_sequenceの未使用のfieldは定義に含めない() {
    // Given
    for path in ["s.missing.ok", "s.check.missing", "s.check.ok.missing"] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', run = 'true' }}
local s = r.sequence{{ children = {{ r.child{{ node = c,next=r.exit }} }} }}
local ref = {path}
return r.workflow{{ description = 'example', main = s }}
"#
        );

        // When
        let loaded = load(&source).unwrap();
        // Then
        assert_eq!(loaded.workflow.nodes.len(), 2);
    }
}

#[test]
fn test_lua未消費参照_mainから到達しないdraftは検証しない() {
    // Given
    let source = r#"local r = require('releash')
local draft = r.command{ name = 'draft', run = 'true' }
local ref = draft.missing
return r.workflow{ description = 'example', main = r.command{ run = 'true' } }
"#;

    // When
    let loaded = load(source).unwrap();

    // Then
    assert_eq!(loaded.workflow.nodes.len(), 1);
    assert!(wf::validation::validate_all(&loaded.workflow).is_empty());
}

#[test]
fn test_lua未消費参照_fanoutのchildの未配線参照を従来どおり受理する() {
    // Given
    let source = r#"local r = require('releash')
local c = r.command{ name = 'check', run = 'true' }
local ref = c.ok
return r.workflow{ description = 'example', main = r.fanout{ children = { r.child{ node = c } } } }
"#;

    // When
    let loaded = load(source).unwrap();

    // Then
    assert!(wf::validation::validate_all(&loaded.workflow).is_empty());
}

#[test]
fn test_lua未消費参照_未使用のinputは定義に含めない() {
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
return r.workflow{{ description = 'example', main = r.command{{ run = 'true' }} }}
"#
        );

        // When
        let result = load(&source);

        // Then
        assert!(result.unwrap().workflow.schemas.is_empty());
    }
}

#[test]
fn test_lua未消費参照_fanoutの名前キーと添字キーと入れ子を受理する() {
    // Given
    for (items, path) in [
        ("", "main.fan.check.ok"),
        ("input={r.input('list')},", "main.fan['0'].ok"),
        ("input={r.input('list')},", "main.fan['100'].ok"),
        ("", "main.fan"),
    ] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', run = 'true', input = {{ r.input('item') }} }}
local fan = r.fanout{{ name = 'fan', {items} children = {{ r.child{{ node = c }} }} }}
local main = r.sequence{{ children = {{ r.child{{ node = fan,next=r.exit }} }} }}
local ref = {path}
return r.workflow{{ description = 'example', main = main }}
"#
        );

        // When
        let loaded = load(&source);

        // Then
        assert!(loaded.is_ok(), "{path}: {loaded:?}");
    }
}

#[test]
fn test_lua未消費参照_fanoutの未使用のfieldは定義に含めない() {
    // Given
    for (items, path) in [
        ("", "fan.missing.ok"),
        ("input={r.input('list')},", "fan['007'].ok"),
        ("", "fan.check.ok.missing"),
    ] {
        let source = format!(
            r#"local r = require('releash')
local c = r.command{{ name = 'check', run = 'true' }}
local fan = r.fanout{{ {items} children = {{ r.child{{ node = c }} }} }}
local ref = {path}
return r.workflow{{ description = 'example', main = fan }}
"#
        );

        // When
        let loaded = load(&source).unwrap();
        // Then
        assert_eq!(loaded.workflow.nodes.len(), 2);
    }
}

#[test]
fn test_lua定義_削除した関数で遷移や条件を定義できない() {
    // Given
    for key in ["when", "switch", "all", "any", "next", "loop_guard"] {
        let source = format!("local r=require('releash') return r.{key}{{}}");
        // When
        let error = load(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS010");
    }
}
#[test]
fn test_lua定義_無名の子に識別子と連番を付ける() {
    // Given
    // When
    let loaded = load(
        r#"
local r = require("releash")
local first = r.command{ run = "echo first" }
local second = r.command{ run = "echo second" }
return r.workflow{
  description = "Review",
  main = r.sequence{
    children = {
      r.child{ node = first,next=second },
      r.child{ node = second,next=r.exit },
    },
  },
}
"#,
    )
    .unwrap();

    // Then
    assert_eq!(loaded.workflow.entry, "main");
    assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    assert!(loaded.workflow.node_by_name("node").is_some());
    assert!(loaded.workflow.node_by_name("node-2").is_some());
}

#[test]
fn test_lua定義_未知の項目を呼び出し行で拒否する() {
    // Given
    // When
    let error = load(
        r#"
local r = require("releash")
local child = r.command{ run = "echo", unknown = true }
return r.workflow{ description = "Review", main = child }
"#,
    )
    .unwrap_err();

    // Then
    assert_eq!(error.code, "WFS002");
    assert_eq!(error.location.unwrap().line, 3);
}

#[test]
fn test_lua権限_指定した4値をセッション定義に保持する() {
    // Given
    for (value, expected) in [
        ("manual", SessionPermission::Manual),
        ("auto", SessionPermission::Auto),
        ("bypass", SessionPermission::Bypass),
        ("read-only", SessionPermission::ReadOnly),
    ] {
        let source = format!(
            r#"
local r = require("releash")
return r.workflow{{ description = "Review", main = r.session{{ provider = 'claude', permission = "{value}" }} }}
"#
        );

        // When
        let loaded = load(&source).unwrap();
        // Then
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
fn test_lua権限_未知値とプロバイダー固有値を指定行で拒否する() {
    // Given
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
return r.workflow{{ description = "Review", main = r.session{{ provider = 'claude', permission = "{invalid}" }} }}
"#
        );

        // When
        let error = load(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS004");
        assert_eq!(error.field.as_deref(), Some("permission"));
        assert!(error.message.contains(invalid));
        assert_eq!(error.location.unwrap().line, 3);
    }
}

#[test]
fn test_lua定義_require失敗と不正な戻り値を別の診断にする() {
    // Given
    // When
    let require_error = load("local value = require('../outside')\nreturn value").unwrap_err();
    let return_error = load("return {}").unwrap_err();

    // Then
    assert_eq!(require_error.code, "WFS011");
    assert_eq!(require_error.location.unwrap().line, 1);
    assert_eq!(return_error.code, "WFS010");
    assert_eq!(return_error.location.unwrap().line, 1);
}

#[test]
fn test_lua定義_未使用のfieldを読み飛ばす() {
    // Given
    let source = r#"
local r = require("releash")
local child = r.command{
  run = "echo",
  artifact = r.schema.object{ properties = { ok = r.schema.boolean() } },
}
local invalid = child.missing
return r.workflow{ description = "Review", main = child }
"#;
    // When
    let loaded = load(source).unwrap();
    // Then
    assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
}

#[test]
fn test_lua定義_未解決のprompt名を共通検査に渡す() {
    // Given
    let source = r#"
local r = require("releash")

local child = r.session{
  provider = 'claude',
  prompts = { user = {'missing'} },
}
return r.workflow{ description = "Review", main = child }
"#;
    // When
    let loaded = load(source).unwrap();
    // Then
    assert_eq!(
        loaded
            .workflow
            .entry_node()
            .unwrap()
            .session()
            .unwrap()
            .prompts
            .user
            .first()
            .map(String::as_str),
        Some("missing")
    );
}

#[test]
fn test_lua定義_配列の契約とfanoutの要素の配線を読み込む() {
    // Given
    // When
    let loaded = load(
        r#"
local r = require("releash")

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
  run = "scan",
  artifact = r.schema.object{
    properties = { payload = payload },
  },
}
local worker = r.session{
  provider = 'codex',
  prompts = { user = {'review'} },
  input = { r.input("topic", topic) },
}
local spread = r.fanout{
  input = {r.input("topics")},
  children = {
    r.child{ node = worker, each=r.input("topics"), inputs = { topic = r.item } },
  },
}
return r.workflow{
  description = "Review",
  main = r.sequence{ children = {
    r.child{ node = scan,next=spread },
    r.child{ node = spread,inputs={topics=scan.payload.topics},next=r.exit },
  } },
}
"#,
    )
    .unwrap();

    // Then
    let mut names = loaded
        .workflow
        .nodes
        .iter()
        .map(|node| node.name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    let mut expected = ["main", "node", "node-3", "node-2"];
    expected.sort_unstable();
    assert_eq!(names, expected);
    let validation_errors = wf::validation::validate_all(&loaded.workflow);
    assert!(validation_errors.is_empty(), "{validation_errors:#?}");
    assert!(loaded.workflow.schemas.contains_key("topic-detail"));
}

#[test]
fn test_lua定義_遷移先にだけ使う二つの無名ノードに連番の名前を付ける() {
    // Given
    let source = r#"
local r = require("releash")
local check = r.command{ name = "check", run = "check" }
local yes = r.command{ run = "yes" }
local no = r.command{ run = "no" }
return r.workflow{ description = "Review", main = r.sequence{ children = {
  r.child{node=check,next={check=check.ok,pass=yes,fail=no}},r.child{node=yes,next=r.exit},r.child{node=no,next=r.exit},
} } }
"#;

    // When
    let loaded = load(source).unwrap();

    // Then
    let main = loaded.workflow.root_sequence().unwrap();
    let wf::Next::Check {
        pass: wf::Target::Node(then),
        fail: wf::Target::Node(next),
        ..
    } = &main.children[0].next
    else {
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
            .run,
        "yes"
    );
    assert_eq!(
        loaded
            .workflow
            .node_by_name(next)
            .unwrap()
            .command_spec()
            .unwrap()
            .run,
        "no"
    );
}

#[test]
fn test_lua多段参照_whenとswitchを共有domain検証へ渡せる() {
    // Given
    let source = r#"
local r = require("releash")
local route = r.schema.object{ properties = {
  flag = r.schema.boolean(),
  status = r.schema.string{ enum = { "A" } },
}, required = { "flag", "status" } }
local result = r.schema.object{ properties = { route = route } }
local yes = r.command{ name = "yes", run = "yes" }
local no = r.command{ name = "no", run = "no" }
local when_source = r.command{ name = "when-source", run = "source", artifact = result }
local switch_source = r.command{ name = "switch-source", run = "source", artifact = result }
return r.workflow{ description = "routing", main = r.sequence{ children = {
  r.child{ node=when_source,next={check=when_source.route.flag,pass=switch_source,fail=switch_source}},
  r.child{ node=switch_source,next={match=switch_source.route.status,cases={A=yes},default=no}},
  r.child{node=yes,next=r.exit},
  r.child{node=no,next=r.exit},
} } }
"#;
    // When
    let loaded = load(source).unwrap();

    let errors = wf::validation::validate_all(&loaded.workflow);

    // Then
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn test_lua配線_合成子の入力契約の項目名を保持する() {
    // Given
    // When
    let loaded = load(
        r#"
local r = require("releash")
local payload = r.input("payload", r.schema.object{
  properties = { message = r.schema.string{} },
  required = { "message" },
})
local leaf = r.command{ run = "echo", input = { r.input("value") } }
return r.workflow{
  description = "Review",
  main = r.sequence{
    input = { payload },
    children = { r.child{ node = leaf,next=r.exit, inputs = { value = payload.message } } },
  },
}
"#,
    )
    .unwrap();

    let sequence = loaded.workflow.entry_node().unwrap().sequence().unwrap();
    // Then
    assert_eq!(sequence.children[0].inputs[0].1.raw(), "payload.message");
}

#[test]
fn test_lua多段参照_child配線を保持して実行時に末端値を解決する() {
    // Given
    let loaded = load(
        r#"
local r = require("releash")
local result = r.schema.object{ properties = {
  payload = r.schema.object{ properties = {
    nested = r.schema.object{ properties = { title = r.schema.string{} } },
  } },
} }
local source = r.command{ name = "source", run = "source", artifact = result }
local target = r.command{ name = "target", run = "target", input = { r.input("title") } }
return r.workflow{ description = "wiring", main = r.sequence{ children = {
  r.child{ node = source,next=target },
  r.child{ node = target,next=r.exit, inputs = { title = source.payload.nested.title } },
} } }
"#,
    )
    .unwrap();
    let validation_errors = wf::validation::validate_all(&loaded.workflow);
    let sequence = loaded.workflow.entry_node().unwrap().sequence().unwrap();
    let target_entry = &sequence.children[1];

    let definition = loaded
        .workflow
        .load(&mut || wf::NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap())
        .unwrap();
    let source = definition.ids_by_display_name("source").pop().unwrap();
    let artifacts = HashMap::from([(
        source,
        crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
            serde_json::json!({"payload": {"nested": {"title": "resolved"}}}),
        ),
    )]);
    // When
    let bindings = wf::services::reference::resolve_entry_bindings(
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
fn test_lua配線_型なしinputのfieldを保持する() {
    // Given
    let source = r#"
local r = require("releash")
local payload = r.input("payload")
local leaf = r.command{ run = "echo", input = { r.input("value") } }
return r.workflow{
  description = "Review",
  main = r.sequence{
    input = { payload },
    children = { r.child{ node = leaf,next=r.exit, inputs = { value = payload.message } } },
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
fn test_lua定義_名前付きの起点もmainとして読み込む() {
    // Given
    let source = r#"
local r = require("releash")
return r.workflow{
  description = "Review",
  main = r.command{ name = "root", run = "true" },
}
"#;
    // When
    let loaded = load(source).unwrap();
    // Then
    assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
}

#[test]
fn test_lua定義_mainの省略は必須引数の診断になる() {
    // Given
    let source = r#"
local r = require("releash")
return r.workflow{ description = "Review" }
"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS003");
    assert_eq!(error.field.as_deref(), Some("main"));
    assert_eq!(error.message, "missing required field 'main'");
    let location = error.location.unwrap();
    assert_eq!(location.source, "review.lua");
    assert_eq!(location.line, 3);
}

#[test]
fn test_lua未消費参照_多段の末尾が既知でも未知でも読み込める() {
    // Given
    let source = r#"
local r = require("releash")
local child = r.command{
  run = "echo",
  artifact = r.schema.object{ properties = {
    nested = r.schema.object{ properties = { value = r.schema.string{} } },
  } },
}
local REF
return r.workflow{ description = "Review", main = child }
"#;
    // When
    for expression in [
        "nested = child.nested.value",
        "invalid = child.nested.missing",
    ] {
        let loaded = load(&source.replace("local REF", &format!("local {expression}"))).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }
}

#[test]
fn test_lua消費済み参照_多段artifactとinputを共有domain検証へ渡す() {
    // Given
    let source = r#"
local r = require("releash")
local text = r.schema.string{}
local payload = r.schema.object{
  name = "payload",
  properties = { nested = r.schema.object{ properties = { value = text } } },
}
local source = r.command{
  name = "source", run = "source",
  artifact = r.schema.object{ properties = { payload = payload } },
}
local input = r.input("input", payload)
local target = r.command{
  name = "target", run = "echo {{ input.nested.value }}",
  input = { input }, env = { VALUE = input.nested.value },
}
return r.workflow{
  description = "Review",
  main = r.sequence{ children = {
    r.child{ node = source,next=target },
    r.child{ node = target,next=r.exit, inputs = { input = source.payload } },
  } },
}
"#;
    // When
    let loaded = load(source).unwrap();

    let errors = wf::validation::validate_all(&loaded.workflow);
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
fn test_lua定義_fanoutの旧itemsは宣言行で拒否する() {
    // Given
    let source = "local r=require('releash')
return r.workflow{description='test',main=r.fanout{items={},children={}}}";
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS002");
    assert_eq!(error.location.unwrap().line, 2);
    assert_eq!(error.message, "unknown field 'items'");
}

#[test]
fn test_lua定義_同じyamlと定義と実行開始結果が一致する() {
    // Given
    // When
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
  run = "echo inspect",
  artifact = result,
  input = { r.input("request_text") },
}
return r.workflow{
  description = "Review",
  main = r.sequence{ children = {
    r.child{ node = inspect,approval=true,next=r.exit, inputs = { request_text = r.request } },
  } },
}
"#,
    )
    .unwrap();
    let mut yaml: WorkflowDefinitionContent =
        crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
            r#"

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
            approval: true
            next: exit
            inputs: {request_text: request}
  inspect:
    command: {run: echo inspect}
    artifact: result
    input: [request_text]
"#,
        )
        .unwrap();

    yaml.name = "review".into();
    // Then
    assert_eq!(loaded.workflow, yaml);

    use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
    use crate::domain::workflow::entities::workflow_execution::ExecutionTreeRestore;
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
                wf::NodeExecutionId::new(format!("node-{lua_index}")).unwrap()
            },
            &mut lua_ids,
            1.0,
        )
        .unwrap();
    let yaml_started = yaml_execution
        .start_root(
            &mut || {
                yaml_index += 1;
                wf::NodeExecutionId::new(format!("node-{yaml_index}")).unwrap()
            },
            &mut yaml_ids,
            1.0,
        )
        .unwrap();

    assert_eq!(lua_started, yaml_started);
    assert_eq!(lua_execution, yaml_execution);
}

#[test]
fn test_lua容量制限_builderの総数が上限を超える定義を拒否する() {
    // Given

    // When
    let error = load(
        r#"
local r = require("releash")
for _ = 1, 200000 do
  r.command{ run = "x" }
end
return r.workflow{
  description = "Review",
  main = r.sequence{ children = { r.child{ node = r.command{ run = "true" } } } },
}
"#,
    )
    .unwrap_err();

    // Then
    assert_eq!(error.code, "WFS010");
    assert!(error.message.contains("builder values"));
}

#[test]
fn test_lua容量制限_一つの子のinputsで上限を超える定義を拒否する() {
    // Given

    // When
    let error = load(
        r#"
local r = require("releash")
local target = r.command{ run = "x" }
-- arena を上限の手前まで埋めてから、1 回の r.child で残りを超える inputs を渡す。
for _ = 1, 99000 do
  r.command{ run = "x" }
end
local inputs = {}
for i = 1, 5000 do
  inputs["p" .. i] = target
end
return r.workflow{
  description = "Review",
  main = r.sequence{ children = { r.child{ node = target,next=r.exit, inputs = inputs } } },
}
"#,
    )
    .unwrap_err();

    // Then
    assert_eq!(error.code, "WFS010");
    assert!(error.message.contains("builder values"));
}

#[test]
fn test_lua容量制限_命令数とメモリの上限を超えても次の読み込みは成功する() {
    // Given
    // When
    let infinite = load_with_limits(
        "infinite.lua",
        "while true do end",
        LuaLimits {
            memory_bytes: 64 * 1024 * 1024,
            instructions: 20_000,
        },
    )
    .unwrap_err();
    let oversized = load_with_limits(
        "oversized.lua",
        "return string.rep('x', 16777216)",
        LuaLimits {
            memory_bytes: 4 * 1024 * 1024,
            instructions: 50_000_000,
        },
    )
    .unwrap_err();
    let following = load(
        r#"
local r = require("releash")
return r.workflow{
  description = "Review",
  main = r.command{ run = "true" },
}
"#,
    );

    // Then
    assert_eq!(infinite.code, "WFS010");
    assert!(infinite.message.contains("instruction limit"));
    assert_eq!(oversized.code, "WFS010");
    assert!(oversized.message.contains("memory limit"));
    assert!(following.is_ok());
}
#[test]
fn test_luaのsession_成果のfieldは辺で参照でき関数として呼ぶと実行エラーになる() {
    // Given
    let source = r#"local r = require('releash')

local result = r.schema.object{ name = 'result', properties = { child = r.schema.boolean(), check = r.schema.boolean() }, required = {'child','check'} }
local work = r.session{ name = 'work', provider = 'codex', prompts = {system={'coding'}}, artifact = result }
local yes = r.command{ name = 'yes', run = 'true' }
local no = r.command{ name = 'no', run = 'true' }
local main = r.sequence{ children = {
  r.child{node=work,next={check=work.check,pass=yes,fail=no}},
  r.child{node=yes,next=r.exit}, r.child{node=no,next=r.exit},
} }
return r.workflow{ description = 'test', main = main }
"#;
    let load = |source: &str| load_with_limits("fields.lua", source, LuaLimits::default());
    // When
    let loaded = load(source).unwrap();
    let call = load(&source.replace("local yes", "work.check{}\nlocal yes")).unwrap_err();
    // Then
    assert!(wf::validation::validate_all(&loaded.workflow).is_empty());
    assert_eq!(call.code, "WFS010");
}

#[test]
fn test_lua定義_削除した定数の参照時に評価を止める() {
    // Given
    for key in ["items", "completion", "worktree", "provider"] {
        let source=format!("local r=require('releash') local unused=r.{key} return r.workflow{{description='test',main=r.command{{run='echo'}}}}");
        // When
        let error = load(&source).unwrap_err();
        // Then
        assert_eq!(error.code, "WFS010");
    }
}

#[test]
fn test_lua変換_深いcontractの展開を容量エラーで打ち切る() {
    // Given
    let source = r#"local r=require('releash')
local item=r.schema.string{}
for i=1,1000 do item=r.schema.array{items=item} end
return r.workflow{description='test',main=r.command{run ='true',artifact=item}}"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "schema expansion limit exceeded");
}

#[test]
fn test_lua定義_無名の子の入れ子が展開上限を超えると評価エラーを返す() {
    // Given
    let source = r#"local r=require('releash')
local node=r.command{run ='true'}
for i=1,100 do node=r.sequence{children={r.child{node=node,next=r.exit}}} end
return r.workflow{description='test',main=node}"#;
    // When
    let error = load(source).unwrap_err();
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
local child=r.child{node=r.command{run ='true'},inputs=inputs}
local children={}
for i=1,991 do children[i]=child end
return r.workflow{description='test',main=r.sequence{children=children}}"#;
    // When
    let error = load(source).unwrap_err();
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
return r.workflow{description='test',main=r.command{run ='true',artifact=item}}"#;
    // When
    let loaded = load(source).unwrap();
    // Then
    assert_eq!(loaded.workflow.schemas.len(), 20);
}

#[test]
fn test_lua容量制限_名前付き契約を複数の項目で再利用しても展開量を制限する() {
    // Given
    let source = r#"local r=require('releash')
local item=r.schema.string{}
for i=1,20 do item=r.schema.object{name='level'..i,properties={left=item,right=item}} end
return r.workflow{description='test',main=r.command{run ='true',artifact=item}}"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "schema expansion limit exceeded");
}

#[test]
fn test_lua容量制限_再利用した分岐の選択肢を展開数に含める() {
    // Given
    let source = r#"local r=require('releash')
local judge=r.command{run ='judge'}
local done=r.command{run ='done'}
local cases={}
for i=1,100 do cases[i]=done end
local child=r.child{node=judge,next={match=judge.exit_code,cases=cases,default=done}}
local children={r.child{node=done,next=r.exit}}
for i=1,1000 do children[i+1]=child end
local main=r.sequence{children=children}
return r.workflow{description='test',main=main}"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_lua容量制限_未使用の子でも保存した辺の容量を合算する() {
    // Given
    let source = r#"local r=require('releash')
 local c=r.command{run='echo'}
 local cases={}
 for i=1,200 do cases[i]=r.exit end
 for i=1,501 do r.child{node=c,next={match=c.code,cases=cases,default=r.exit}} end
 return r.workflow{description='test',main=c}"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert!(error.message.contains("builder values"), "{error}");
}

#[test]
fn test_lua容量制限_再利用する子の未知の項目も展開ごとに数える() {
    // Given
    let source = r#"local r=require('releash')
local payload={}
for i=1,200 do payload[i]={value='unexpected'} end
local child=r.child{node=r.command{run='true'},children=payload}
local children={}
for i=1,501 do children[i]=child end
return r.workflow{description='test',main=r.fanout{children=children}}"#;
    // When
    let error = load(source).unwrap_err();
    // Then
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_lua変換_未知のchildrenの子ハンドルを展開しない() {
    // Given
    let source = r#"local r=require('releash')
local step=r.command{name='step',run='echo'}
local child=r.child{node=step}
local outer=r.child{node=step,children={child,child}}
return r.workflow{description='example',main=r.fanout{children={outer}}}"#;
    // When
    let doc = render(
        "example.lua",
        source,
        &WorkflowLuaHost::new().origins,
        LuaLimits::default(),
    )
    .unwrap();
    let value: Value = serde_saphyr::from_str(&doc.yaml).unwrap();
    // Then
    assert_eq!(
        value["nodes"]["main"]["fanout"]["children"][0]["step"]["children"],
        json!([null, null])
    );
}
