use super::*;

#[tokio::test]
async fn test_履歴タイトル取得_不正なタイトル要求だけを拒否する() {
    // Given
    let gateway = LocalAgentSessionHistoryGateway::new(PathBuf::new(), PathBuf::new());
    // When
    let empty_worktree = gateway
        .list_session_titles(ProviderKind::Claude, " ", &["claude-1".to_string()])
        .await;
    let empty_id = gateway
        .list_session_titles(ProviderKind::Codex, "/repo/worktree", &[" ".to_string()])
        .await;

    // Then
    assert_eq!(
        empty_worktree,
        Err(AgentSessionHistoryGatewayError::InvalidRequest)
    );
    assert_eq!(
        empty_id,
        Err(AgentSessionHistoryGatewayError::InvalidRequest)
    );
}
