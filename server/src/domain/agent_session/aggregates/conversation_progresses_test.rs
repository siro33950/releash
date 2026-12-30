use super::*;
use crate::domain::agent_session::{
    aggregates::AgentSessionTreeLocation, ObservedConversationAdvance, SessionActivityRecording,
};
use crate::domain::workflow::{AgentActivityObservedFact, NodeFact};
use crate::domain::workspace_tree::WorkspaceIdentity;

#[test]
fn test_記録の確定_別の会話と未保存の候補と古い候補を拒む() {
    // Given
    let mut sessions = ConversationProgresses::default();
    sessions.launched("s", true);
    let fact = NodeFact::AgentActivityObserved(AgentActivityObservedFact {
        activity: AgentSessionActivity::Working,
    });
    let recording = |id: &str, saved: bool| {
        SessionActivityRecording::restore(
            id.into(),
            AgentSessionTreeLocation::workflow_node("tree", "node").unwrap(),
            WorkspaceIdentity::new("/repo"),
            saved.then_some(&fact),
        )
    };
    let candidate = || {
        sessions.notified(
            "s",
            ConversationNotice::ParentActivity(AgentSessionActivity::Working),
        )
    };
    let pending = || {
        let ObservedConversationAdvance::Unrecorded(value) =
            recording("s", false).observe_advance(candidate()).unwrap()
        else {
            panic!()
        };
        value
    };
    // When
    assert!(recording("other", true)
        .observe_advance(candidate())
        .is_none());
    assert!(recording("s", false).confirm_recorded(pending()).is_none());
    assert!(recording("other", true)
        .confirm_recorded(pending())
        .is_none());
    let recorded = recording("s", true).confirm_recorded(pending()).unwrap();
    let ObservedConversationAdvance::AlreadyRecorded(stale) =
        recording("s", true).observe_advance(candidate()).unwrap()
    else {
        panic!()
    };
    // Then
    assert!(sessions.settle(recorded));
    assert!(!sessions.settle(stale));
}

#[test]
fn test_停止の候補_重複と終了や再起動前の候補を反映しない() {
    // Given
    let mut sessions = ConversationProgresses::default();
    let stop = |sessions: &ConversationProgresses| {
        ReceivedProviderStop::for_test(sessions.stopped(
            "s",
            None,
            BackgroundWorkAtStop::NotReported,
        ))
    };
    let first = stop(&sessions);
    // When
    assert!(sessions.stop_received(first.clone()));
    assert!(!sessions.stop_received(first));
    let before_exit = stop(&sessions);
    sessions.process_exited("s", None);
    let before_restart = stop(&sessions);
    sessions.forget("s");
    sessions.launched("s", true);
    // Then
    assert!(!sessions.stop_received(before_exit));
    assert!(!sessions.stop_received(before_restart));
}

#[test]
fn test_未記憶の会話の終了_終了した世代の記録を除き次の世代の活動だけを候補にする() {
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::terminal_surface::{
        ProgramStatus, ProgramStatusRecordId, ProgramStatusReport,
    };
    // Given
    let mut sessions = ConversationProgresses::default();
    let statuses = |generation| {
        let mut statuses = TerminalProgramStatuses::new(TerminalRuntimeGeneration::new(generation));
        statuses.apply(ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status: ProgramStatus::Blocked,
        });
        statuses
    };
    let exited = statuses(7);
    let next = statuses(8);
    // When
    sessions.process_exited("s", Some(7.into()));
    let read = |statuses| {
        sessions.read(
            "s",
            ConversationReading::ProgramStatuses {
                provider: ProviderKind::Codex,
                statuses,
            },
        )
    };
    // Then
    assert!(!sessions.awaits_program_statuses("s", exited.version()));
    assert!(read(&exited).is_none());
    assert!(sessions.awaits_program_statuses("s", next.version()));
    assert_eq!(
        read(&next).unwrap().activity(),
        AgentSessionActivity::AwaitingAnswer
    );
}
