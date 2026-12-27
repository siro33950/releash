use super::wire;

#[test]
fn test_文字列への変換_未指定の状態とタブを拒否する() {
    // Given
    let state = wire::ReviewThreadStateDto {
        value: Some(wire::review_thread_state_dto::Value::Unspecified as i32),
    };
    let tab = wire::WorkspaceCenterTab {
        value: Some(wire::workspace_center_tab::Value::Unspecified as i32),
    };
    // When
    let state = String::try_from(state);
    let tab = String::try_from(tab);
    // Then
    assert_eq!(state.unwrap_err(), "Invalid ReviewThreadStateDto");
    assert_eq!(tab.unwrap_err(), "Invalid WorkspaceCenterTab");
}

#[test]
fn test_登録と解除の応答_変更の有無を保つ() {
    // Given
    for changed in [false, true] {
        // When
        let add = wire::AddRepoPathResponse::try_from(changed).unwrap();
        let remove = wire::RemoveRepoPathResponse::try_from(changed).unwrap();
        // Then
        assert_eq!(add.added, changed);
        assert_eq!(remove.removed, changed);
    }
}

#[test]
fn test_worktree作成の応答_要求した順にpathを返す() {
    // Given
    let paths = vec!["/z".to_owned(), "/a".to_owned()];
    // When
    let result = wire::CreateWorktreesResponse::try_from(paths).unwrap();
    // Then
    assert_eq!(result.paths, ["/z", "/a"]);
}

#[test]
fn test_sessionの応答_作成と復元と履歴からの再開で選択を返す() {
    // Given
    let selection = wire::SessionSelection {
        agent_session_id: Some("session".into()),
        node_id: Some("node".into()),
    };
    // When
    let created = wire::CreateAgentSessionResponse::try_from(selection.clone()).unwrap();
    let restored = wire::RestoreAgentSessionResponse::try_from(selection.clone()).unwrap();
    let resumed =
        wire::ResumeAgentSessionHistoryCandidateResponse::try_from(selection.clone()).unwrap();
    // Then
    for result in [created.selection, restored.selection, resumed.selection] {
        assert_eq!(result.as_ref(), Some(&selection));
    }
}

#[test]
fn test_workflow値_整数境界と浮動小数を区別して保持する() {
    use super::wire::WorkflowValue;
    use prost::Message;
    use serde_json::json;
    // Given
    let value = json!({"integers": [i64::MIN, u64::MAX, 3], "numbers": [3.0, 0.25]});
    use crate::adaptor::gateway::workflow::fact_codec::{
        workflow_value_from_json, workflow_value_to_json,
    };
    // When
    let wire = WorkflowValue::try_from(workflow_value_from_json(value.clone())).unwrap();
    let decoded = WorkflowValue::decode(wire.encode_to_vec().as_slice()).unwrap();
    // Then
    assert_eq!(workflow_value_to_json(&decoded.try_into().unwrap()), value);
}
