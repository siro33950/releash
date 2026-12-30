use super::*;
use crate::domain::workflow::{AgentActivityObservedFact, StopReceivedFact};

#[test]
fn test_活動観測_初回と変化と再開後の初回だけを受け付ける() {
    use AgentSessionActivity::*;
    // Given
    let working = NodeFact::AgentActivityObserved(AgentActivityObservedFact { activity: Working });
    let stop = NodeFact::StopReceived(StopReceivedFact {
        activity_after_stop: Default::default(),
        result_summary: None,
        token_usage: None,
    });
    let resume = NodeFact::ResumeRequested;
    let location = AgentSessionTreeLocation::workflow_node("tree", "current").unwrap();
    for (facts, value, accepted) in [
        (vec![], AwaitingInstruction, true),
        (vec![&stop], AwaitingInstruction, true),
        (vec![&working], Working, false),
        (vec![&working], AwaitingAnswer, true),
        (vec![&working, &resume], Working, true),
        (vec![&resume, &working], Working, false),
        (vec![&working, &stop], AwaitingInstruction, false),
        (vec![&working, &stop], Working, true),
        (vec![&working, &stop], AwaitingAnswer, true),
    ] {
        let recording = SessionActivityRecording::restore(
            "agent".into(),
            location.clone(),
            WorkspaceIdentity::new("/repo"),
            facts,
        );
        // When
        let observation = recording.observe(value);
        // Then
        assert_eq!(
            observation
                .as_ref()
                .map(|o| (o.agent_session_id(), o.location(), o.activity())),
            accepted.then_some(("agent", &location, value))
        );
    }
}

#[test]
fn test_活動の保持_アーカイブと復元と終了で変わらず再開で観測前になる() {
    use crate::domain::workflow::{ArchiveRequestedFact, ProcessExitedFact};
    // Given
    let initial = SessionActivity::default();
    let working = initial.after_fact(&NodeFact::AgentActivityObserved(
        AgentActivityObservedFact {
            activity: AgentSessionActivity::Working,
        },
    ));
    // When
    let archived = working.after_fact(&NodeFact::ArchiveRequested(ArchiveRequestedFact {
        archived_at: 1.,
    }));
    let restored = archived.after_fact(&NodeFact::RestoreRequested);
    let resumed = restored.after_fact(&NodeFact::ResumeRequested);
    let exited = resumed.after_fact(&NodeFact::ProcessExited(ProcessExitedFact {
        exit_code: Some(0),
        failure_reason: None,
        failure_kind: None,
        result_summary: None,
    }));
    // Then
    assert_eq!(initial.current(), AgentSessionActivity::AwaitingInstruction);
    assert_eq!(archived, working);
    assert_eq!(restored, working);
    assert_eq!(resumed.current(), AgentSessionActivity::Working);
    assert!(resumed.predates_resume());
    assert_eq!(exited, resumed);
}

#[test]
fn test_agent_session活動導出_終了と再開は活動を保ち観測時に更新する() {
    use crate::domain::workflow::ProcessExitedFact;
    // Given
    let working = SessionActivity::default().observed(AgentSessionActivity::Working);
    let stop = NodeFact::StopReceived(StopReceivedFact {
        activity_after_stop: Default::default(),
        result_summary: None,
        token_usage: None,
    });
    let exit = NodeFact::ProcessExited(ProcessExitedFact {
        failure_kind: None,
        exit_code: Some(0),
        result_summary: None,
        failure_reason: None,
    });
    // When
    let resumed = working.after_fact(&NodeFact::ResumeRequested);
    // Then
    assert_eq!(
        working.after_fact(&stop).current(),
        AgentSessionActivity::AwaitingInstruction
    );
    assert_eq!(working.after_fact(&exit), working);
    assert_eq!(resumed.current(), AgentSessionActivity::Working);
    assert!(resumed.predates_resume());
    assert_eq!(
        resumed.after_fact(&NodeFact::AgentActivityObserved(
            AgentActivityObservedFact {
                activity: AgentSessionActivity::Working
            }
        )),
        working
    );
}

#[test]
fn test_端末の活動_最後の確認画面が閉じると会話の状態に戻る() {
    use crate::domain::terminal_surface::{
        ProgramStatus as S, ProgramStatusRecordId as Id, ProgramStatusReport as Report,
    };
    use AgentSessionActivity::*;
    for (status, expected) in [
        (None, AwaitingInstruction),
        (Some(S::Idle), AwaitingInstruction),
        (Some(S::Working), Working),
        (Some(S::Done), AwaitingInstruction),
        (Some(S::Error), AwaitingInstruction),
        (Some(S::Blocked), AwaitingAnswer),
    ] {
        // Given
        use crate::domain::{
            agent_session::aggregates::{ConversationProgresses, ConversationReading},
            provider_lifecycle::ProviderKind,
            terminal_surface::entities::TerminalProgramStatuses,
        };
        let reported_by = |statuses: &TerminalProgramStatuses| {
            ConversationProgresses::default()
                .read(
                    "agent",
                    ConversationReading::ProgramStatuses {
                        provider: ProviderKind::Codex,
                        statuses,
                    },
                )
                .unwrap()
                .activity()
        };
        let mut statuses = TerminalProgramStatuses::new(1.into());
        let screen = Id::parse("startup").unwrap();
        statuses.apply(Report::Set {
            record: screen.clone(),
            status: S::Blocked,
        });
        if let Some(status) = status {
            statuses.apply(Report::Set {
                record: Id::root(),
                status,
            });
        }
        assert_eq!(reported_by(&statuses), AwaitingAnswer);
        // When
        statuses.apply(Report::Clear { record: screen });
        // Then
        assert_eq!(reported_by(&statuses), expected);
    }
}

#[test]
fn test_初回指示_再接続で停止時の活動を上書きしない() {
    // Given
    let mut attachment = crate::domain::workflow::SessionAttachedFact {
        session_id: "s".into(),
        provider_session_id: None,
        transcript_ref: None,
        initial_instruction_admitted: false,
    };
    let initial =
        SessionActivity::default().after_fact(&NodeFact::SessionAttached(attachment.clone()));
    attachment.initial_instruction_admitted = true;
    let attached = NodeFact::SessionAttached(attachment);
    // When
    let launched = initial.after_fact(&attached);
    let stopped = launched.after_fact(&NodeFact::StopReceived(StopReceivedFact {
        result_summary: None,
        token_usage: None,
        activity_after_stop: AgentSessionActivity::AwaitingAnswer,
    }));
    // Then
    assert_eq!(initial.current(), AgentSessionActivity::AwaitingInstruction);
    assert_eq!(launched.current(), AgentSessionActivity::Working);
    assert_eq!(
        stopped.after_fact(&attached).current(),
        AgentSessionActivity::AwaitingAnswer
    );
}
