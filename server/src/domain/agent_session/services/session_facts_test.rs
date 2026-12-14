use super::*;
use crate::domain::agent_session::services::AgentSessionDerivationError;

#[test]
fn test_session接続の再生_別の実行木と開始前の接続を拒む() {
    use crate::domain::agent_session::services::TreeSessionFacts;
    // Given
    let records = crate::domain::workflow::SessionExecutionTreeRootFacts::new(
        "session-1",
        NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        "workspace",
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Claude,
        None,
    )
    .unwrap()
    .into_facts()
    .into_iter()
    .enumerate()
    .map(|(idx, (meta, fact))| NodeFactRecord {
        meta,
        fact,
        seq: idx as i64 + 1,
        timestamp_ms: 0,
    })
    .collect::<Vec<_>>();
    let attached = records
        .iter()
        .find(|record| matches!(record.fact, NodeFact::SessionAttached(_)))
        .unwrap();
    let mut other = TreeSessionFacts::new("another-tree");
    // When / Then
    assert!(matches!(
        other.push(attached),
        Err(AgentSessionDerivationError::FactOfAnotherTree)
    ));
    let mut same = TreeSessionFacts::new(&attached.meta.tree_id);
    assert!(matches!(
        same.push(attached),
        Err(AgentSessionDerivationError::MalformedConnection(_))
    ));
    for tree in [&other, &same] {
        assert!(tree.views().is_empty());
        assert_eq!(
            tree.connections()
                .session_of(&attached.meta.node_execution_id),
            None
        );
    }
}
