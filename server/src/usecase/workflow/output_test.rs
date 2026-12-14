use super::*;
use crate::domain::workflow::services::artifact_query::latest_artifact_by_display_name;
use crate::domain::workflow::services::test_helpers::{definition, node_started, TREE};
use crate::domain::workflow::{
    ArtifactProducedFact, ExecutionParentRef, IsolatedWorktree, NodeExecutionId, NodeFact,
    NodeFactRecord, NodeKindName, PendingNodeFact, WorkflowValue,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct Artifacts {
    records: Mutex<Vec<NodeFactRecord>>,
    reads: AtomicUsize,
}

impl Artifacts {
    fn push(&self, pending: PendingNodeFact) {
        let mut records = self.records.lock().unwrap();
        let seq = records.len() as i64 + 1;
        records.push(NodeFactRecord {
            seq,
            meta: pending.meta,
            fact: pending.fact,
            timestamp_ms: (pending.timestamp * 1000.0) as i64,
        });
    }
}

#[async_trait::async_trait]
impl NodeArtifactRepository for Artifacts {
    async fn latest_by_display_name(
        &self,
        tree: &ExecutionTreeId,
        name: &str,
    ) -> Result<Option<Artifact>, WorkflowError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        latest_artifact_by_display_name(tree.as_str(), &self.records.lock().unwrap(), name)
    }
    async fn latest_by_node_execution(
        &self,
        _: &NodeExecutionId,
    ) -> Result<Option<Artifact>, WorkflowError> {
        unreachable!("空の NodeExecution ID は読み取りを行わない")
    }
}

#[tokio::test]
async fn test_出力取得_開始順によらず最後の提出と同じ試行のworktreeを一度の読取で返す() {
    // Given
    let repository = Arc::new(Artifacts::default());
    let mut root_start = node_started(TREE, "main", NodeKindName::Sequence, None, 1.0);
    let NodeFact::Started(start) = &mut root_start.fact else {
        unreachable!()
    };
    let root = start.root.as_mut().unwrap();
    let mut definition = definition();
    definition.nodes[0].worktree = Some(crate::domain::workflow::WorktreeMode::Isolated);
    let mut index = 0;
    root.definition = Some(
        definition
            .load(&mut || {
                index += 1;
                crate::domain::workflow::NodeDefinitionId::new(format!(
                    "00000000-0000-4000-8000-{index:012x}"
                ))
                .unwrap()
            })
            .unwrap(),
    );
    root.repository_root = Some("/repo".into());
    repository.push(root_start);
    let usecase = WorkflowOutputUsecase::new(repository.clone());
    let mut starts = Vec::new();
    for (id, attempt) in [("earlier-slot", 2), ("later-slot", 1)] {
        let mut start = node_started(
            id,
            "a",
            NodeKindName::Session,
            Some(ExecutionParentRef::sequence_child(
                NodeExecutionId::new(TREE.into()).unwrap(),
            )),
            1.5,
        );
        start.meta.attempt = attempt;
        let worktree =
            IsolatedWorktree::for_attempt("/repo", &start.meta.node_execution_id, attempt);
        let NodeFact::Started(fact) = &mut start.fact else {
            unreachable!()
        };
        fact.inheritance = crate::domain::workflow::value_objects::ConversationInheritance::Never {
            worktree: Some(worktree.clone()),
        };
        repository.push(start.clone());
        starts.push((start, worktree));
    }
    for (index, timestamp, request) in [(0, 2.0, "first"), (1, 3.0, "second"), (0, 4.0, "last")] {
        let (start, worktree) = &starts[index];
        let value = WorkflowValue::Object(
            [("status".into(), WorkflowValue::String(request.into()))].into(),
        );
        repository.push(PendingNodeFact {
            meta: start.meta.clone(),
            timestamp,
            fact: NodeFact::SubmitReceived(crate::domain::workflow::SubmitReceivedFact {
                request_id: Some(request.into()),
            }),
        });
        repository.push(PendingNodeFact {
            meta: start.meta.clone(),
            timestamp,
            fact: NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: Some("review-result".into()),
                value: value.clone(),
                request_id: Some(request.into()),
            }),
        });
        // When
        let reads = repository.reads.load(Ordering::SeqCst);
        let result = usecase.get_output(TREE, "a").await.unwrap();
        // Then
        assert_eq!(repository.reads.load(Ordering::SeqCst), reads + 1);
        assert_eq!(
            result,
            Some(Artifact {
                node_name: "a".into(),
                contract: Some("review-result".into()),
                value: worktree.with_artifact(Some(value)),
                produced_at: timestamp,
                submitted_at: Some(timestamp),
                request_id: Some(request.into())
            })
        );
    }
}

#[tokio::test]
async fn test_出力取得_未提出と未定義と読めない記録を区別する() {
    // Given
    let repository = Arc::new(Artifacts::default());
    let root = node_started(TREE, "main", NodeKindName::Sequence, None, 1.0);
    repository.push(root.clone());
    let usecase = WorkflowOutputUsecase::new(repository.clone());
    // When / Then
    assert!(usecase.get_output(TREE, "a").await.unwrap().is_none());
    assert!(
        matches!(usecase.get_output(TREE, "missing").await, Err(WorkflowError::Validation(message)) if message.contains("is not defined"))
    );
    let mut invalid = root;
    invalid.meta.tree_id = "different-tree".into();
    repository.push(invalid);
    assert!(matches!(
        usecase.get_output(TREE, "main").await,
        Err(WorkflowError::CorruptStoredState(_))
    ));
}

#[tokio::test]
async fn test_出力取得_空白のnode実行idは未提出として返す() {
    // Given
    let usecase = WorkflowOutputUsecase::new(Arc::new(Artifacts::default()));
    // When / Then
    for id in ["", "  "] {
        assert!(usecase
            .get_node_execution_output(id)
            .await
            .unwrap()
            .is_none());
    }
}

#[tokio::test]
async fn test_出力取得_契約のないcommand成果の内容と提出時刻を返す() {
    let repository = Arc::new(Artifacts::default());
    let root = node_started(TREE, "main", NodeKindName::Sequence, None, 1.0);
    let command = node_started(
        "command",
        "run",
        NodeKindName::Command,
        Some(ExecutionParentRef::sequence_child(
            root.meta.node_execution_id.clone(),
        )),
        2.0,
    );
    let meta = command.meta.clone();
    repository.push(root);
    repository.push(command);
    use crate::domain::workflow::WorkflowValue;
    let value = WorkflowValue::Object(
        [
            ("ok".into(), WorkflowValue::Boolean(false)),
            ("exit_code".into(), WorkflowValue::Integer(7_i64.into())),
            ("stdout".into(), WorkflowValue::String("out".into())),
            ("stderr".into(), WorkflowValue::String("err".into())),
            ("duration".into(), WorkflowValue::Integer(10_i64.into())),
        ]
        .into(),
    );
    repository.push(PendingNodeFact {
        meta,
        timestamp: 4.0,
        fact: NodeFact::ArtifactProduced(ArtifactProducedFact {
            contract: None,
            value: value.clone(),
            request_id: None,
        }),
    });
    let result = WorkflowOutputUsecase::new(repository)
        .get_output(TREE, "run")
        .await
        .unwrap();
    assert_eq!(
        result,
        Some(Artifact {
            node_name: "run".into(),
            contract: None,
            value,
            produced_at: 4.0,
            submitted_at: Some(4.0),
            request_id: None
        })
    );
}
