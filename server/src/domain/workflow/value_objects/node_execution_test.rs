use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
pub(crate) mod tests {
    use super::super::*;
    use super::test_execution_id;

    #[test]
    fn test_archiveで停止するのはプロセス不在が未確認のleafだけ() {
        // Given
        for presence in [
            NodeProcessPresence::Live,
            NodeProcessPresence::Unknown,
            NodeProcessPresence::ConfirmedAbsent,
        ] {
            for kind in [NodeKindName::Command, NodeKindName::Session] {
                // When / Then
                assert_eq!(
                    presence.archive_stops_process(kind),
                    presence != NodeProcessPresence::ConfirmedAbsent
                );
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
    fn sequence_child_has_no_fanout_slot() {
        let parent = ExecutionParentRef::sequence_child(test_execution_id("seq-1"));
        assert_eq!(parent.parent_id, "seq-1");
        assert_eq!(parent.fanout_slot(), None);
        assert!(!parent.is_fanout_child());
    }

    #[test]
    fn fanout_child_carries_its_expansion_coordinates() {
        let parent = ExecutionParentRef::fanout_child(test_execution_id("fan-1"), Some(2), 1);
        assert_eq!(parent.parent_id, "fan-1");
        assert_eq!(
            parent.fanout_slot(),
            Some(FanoutSlot {
                item_index: Some(2),
                child_index: 1,
            })
        );
        assert!(parent.is_fanout_child());

        let static_child = ExecutionParentRef::fanout_child(test_execution_id("fan-1"), None, 0);
        assert!(static_child.is_fanout_child());
        assert_eq!(
            static_child.fanout_slot(),
            Some(FanoutSlot {
                item_index: None,
                child_index: 0,
            })
        );
    }
    #[test]
    fn manual_node_actions_require_confirmed_absence_and_the_matching_leaf_kind() {
        use NodeExecutionStatus as S;
        use NodeProcessPresence as P;
        // Given
        for (status, retry_command) in [
            (S::Running, true),
            (S::WaitingApproval, false),
            (S::Completed, false),
        ] {
            for presence in [P::Live, P::Unknown, P::ConfirmedAbsent] {
                let absent = presence == P::ConfirmedAbsent;
                // When / Then
                assert_eq!(
                    status.can_retry(NodeKindName::Command, presence, false),
                    absent && retry_command
                );
                assert!(!status.can_retry(NodeKindName::Session, presence, true));
                assert_eq!(
                    status.can_retry(NodeKindName::Session, presence, false),
                    absent && status == S::Running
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
