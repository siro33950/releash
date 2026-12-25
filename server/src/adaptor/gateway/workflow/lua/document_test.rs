use super::*;
use crate::domain::workflow::value_objects::diagnostic::{
    DiagnosticSpan, DiagnosticStage, Severity,
};

#[test]
fn test_無名契約_ハッシュ値が重なっても異なる契約を残し同じ契約だけを再利用する() {
    // Given
    let mut host = WorkflowLuaHost::new();
    for _ in 0..2 {
        host.push_schema(SchemaDraft {
            name: None,
            kind: SchemaDraftKind::Integer,
        });
    }
    let mut builder = WorkflowGraphBuilder::new(host, usize::MAX);
    let hash = builder.anonymous.hasher().hash_one(SchemaDef::Integer);
    builder.schemas.push(("other".into(), SchemaDef::Boolean));
    builder.anonymous.insert(hash, vec![0]);

    // When
    let first = builder.register_schema(0, 0).unwrap();
    let second = builder.register_schema(1, 0).unwrap();

    // Then
    assert_eq!(builder.anonymous[&hash], [0, 1]);
    assert_eq!(builder.schemas[first].1, SchemaDef::Integer);
    assert_eq!(first, second);
    assert_eq!(builder.schemas.len(), 2);
}

#[test]
fn test_診断位置_複数の診断に座標ごとの子を割り当て位置のない診断は保つ() {
    // Given
    let document = LuaDocument {
        yaml: r#"nodes:
  main:
    sequence:
      children:
        - command: run
        - command: check
"#
        .into(),

        node_paths: BTreeMap::from([
            ("nodes.main".into(), Some("main".into())),
            (
                "nodes.main.sequence.children[0]".into(),
                Some("main#0".into()),
            ),
            (
                "nodes.main.sequence.children[1]".into(),
                Some("main#1".into()),
            ),
        ]),
        node_locations: BTreeMap::new(),
    };
    let item = |line: Option<usize>| {
        DiagnosticItem::new(
            "WFS006",
            Severity::Error,
            DiagnosticStage::ParseShape,
            line.map(|line| DiagnosticSpan {
                source: None,
                start_line: line,
                start_col: 11,
                end_line: line,
                end_col: 18,
            }),
            "invalid command",
        )
    };
    let unlocated = item(None).node("main");
    let mut diagnostics = [
        item(Some(5)),
        item(Some(6)),
        item(Some(5)),
        unlocated.clone(),
    ];

    // When
    document.assign_node_names(&mut diagnostics);

    // Then
    assert_eq!(diagnostics[0].node_name.as_deref(), Some("main#0"));
    assert_eq!(diagnostics[1].node_name.as_deref(), Some("main#1"));
    assert_eq!(diagnostics[2].node_name.as_deref(), Some("main#0"));
    assert_eq!(diagnostics[3], unlocated);
}

#[test]
fn test_lua容量制限_子の展開が上限ちょうどなら許し一件超えたら拒否する() {
    // Given
    let location = LuaSourceLocation {
        source: "review.lua".into(),
        line: 4,
    };
    let node = |kind| NodeDraft {
        name: None,
        kind,
        artifact: None,
        input: Vec::new(),
        completion: NodeCompletion::default(),
        worktree: None,
        location: location.clone(),
    };
    let graph = |entries: usize| {
        let mut host = WorkflowLuaHost::new();
        let inputs: Vec<_> = (0..99)
            .map(|i| (format!("k{i}"), host.request_source))
            .collect();
        let entries_per_child = 1 + inputs.len();
        host.children.push(ChildDraft {
            node: 1,
            inputs,
            rules: None,
            location: location.clone(),
        });
        host.children.push(ChildDraft {
            node: 1,
            inputs: Vec::new(),
            rules: None,
            location: location.clone(),
        });
        let mut children = vec![0; entries / entries_per_child];
        children.extend(std::iter::repeat_n(1, entries % entries_per_child));
        host.nodes.push(node(NodeDraftKind::Sequence {
            children,
            entry: None,
        }));
        host.nodes.push(node(NodeDraftKind::Command {
            command: "true".into(),
            env: Vec::new(),
        }));
        WorkflowGraphBuilder::new(host, usize::MAX)
    };
    let mut at_limit = graph(MAX_HOST_ARENA_ENTRIES);
    let mut over_limit = graph(MAX_HOST_ARENA_ENTRIES + 1);

    // When
    let accepted = at_limit.collect_nodes(0);
    let rejected = over_limit.collect_nodes(0);

    // Then
    assert_eq!(accepted, Ok(()));
    let error = rejected.unwrap_err();
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "child expansion limit exceeded");
}

#[test]
fn test_診断位置_名前付きnodeと無名の子のpathが重なっても他のnodeの名前で上書きしない() {
    // Given
    let source = r#"local r = require("releash")
local named = r.command{ name = "main.sequence.children[0]", command = "named" }
return r.workflow{
  description = "path collision",
  main = r.sequence{ children = {
    r.child{ node = r.command{ command = "inline" } },
    r.child{ node = named },
  } },
}
"#;
    let document = render(
        "collision.lua",
        source,
        &crate::usecase::workflow::test_helpers::test_origins(),
        Default::default(),
    )
    .unwrap();

    // When
    let diagnosis = super::super::super::diagnostics::diagnose_rendered(&document, None);

    // Then
    let names: Vec<_> = diagnosis
        .diagnostics
        .iter()
        .map(|item| item.node_name.as_deref())
        .collect();
    assert_eq!(names, [Some("main.sequence.children[0]")]);
}

#[test]
fn test_lua容量制限_参照文字列の合計が上限ちょうどなら許し超えたら拒否する() {
    // Given
    let builder = |limit: usize| {
        let host = WorkflowLuaHost::new();
        let request = host.request_source;
        (WorkflowGraphBuilder::new(host, limit), request)
    };
    let (at_limit, request) = builder("request".len() * 2);
    let (over_limit, _) = builder("request".len() * 2 - 1);

    // When
    let accepted = [at_limit.source(request), at_limit.source(request)];
    let rejected = [over_limit.source(request), over_limit.source(request)];

    // Then
    assert_eq!(accepted, [Ok("request".into()), Ok("request".into())]);
    assert_eq!(rejected[0], Ok("request".into()));
    let error = rejected[1].clone().unwrap_err();
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "source expansion limit exceeded");
}

#[test]
fn test_lua容量制限_ruleの参照文字列も合計が上限ちょうどなら許し超えたら拒否する() {
    // Given
    let location = LuaSourceLocation {
        source: "review.lua".into(),
        line: 4,
    };
    let builder = |limit: usize| {
        let mut host = WorkflowLuaHost::new();
        let root = host.source_paths.root(SourceRoot::Node(0));
        let path = host.source_paths.child(root, "status");
        host.sources.push(SourceDraft::Node {
            node: 0,
            path,
            location: location.clone(),
        });
        let source = host.sources.len() - 1;
        (WorkflowGraphBuilder::new(host, limit), source)
    };
    let (at_limit, source) = builder("status".len() * 2);
    let (over_limit, _) = builder("status".len() * 2 - 1);

    // When
    let accepted = [
        at_limit.rule_field(source, 0, &location),
        at_limit.rule_field(source, 0, &location),
    ];
    let rejected = [
        over_limit.rule_field(source, 0, &location),
        over_limit.rule_field(source, 0, &location),
    ];

    // Then
    assert_eq!(accepted, [Ok("status".into()), Ok("status".into())]);
    assert_eq!(rejected[0], Ok("status".into()));
    let error = rejected[1].clone().unwrap_err();
    assert_eq!(error.code, "WFS010");
    assert_eq!(error.message, "source expansion limit exceeded");
}
