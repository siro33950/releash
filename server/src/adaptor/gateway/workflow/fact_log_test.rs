use super::*;
use crate::domain::workflow::services::fact_replay::fold_execution_tree;
use crate::domain::workflow::services::test_helpers::TREE;

#[test]
fn test_アーカイブ復元_日時欠損は記録時刻を使い保存済み日時は保持する() {
    // Given
    for (detail, expected) in [
        ("{}", 12.345),
        (r#"{"archivedAt":null}"#, 12.345),
        (r#"{"archivedAt":1.234567}"#, 1.234567),
    ] {
        let row = NodeEventRow {
            tree_id: TREE.into(),
            seq: 2,
            node_execution_id: "node".into(),
            parent_id: None,
            node_name: "main".into(),
            kind: "session".into(),
            attempt: 1,
            event_type: "archive_requested".into(),
            session_id: None,
            detail: detail.into(),
            timestamp_ms: 12_345,
        };
        // When
        let record = record_from_row(&row).unwrap().unwrap();
        // Then
        assert_eq!(
            record.fact,
            NodeFact::ArchiveRequested(crate::domain::workflow::ArchiveRequestedFact {
                archived_at: expected,
            })
        );
    }
}

#[test]
fn test_アーカイブ復元_不正な日時と非objectは拒否する() {
    // Given
    for detail in [r#"{"archivedAt":"bad"}"#, "[]", "null", "invalid"] {
        // When / Then
        assert!(decode_stored_fact("archive_requested", detail, 12_345).is_err());
    }
}

#[test]
fn test_終端復元_定義本文を入れ替えても名前と実行状態と公開属性が変わらない() {
    // Given
    let started = NodeEventRow {
        tree_id: TREE.into(),
        seq: 1,
        node_execution_id: "node".into(),
        parent_id: None,
        node_name: "main".into(),
        kind: "command".into(),
        attempt: 1,
        event_type: "started".into(),
        session_id: None,
        detail: String::new(),
        timestamp_ms: 1_000,
    };
    {
        let terminal = NodeEventRow {
            seq: 2,
            event_type: "execution_completed".into(),
            detail: "{}".into(),
            timestamp_ms: 2_000,
            ..started.clone()
        };
        let mut expected = None;
        for definition in [
            serde_json::json!({"name": "different-name", "entry": "main", "nodes": {"main": {"command": "true"}}}),
            serde_json::json!({"name": 42, "nodes": {"main": {"completion": "approval"}}}),
            serde_json::Value::Null,
        ] {
            let mut started = started.clone();
            started.detail = serde_json::json!({"definitionId": "00000000-0000-4000-8000-000000000001", "root": {
                "repositoryRoot": "/repo", "workspaceIdentity": "/repo", "worktreePath": "/repo",
                "request": "please", "launchedAs": "workflow",
                "workflowName": "recorded-name", "definition": definition
            }})
            .to_string();
            // When
            let records = records_from_tree_rows(&[started, terminal.clone()]).unwrap();
            let tree = fold_execution_tree(TREE, &records).unwrap().unwrap();
            let model = tree.aggregate.read_model();
            // Then
            assert!(tree.root.definition.is_none());
            assert!(tree.aggregate.workflow.is_none());
            assert_eq!(model.workflow_name, "recorded-name");
            assert_eq!(model.completed_at, Some(2.0));
            assert_eq!(model.node_executions.len(), 1);
            if let Some(expected) = &expected {
                assert_eq!(&model, expected);
            } else {
                expected = Some(model);
            }
        }
    }
}

#[test]
fn test_fact読み出し_呼び出し境界で混雑と期限切れと破損の分類を保持する() {
    // Given
    for source in [
        LocalEventQueryError::QueryBusy,
        LocalEventQueryError::Technical(crate::domain::failure::TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
            message: "deadline exceeded".into(),
        }),
        LocalEventQueryError::Corrupt {
            correlation_id: "id".into(),
        },
        LocalEventQueryError::Internal {
            correlation_id: "id".into(),
        },
    ] {
        // When
        let workspace = LocalEventQueryError::from(FactReadError::Query(source.clone()));
        let archive =
            crate::domain::workflow::WorkflowError::from(FactReadError::Query(source.clone()));
        // Then
        assert_eq!(workspace, source);
        assert!(
            matches!(archive, crate::domain::workflow::WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(failure))
            if matches!(&failure.source, crate::domain::failure::StorageFailureSource::Query(value) if value == &source))
        );
    }
    for message in ["invalid fact", "missing session attachment"] {
        // When
        let workspace = LocalEventQueryError::from(FactReadError::Corrupt(message.into()));
        let archive =
            crate::domain::workflow::WorkflowError::from(FactReadError::Corrupt(message.into()));
        // Then
        assert!(matches!(workspace, LocalEventQueryError::Corrupt { .. }));
        assert!(matches!(archive,
            crate::domain::workflow::WorkflowError::CorruptStoredState(value) if value == message));
    }
}

#[test]
fn test_成果の事実変換_所有者と親とattemptと順序を保持し破損を拒否する() {
    // Given
    let start = NodeEventRow {
        tree_id: TREE.into(),
        seq: 1,
        node_execution_id: "child".into(),
        parent_id: Some("parent".into()),
        node_name: "work".into(),
        kind: "session".into(),
        attempt: 2,
        event_type: "started".into(),
        session_id: None,
        detail: r#"{"definitionId":"00000000-0000-4000-8000-000000000001"}"#.into(),
        timestamp_ms: 1000,
    };
    let produced = NodeEventRow {
        seq: 2,
        timestamp_ms: 2000,
        event_type: "artifact_produced".into(),
        detail: r#"{"contract":"result","value":{"result":true},"requestId":"request"}"#.into(),
        ..start.clone()
    };

    // When
    let records = records_from_tree_rows(&[start, produced.clone()]).unwrap();

    // Then
    assert_eq!(records[0].meta, records[1].meta);
    assert_eq!(records[1].meta.tree_id, TREE);
    assert_eq!(records[1].meta.node_execution_id.as_str(), "child");
    assert_eq!(
        records[1].meta.parent_id.as_ref().unwrap().as_str(),
        "parent"
    );
    assert_eq!(records[1].meta.attempt, 2);
    assert_eq!(records[1].seq, 2);
    assert_eq!(records[1].timestamp_ms, 2000);
    let NodeFact::ArtifactProduced(artifact) = &records[1].fact else {
        panic!()
    };
    assert_eq!(artifact.request_id.as_deref(), Some("request"));
    assert_eq!(
        artifact.value.get("result").and_then(|v| v.as_bool()),
        Some(true)
    );
    for invalid in [
        NodeEventRow {
            node_execution_id: String::new(),
            ..produced.clone()
        },
        NodeEventRow {
            event_type: "unknown".into(),
            ..produced
        },
    ] {
        assert!(records_from_tree_rows(&[invalid]).is_err());
    }
}

#[test]
fn test_成果の保存行_木と提出先と時刻と契約と依頼idを保持する() {
    use crate::domain::workflow::{ArtifactProducedFact, NodeExecutionId};
    // Given
    let pending = PendingNodeFact {
        meta: NodeFactMeta {
            tree_id: "execution-1".into(),
            node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
            parent_id: None,
            node_name: "review".into(),
            kind: NodeKindName::Session,
            attempt: 1,
        },
        timestamp: 20.0,
        fact: NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: Some("review-verdict".into()),
            value: crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
                serde_json::json!({"verdict": "LGTM"}),
            ),
            request_id: Some("request-1".into()),
        }),
    };
    // When
    let row = pending_row(&pending).unwrap();
    // Then
    assert_eq!(row.row.tree_id, "execution-1");
    assert_eq!(row.row.node_execution_id, "node-execution-1");
    assert_eq!(row.row.node_name, "review");
    assert_eq!(row.timestamp_ms, 20_000);
    assert_eq!(row.row.event_type, "artifact_produced");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&row.row.detail).unwrap(),
        serde_json::json!({"contract": "review-verdict", "value": {"verdict": "LGTM"}, "requestId": "request-1"})
    );
}

#[test]
fn test_引き継ぎの保存行_セッションの索引と種別を記録する() {
    use crate::domain::workflow::{value_objects::SessionInheritedFact, NodeExecutionId};
    // Given
    let pending = PendingNodeFact {
        meta: NodeFactMeta {
            tree_id: "execution-1".into(),
            node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
            parent_id: None,
            node_name: "review".into(),
            kind: NodeKindName::Session,
            attempt: 1,
        },
        timestamp: 20.0,
        fact: NodeFact::SessionInherited(SessionInheritedFact {
            session_id: "agent".into(),
            source: NodeExecutionId::new("previous".into()).unwrap(),
        }),
    };
    // When
    let row = pending_row(&pending).unwrap().row;
    // Then
    assert_eq!(row.session_id.as_deref(), Some("agent"));
    assert_eq!(row.event_type, "session_inherited");
}
