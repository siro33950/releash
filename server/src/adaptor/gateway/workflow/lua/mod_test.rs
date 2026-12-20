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
        assert!(paths.is_root(root));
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
        let depth = MAX_HOST_ARENA_ENTRIES - host.arena_entries();
        for _ in 0..depth {
            let LuaData::Handle(next) = host.index(&current, "field", location.clone()).unwrap()
            else {
                panic!("expected source handle");
            };
            current = next;
        }
        let path = host.sources[current.index].path();
        assert_eq!(host.source_paths.parents.len(), depth + 3);
        assert_eq!(host.source_paths.fields(path), vec!["field"; depth]);
        let error = host.index(&current, "field", location.clone()).unwrap_err();
        assert_eq!(error.category, "WFS010");
        assert_eq!(error.location, Some(location));
        assert_eq!(host.arena_entries(), MAX_HOST_ARENA_ENTRIES);
        assert_eq!(host.source_paths.parents.len(), depth + 3);
    }
}

#[test]
fn test_lua容量検査_一件と述語サイズの追加は上限ちょうどまで受理する() {
    // Given
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 7,
    };
    for additional in [1, 7] {
        for (total, accepted) in [(99_999, true), (100_000, true), (100_001, false)] {
            let mut host = WorkflowLuaHost::new();
            let current = total - additional;
            host.predicate_entries = current - host.arena_entries();
            // When
            let result = host.ensure_arena_budget(additional, &location);
            // Then
            assert_eq!(host.arena_entries(), current);
            if accepted {
                assert!(result.is_ok(), "{current} + {additional}: {result:?}");
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.category, "WFS010");
                assert_eq!(
                    error.message,
                    "Lua definition exceeded the limit of 100000 builder values"
                );
                assert_eq!(error.field, None);
                assert_eq!(error.location, Some(location.clone()));
            }
        }
    }
}

#[test]
fn test_lua容量検査_追加件数の算術上限を超えても拒否する() {
    // Given
    let host = WorkflowLuaHost::new();
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 3,
    };
    // When
    let error = host.ensure_arena_budget(usize::MAX, &location).unwrap_err();
    // Then
    assert_eq!(error.category, "WFS010");
    assert_eq!(
        error.message,
        "Lua definition exceeded the limit of 100000 builder values"
    );
    assert_eq!(error.field, None);
    assert_eq!(error.location, Some(location));
}

#[test]
fn test_lua容量検査_空述語と入口の容量エラーの優先順位を保つ() {
    // Given
    let location = LuaSourceLocation {
        source: "budget.lua".to_string(),
        line: 3,
    };
    for function in [FN_ALL, FN_ANY] {
        for (current, code, message) in [
            (
                99_999,
                "WFS002",
                "predicate and/or must contain at least one element",
            ),
            (
                100_000,
                "WFS010",
                "Lua definition exceeded the limit of 100000 builder values",
            ),
        ] {
            let mut host = WorkflowLuaHost::new();
            host.predicate_entries = current - host.arena_entries();
            // When
            let error = host
                .call(
                    function,
                    vec![LuaData::Table(LuaTableData::default())],
                    location.clone(),
                )
                .unwrap_err();
            // Then
            assert_eq!(error.category, code);
            assert_eq!(error.message, message);
            assert_eq!(error.location, Some(location.clone()));
            assert_eq!(error.field, None);
            assert_eq!(host.arena_entries(), current);
            assert!(host.predicates.is_empty());
        }
    }
}
