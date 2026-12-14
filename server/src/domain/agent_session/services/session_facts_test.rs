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

#[test]
fn test_会話の状態_アーカイブと再開と終了で直前の活動を保持する() {
    use crate::domain::agent_session::AgentSessionActivity::{AwaitingInstruction, Working};
    use crate::domain::workflow::{
        AgentActivityObservedFact, ArchiveRequestedFact, ProcessExitedFact,
        SessionExecutionTreeRootFacts,
    };
    use AgentSessionLifecycle::{Archived, Open, Paused};
    // Given
    let root = SessionExecutionTreeRootFacts::new(
        "session-1",
        NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        "workspace",
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Claude,
        None,
    )
    .unwrap();
    let mut tree = TreeSessionFacts::new("session-1");
    let observed =
        |activity| NodeFact::AgentActivityObserved(AgentActivityObservedFact { activity });
    let steps = [
        (root.attached, Open, AwaitingInstruction),
        (root.node_completed, Open, AwaitingInstruction),
        (observed(Working), Open, Working),
        (
            NodeFact::ArchiveRequested(ArchiveRequestedFact { archived_at: 1. }),
            Archived,
            Working,
        ),
        (NodeFact::RestoreRequested, Paused, Working),
        (observed(AwaitingInstruction), Paused, AwaitingInstruction),
        (NodeFact::ResumeRequested, Open, AwaitingInstruction),
        (observed(Working), Open, Working),
        (
            NodeFact::ProcessExited(ProcessExitedFact {
                exit_code: Some(0),
                failure_reason: None,
                failure_kind: None,
                result_summary: None,
            }),
            Paused,
            Working,
        ),
    ];
    tree.push(&NodeFactRecord {
        meta: root.meta.clone(),
        fact: root.started,
        seq: 1,
        timestamp_ms: 0,
    })
    .unwrap();
    for (idx, (fact, lifecycle, activity)) in steps.into_iter().enumerate() {
        // When
        tree.push(&NodeFactRecord {
            meta: root.meta.clone(),
            fact,
            seq: idx as i64 + 2,
            timestamp_ms: idx as i64 + 1,
        })
        .unwrap();
        // Then
        let views = tree.views();
        let view = &views["session-1"];
        assert_eq!(
            (view.lifecycle(), view.activity().current()),
            (lifecycle, activity),
            "step {idx}"
        );
    }
}
