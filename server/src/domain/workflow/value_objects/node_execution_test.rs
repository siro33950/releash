use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
pub(crate) mod tests {
    use super::super::*;
    use super::test_execution_id;

    #[test]
    fn test_archiveで停止するのはプロセス不在が未確認のleafだけ() {
        // Given
        for (presence, stop_leaf) in [
            (NodeProcessPresence::Live, true),
            (NodeProcessPresence::Unknown, true),
            (NodeProcessPresence::ConfirmedAbsent, false),
        ] {
            for kind in [NodeKindName::Command, NodeKindName::Session] {
                // When / Then
                assert_eq!(presence.archive_stops_process(kind), stop_leaf);
            }
            for kind in [NodeKindName::Sequence, NodeKindName::Fanout] {
                assert!(!presence.archive_stops_process(kind));
            }
        }
    }

    #[test]
    fn node_execution_status_reports_active_states() {
        // Given / When / Then
        assert!(NodeExecutionStatus::Running.is_active());
        assert!(NodeExecutionStatus::WaitingApproval.is_active());
        assert!(!NodeExecutionStatus::Completed.is_active());
        assert_eq!(NodeExecutionStatus::Completed.as_str(), "completed");
    }

    #[test]
    fn test_親参照_sequenceと静的および展開したfanoutの座標を区別する() {
        // Given
        for (parent, id, slot) in [
            (
                ExecutionParentRef::sequence_child(test_execution_id("seq-1")),
                "seq-1",
                None,
            ),
            (
                ExecutionParentRef::fanout_child(test_execution_id("fan-1"), Some(2), 1),
                "fan-1",
                Some(FanoutSlot {
                    item_index: Some(2),
                    child_index: 1,
                }),
            ),
            (
                ExecutionParentRef::fanout_child(test_execution_id("fan-1"), None, 0),
                "fan-1",
                Some(FanoutSlot {
                    item_index: None,
                    child_index: 0,
                }),
            ),
        ] {
            // When / Then
            assert_eq!(parent.parent_id, id);
            assert_eq!(parent.fanout_slot(), slot);
            assert_eq!(parent.is_fanout_child(), slot.is_some());
        }
    }

    #[test]
    fn test_手動操作_プロセス不在が確認できた対象の種類にだけ許可する() {
        use NodeExecutionStatus as S;
        use NodeProcessPresence as P;
        // Given
        for (status, allowed) in [
            (S::Running, [false, false, true]),
            (S::WaitingApproval, [false; 3]),
            (S::Completed, [false; 3]),
        ] {
            for (presence, retry_leaf) in [P::Live, P::Unknown, P::ConfirmedAbsent]
                .into_iter()
                .zip(allowed)
            {
                // When / Then
                assert_eq!(
                    status.can_retry(NodeKindName::Command, presence, false),
                    retry_leaf
                );
                assert!(!status.can_retry(NodeKindName::Session, presence, true));
                assert_eq!(
                    status.can_retry(NodeKindName::Session, presence, false),
                    retry_leaf
                );
                for kind in [NodeKindName::Sequence, NodeKindName::Fanout] {
                    assert!(!status.can_retry(kind, presence, false));
                }
            }
        }
    }
}

#[test]
fn test_完了は置き換えられていない成果を区別する() {
    use crate::domain::workflow::{services::test_helpers::completed_fanout, NodeExecutionStatus};
    // Given
    let mut node = completed_fanout();
    // When / Then
    assert!(node.completed_with_result());
    node.superseded_by =
        Some(crate::domain::workflow::services::test_helpers::execution_id("next"));
    assert!(!node.completed_with_result());
    node.superseded_by = None;
    node.status = NodeExecutionStatus::Running;
    assert!(!node.completed_with_result());
}

#[test]
fn test_会話を引き継ぐ定義_提出より前のstopでは完了せず提出後のstopで完了する() {
    use crate::domain::workflow::value_objects::{
        NodeCompletionSignal, NodeCompletionSignalState, StopBeforeSubmit,
    };
    // Given
    let policy = StopBeforeSubmit::NotCounted;
    // When
    let stopped = NodeCompletionSignalState::Pending.receive(NodeCompletionSignal::Stop, policy);
    let submitted = stopped.receive(NodeCompletionSignal::Submit, policy);
    // Then
    assert_eq!(submitted, NodeCompletionSignalState::SubmitReceived);
    assert!(submitted
        .receive(NodeCompletionSignal::Stop, policy)
        .is_ready());
}
