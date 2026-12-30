use super::*;

const ENTRY: &str = "00000000-0000-4000-8000-000000000001";

fn command_nodes() -> Value {
    serde_json::json!([{"id":ENTRY,"name":"main","kind":{"command":{"run":"true"}},"input":[],"approval":false,"isolated":false}])
}

fn started_detail(nodes: Value) -> String {
    serde_json::json!({
        "definitionId": ENTRY,
        "root": {
            "workspaceIdentity": "/repo", "worktreePath": "/repo",
            "request": "", "launchedAs": "workflow",
            "workflowName": "example",
            "definition": { "name": "example", "description": "", "entry": ENTRY, "schemas": {}, "nodes": nodes }
        }
    })
    .to_string()
}

#[test]
fn test_保存定義_一部のnodeだけを解釈せず定義全体を拒否する() {
    // Given
    for nodes in [
        serde_json::json!({"main": {"sequence": {"children": ["build"], "output": "build"}}, "build": {"command": "true"}}),
        serde_json::json!({"main": {"command": "true"}, "unused": {"unrecognized_kind": {}}}),
        serde_json::json!({"main": {"command": "true", "completion": "approval"}}),
        serde_json::json!({"main": {"fanout": {"children": ["build"], "future_field": true}}, "build": {"command": "true"}}),
    ] {
        let detail = started_detail(nodes);
        // When / Then
        assert!(decode_started(&detail).is_err());
        assert!(definition_error(&detail)
            .unwrap()
            .unwrap()
            .contains("Workflow definition is unavailable"));
        let NodeFact::Started(started) = decode_terminal_started(&detail).unwrap() else {
            panic!()
        };
        assert!(started.root.unwrap().definition.is_none());
    }
}

#[test]
fn test_保存定義_全体を解釈できる場合はentryを保持する() {
    // Given
    let detail = started_detail(command_nodes());
    // When
    let NodeFact::Started(started) = decode_started(&detail).unwrap() else {
        panic!()
    };
    // Then
    assert_eq!(
        started.root.unwrap().definition.unwrap().entry().as_str(),
        ENTRY
    );
    assert!(definition_error(&detail).unwrap().is_none());
}

#[test]
fn test_木の列挙_実行定義を解釈せず所属情報を取得できる() {
    // Given
    let detail = started_detail(Value::String("unsupported definition format".into()));
    // When
    let header = read_tree_header(&detail).unwrap().unwrap();
    // Then
    assert_eq!(header.workspace_identity, "/repo");
    assert_eq!(header.launched_as, ExecutionTreeLaunch::Workflow);
}

#[test]
fn test_保存定義_壊れたroot情報は定義の非互換と混同しない() {
    // Given / When / Then
    assert!(definition_error("{").is_err());
    let detail = started_detail(command_nodes())
        .replace("\"launchedAs\":\"workflow\"", "\"launchedAs\":\"unknown\"");
    assert!(definition_error(&detail).is_err());
}

#[test]
fn test_終端の開始事実_定義の形式によらず記録名だけを読み本文を復元しない() {
    // Given
    let valid = started_detail(command_nodes());
    assert!(decode_started(&valid).is_ok());
    let mut details = vec![
        valid,
        started_detail(serde_json::json!({"main": {"command": "true"}})),
        started_detail(serde_json::json!({"main": {"completion": "approval"}})),
    ];
    for definition in [
        serde_json::json!({"name": "different-name", "entry": "main", "nodes": {"main": {"command": "true"}}}),
        serde_json::json!({"name": 42}),
        serde_json::json!("unsupported definition"),
        Value::Null,
    ] {
        let mut detail: Value = serde_json::from_str(&started_detail(Value::Null)).unwrap();
        detail["root"]["definition"] = definition;
        details.push(detail.to_string());
    }
    for detail in details {
        // When
        let NodeFact::Started(started) = decode_terminal_started(&detail).unwrap() else {
            panic!("expected started");
        };
        // Then
        let root = started.root.unwrap();
        assert_eq!(root.workflow_name, "example");
        assert!(root.definition.is_none());
    }
}

#[test]
fn test_終端started_旧ログの名前を定義本文から補完しない() {
    // Given
    let mut detail: Value = serde_json::from_str(&started_detail(command_nodes())).unwrap();
    detail["root"]
        .as_object_mut()
        .unwrap()
        .remove("workflowName");
    // When
    let NodeFact::Started(started) = decode_terminal_started(&detail.to_string()).unwrap() else {
        panic!()
    };
    // Then
    let root = started.root.unwrap();
    assert!(root.workflow_name.is_empty());
    assert!(root.definition.is_none());
    assert!(decode_started(&detail.to_string()).is_ok());
}

#[test]
fn test_保存定義_同じ表示名のsessionも定義idで読み分ける() {
    // Given
    let other = "00000000-0000-4000-8000-000000000002";
    let detail = started_detail(serde_json::json!([
        {"id": ENTRY, "name": "report", "kind": {"session": {"provider": "claude"}}},
        {"id": other, "name": "report", "kind": {"session": {"provider": "codex"}}}
    ]));
    let root = read_tree_context(&detail).unwrap().unwrap();

    // When / Then
    assert_eq!(
        root.node(other).unwrap()["kind"]["session"]["provider"],
        "codex"
    );
    assert!(root.node("report").is_none());
}

#[test]
fn test_起動時の本文_保存された指定の型とパスの誤りを区別する() {
    for (system, reason) in [
        (serde_json::json!(42), "invalid type"),
        (serde_json::json!(["../a.md"]), "../a.md"),
    ] {
        // Given
        let detail = started_detail(
            serde_json::json!([{"id":ENTRY,"kind":{"session":{"prompts":{"system":system}}}}]),
        );
        let record: Value = serde_json::from_str(&detail).unwrap();
        let root: TreeRootContext = serde_json::from_value(record["root"].clone()).unwrap();
        // When
        let error = root.system_prompts(ENTRY).unwrap_err();
        // Then
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn test_開始事実_変更前の単独sessionは同じ定義idとproviderで再開できる() {
    use crate::domain::provider_lifecycle::ProviderKind;
    // Given
    let detail = started_detail(
        serde_json::json!([{"id":ENTRY,"name":"session","kind":{"session":{"provider":"codex","facets":{}}},"completion":{},"worktree":"shared","input":[]}]),
    );
    let session = detail.replace("\"launchedAs\":\"workflow\"", "\"launchedAs\":\"session\"");
    // When
    let NodeFact::Started(started) = decode_started(&session).unwrap() else {
        panic!()
    };
    let root = started.root.unwrap();
    // Then
    assert!(definition_error(&session).unwrap().is_none());
    assert_eq!(root.worktree_path, "/repo");
    let definition = root.definition.unwrap();
    assert_eq!(definition.entry(), &started.definition_id);
    assert_eq!(
        definition.entry_node().unwrap().session().unwrap().provider,
        ProviderKind::Codex
    );
    assert!(definition_error(&detail).unwrap().is_some());
    assert!(decode_started(&session.replace("codex", "unknown")).is_err());
}

#[test]
fn test_保存定義_node直下に成果の契約を持つ旧workflowは復元しない() {
    // Given
    let mut nodes = command_nodes();
    nodes[0]["artifact"] = "result".into();
    let detail = started_detail(nodes);
    // When / Then
    assert!(definition_error(&detail).unwrap().is_some());
    assert!(decode_started(&detail).is_err());
}
