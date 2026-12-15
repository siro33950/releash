use super::*;
use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::workflow::NodeDefinitionId;
use crate::domain::workflow::{
    AgentActivityObservedFact, ExecutionTreeLaunch, NodeFact, NodeFactMeta, NodeFactRecord,
    ProcessExitedFact, SessionExecutionTreeRootFacts,
};

fn derive_session_fields(
    records: &[NodeFactRecord],
    context: &SessionExecutionContext,
    tree: &str,
    node: &str,
    id: &str,
) -> Result<DerivedAgentSessionFields, AgentSessionDerivationError> {
    let mut facts = crate::domain::agent_session::services::TreeSessionFacts::new(tree);
    for record in records {
        let mut record = record.clone();
        record.meta.tree_id = tree.into();
        record.meta.node_execution_id =
            crate::domain::workflow::NodeExecutionId::new(node.into()).unwrap();
        facts.push(&record)?;
    }
    let mut context = context.clone();
    context.tree_id = tree.into();
    facts.session_fields(id, &context)
}

fn session_records() -> Vec<NodeFactRecord> {
    SessionExecutionTreeRootFacts::new(
        "session-1",
        NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        "workspace-1",
        "/repo",
        ProviderKind::Claude,
        None,
    )
    .unwrap()
    .into_facts()
    .into_iter()
    .enumerate()
    .map(|(index, (meta, fact))| NodeFactRecord {
        meta,
        seq: i64::try_from(index + 1).unwrap(),
        timestamp_ms: i64::try_from(index + 1).unwrap() * 1_000,
        fact,
    })
    .collect()
}

fn push_fact(records: &mut Vec<NodeFactRecord>, meta: NodeFactMeta, fact: NodeFact) {
    let seq = i64::try_from(records.len() + 1).unwrap();
    records.push(NodeFactRecord {
        meta,
        seq,
        timestamp_ms: seq * 1_000,
        fact,
    });
}

#[test]
fn test_agent_session事実導出_session起動木の属性と3種lifecycleを導出する() {
    // Given
    let mut records = session_records();
    let meta = records[0].meta.clone();

    // When
    let open =
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1").unwrap();

    // Then
    assert_eq!(open.tree_location.tree_id(), "session-1");
    assert_eq!(open.tree_location.node_execution_id(), "session-1");
    assert_eq!(
        open.tree_location.launched_as(),
        ExecutionTreeLaunch::Session
    );
    assert_eq!(open.provider, ProviderKind::Claude);
    assert_eq!(open.workspace_identity, "workspace-1");
    assert_eq!(open.worktree_path, "/repo");
    assert_eq!(open.lifecycle(), AgentSessionLifecycle::Open);
    assert!(open.session_facts.is_open());
    assert_eq!(
        open.session_facts.activity().current(),
        AgentSessionActivity::AwaitingInstruction
    );

    push_fact(
        &mut records,
        meta.clone(),
        NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: AgentSessionActivity::Working,
        }),
    );
    let working =
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1").unwrap();
    assert_eq!(working.lifecycle(), AgentSessionLifecycle::Open);
    assert_eq!(
        working.session_facts.activity().current(),
        AgentSessionActivity::Working
    );

    push_fact(
        &mut records,
        meta.clone(),
        NodeFact::ProcessExited(ProcessExitedFact {
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
            failure_kind: None,
        }),
    );
    let paused =
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1").unwrap();
    assert_eq!(paused.lifecycle(), AgentSessionLifecycle::Paused);
    assert!(!paused.session_facts.is_open());
    assert_eq!(
        paused.session_facts.activity().current(),
        AgentSessionActivity::Working
    );

    push_fact(
        &mut records,
        meta,
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 0.0,
        }),
    );
    let archived =
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1").unwrap();
    assert_eq!(archived.lifecycle(), AgentSessionLifecycle::Archived);
    assert_eq!(
        archived.session_facts.lifecycle(),
        AgentSessionLifecycle::Archived
    );
}

#[test]
fn test_agent_session事実導出_session起動木のtreeまたはnodeとsessionのid不一致を拒否する() {
    // Given
    let records = session_records();

    // When / Then
    assert_eq!(
        derive_session_fields(
            &records,
            &context(),
            "different-tree",
            "session-1",
            "session-1",
        )
        .unwrap_err(),
        AgentSessionDerivationError::SessionTreeRootIdentityMismatch
    );
    assert_eq!(
        derive_session_fields(
            &records,
            &context(),
            "session-1",
            "different-node",
            "session-1",
        )
        .unwrap_err(),
        AgentSessionDerivationError::SessionTreeRootIdentityMismatch
    );
}

fn context() -> SessionExecutionContext {
    SessionExecutionContext {
        launch_options: Default::default(),
        workspace_identity: "workspace-1".into(),
        tree_id: "session-1".into(),
        definition_id: NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        workspace_worktree_path: "/repo".into(),
        launched_as: ExecutionTreeLaunch::Session,
        provider: ProviderKind::Claude,
    }
}

#[test]
fn test_agent_session事実導出_workflow定義を渡さずsession自身の事実から復元できる() {
    // Given
    let mut records = session_records();
    let meta = records[0].meta.clone();
    push_fact(
        &mut records,
        meta,
        NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
            archived_at: 0.0,
        }),
    );
    for record in &mut records {
        if let NodeFact::Started(started) = &mut record.fact {
            started.root.as_mut().unwrap().definition = None;
        }
    }

    let mut facts = crate::domain::agent_session::services::TreeSessionFacts::new("session-1");
    for record in &records {
        facts.push(record).unwrap();
    }
    let session = facts.session_fields("session-1", &context()).unwrap();

    // Then
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Archived);
    assert_eq!(session.provider, ProviderKind::Claude);
}

#[test]
fn test_sessionの復元_終了した会話の活動と作業場所を保持し新しい事実を生成しない() {
    // Given
    let mut records = session_records();
    let meta = records[0].meta.clone();
    push_fact(
        &mut records,
        meta.clone(),
        NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: AgentSessionActivity::Working,
        }),
    );
    push_fact(
        &mut records,
        meta,
        NodeFact::ProcessExited(ProcessExitedFact {
            exit_code: Some(0),
            result_summary: None,
            failure_reason: None,
            failure_kind: None,
        }),
    );
    let fields =
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1").unwrap();
    // When
    let activity = fields.session_facts().activity();
    let session = crate::domain::agent_session::aggregates::AgentSession::restore(fields).unwrap();
    // Then
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(activity.current(), AgentSessionActivity::Working);
    assert_eq!(session.worktree_path(), "/repo");
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_session項目の導出_接続した定義と異なる定義の設定を拒む() {
    // Given
    let mut config = context();
    config.definition_id = NodeDefinitionId::new("00000000-0000-4000-8000-000000000002").unwrap();
    // When / Then
    assert!(matches!(
        derive_session_fields(
            &session_records(),
            &config,
            "session-1",
            "session-1",
            "session-1"
        ),
        Err(AgentSessionDerivationError::InvalidTreeLocation)
    ));
}

#[test]
fn test_session項目の導出_親の開始事実がなく作業場所を決められない場合は失敗する() {
    // Given
    let mut records = session_records();
    let parent = crate::domain::workflow::NodeExecutionId::new("missing-parent".into()).unwrap();
    for record in &mut records {
        record.meta.parent_id = Some(parent.clone());
    }
    // When / Then
    assert!(matches!(
        derive_session_fields(&records, &context(), "session-1", "session-1", "session-1"),
        Err(AgentSessionDerivationError::InvalidTreeLocation)
    ));
}
