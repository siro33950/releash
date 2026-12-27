use super::*;
use crate::domain::agent_session::services::AgentSessionDerivationError;
use crate::domain::workflow::services::test_helpers::session_attached as attached;
use crate::domain::workflow::{
    ArchiveRequestedFact, ProcessExitedFact, SessionAttachedFact, SessionExecutionTreeRootFacts,
};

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
    use crate::domain::workflow::AgentActivityObservedFact;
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

fn standalone_views<const N: usize>(id: &str, facts: [NodeFact; N]) -> [Arc<SessionFactsView>; N] {
    let root = SessionExecutionTreeRootFacts::new(
        "root-exec",
        crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id(),
        "/repo",
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        None,
    )
    .unwrap();
    let mut tree = TreeSessionFacts::new(&root.meta.tree_id);
    let record = |seq, fact| NodeFactRecord {
        meta: root.meta.clone(),
        fact,
        seq,
        timestamp_ms: seq * 1000,
    };
    tree.push(&record(1, root.started)).unwrap();
    let mut seq = 1;
    facts.map(|fact| {
        seq += 1;
        tree.push(&record(seq, fact)).unwrap();
        assert_eq!(
            tree.connections().current_node(id),
            Some(&root.meta.node_execution_id)
        );
        tree.views().remove(id).unwrap()
    })
}

#[test]
fn test_単独session_archiveとrestoreが最終状態として導出される() {
    // Given — アーカイブと復元の履歴
    // When
    let [_, archived, restored] = standalone_views(
        "root-exec",
        [
            attached("root-exec"),
            NodeFact::ArchiveRequested(ArchiveRequestedFact { archived_at: 0.0 }),
            NodeFact::RestoreRequested,
        ],
    );

    // Then
    assert_eq!(archived.lifecycle(), AgentSessionLifecycle::Archived);
    assert_eq!(restored.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_単独session_process_exitの状態と異常終了を導出する() {
    // Given
    let exited = |code| {
        NodeFact::ProcessExited(ProcessExitedFact {
            failure_kind: None,
            exit_code: Some(code),
            result_summary: None,
            failure_reason: None,
        })
    };
    // When
    let [_, normal, reattached, non_zero] = standalone_views(
        "session-1",
        [
            attached("session-1"),
            exited(0),
            attached("session-1"),
            exited(1),
        ],
    );

    for view in [normal, reattached, non_zero] {
        // Then
        assert_eq!(view.lifecycle(), AgentSessionLifecycle::Paused);
    }
}

#[test]
fn test_provider参照なしのattachは確定済みprovider参照を上書きしない() {
    // Given — 確定後に参照を省略した履歴
    // When
    let [_, view] = standalone_views(
        "session-1",
        [
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: "session-1".to_string(),
                provider_session_id: Some("provider-session-1".to_string()),
                transcript_ref: Some("provider://transcript/1".to_string()),
                initial_instruction_admitted: false,
            }),
            attached("session-1"),
        ],
    );

    // Then
    assert_eq!(view.provider_session_id(), Some("provider-session-1"));
    assert_eq!(view.transcript_ref(), Some("provider://transcript/1"));
}
