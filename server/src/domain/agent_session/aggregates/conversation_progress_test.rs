use super::*;
use crate::domain::terminal_surface::{
    ProgramStatus as S, ProgramStatusRecordId as Id, ProgramStatusReport as Report,
};
use AgentSessionActivity::*;
use BackgroundWorkAtStop::*;

fn start(p: &mut ConversationProgress, name: &str) -> SubagentId {
    let id = SubagentId::parse(name).unwrap();
    p.subagent_noticed(
        id.clone(),
        SubagentNotice::Started {
            transcript_ref: name.into(),
        },
    );
    id
}
fn root(statuses: &mut TerminalProgramStatuses, status: S) {
    statuses.apply(Report::Set {
        record: Id::root(),
        status,
    });
}

#[test]
fn test_起動時の確認_閉じると初回指示の有無で決まる活動に戻る() {
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        for (admitted, expected) in [(false, AwaitingInstruction), (true, Working)] {
            // Given
            let mut p = ConversationProgress::launched(admitted);
            let mut statuses = TerminalProgramStatuses::new(1.into());
            root(&mut statuses, S::Idle);
            assert_eq!(p.reflect(provider, &statuses), Some(expected));
            // When
            root(&mut statuses, S::Blocked);
            let blocked = p.reflect(provider, &statuses);
            root(&mut statuses, S::Idle);
            // Then
            assert_eq!(blocked, Some(AwaitingAnswer));
            assert_eq!(p.reflect(provider, &statuses), Some(expected));
        }
    }
}

#[test]
fn test_親の停止_許可待ちの子がすべて進むと背景の作業を反映する() {
    // Given
    let mut p = ConversationProgress::launched(true);
    let a = SubagentId::parse("a").unwrap();
    let b = SubagentId::parse("b").unwrap();
    for id in [&a, &b] {
        assert_eq!(
            p.subagent_noticed(id.clone(), SubagentNotice::AwaitsPermission),
            AwaitingAnswer
        );
    }
    assert_eq!(p.parent_observed(Working), AwaitingAnswer);
    // When
    let stopped = p.stopped(None, Reported { running: true });
    let first = p.subagent_noticed(a, SubagentNotice::Progressed);
    let last = p.subagent_noticed(b, SubagentNotice::Stopped);
    // Then
    assert_eq!(
        (stopped, first, last),
        (AwaitingAnswer, AwaitingAnswer, Working)
    );
    assert_eq!(p.parent_observed(AwaitingInstruction), AwaitingInstruction);
    assert_eq!(
        p.stopped(None, Reported { running: false }),
        AwaitingInstruction
    );
}

#[test]
fn test_親の正常終了_最後の子が終了するか親が次の応答を始めるまで子の記録を待つ() {
    for resumed in [false, true] {
        // Given
        let mut p = ConversationProgress::launched(true);
        let a = start(&mut p, "a");
        let b = start(&mut p, "b");
        let mut statuses = TerminalProgramStatuses::new(1.into());
        root(&mut statuses, S::Working);
        root(&mut statuses, S::Done);
        root(&mut statuses, S::Idle);
        assert_eq!(p.reflect(ProviderKind::Codex, &statuses), Some(Working));
        assert!(p.awaits_subagents());
        // When
        assert_eq!(
            p.subagent_turns_observed(&[(a.clone(), SubagentTurn::Ended)]),
            Some(Working)
        );
        assert_eq!(
            p.subagent_turns_observed(&[(a.clone(), SubagentTurn::Ended)]),
            None
        );
        if resumed {
            root(&mut statuses, S::Working);
            p.reflect(ProviderKind::Codex, &statuses);
        }
        let activity = p.subagent_turns_observed(&[(b.clone(), SubagentTurn::Ended)]);
        // Then
        assert_eq!(
            activity,
            Some(if resumed {
                Working
            } else {
                AwaitingInstruction
            })
        );
        assert!(!p.awaits_subagents());
        assert_eq!(p.transcribed_subagents().len(), 2);
        assert_eq!(
            p.subagent_turns_observed(&[(a.clone(), SubagentTurn::Running)]),
            Some(Working)
        );
        assert_eq!(p.awaits_subagents(), !resumed);
    }
}

#[test]
fn test_親の異常終了_作業中の子がいても指示を待つ() {
    for end in [S::Idle, S::Error] {
        // Given
        let mut p = ConversationProgress::launched(true);
        start(&mut p, "a");
        let mut statuses = TerminalProgramStatuses::new(1.into());
        root(&mut statuses, S::Working);
        // When
        root(&mut statuses, end);
        // Then
        assert_eq!(
            p.reflect(ProviderKind::Codex, &statuses),
            Some(AwaitingInstruction)
        );
        assert!(!p.awaits_subagents());
    }
}

#[test]
fn test_停止前の確認画面_子がいる場合だけ回答待ちを残し親の古い作業を戻さない() {
    for child in [false, true] {
        // Given
        let mut p = ConversationProgress::launched(true);
        let id = child.then(|| start(&mut p, "a"));
        let mut statuses = TerminalProgramStatuses::new(1.into());
        root(&mut statuses, S::Working);
        let screen = Id::parse("approval").unwrap();
        statuses.apply(Report::Set {
            record: screen.clone(),
            status: S::Blocked,
        });
        // When
        let activity = p.stopped(Some(&statuses), NotReported);
        // Then
        assert_eq!(
            activity,
            if child {
                AwaitingAnswer
            } else {
                AwaitingInstruction
            }
        );
        assert_eq!(p.reflect(ProviderKind::Codex, &statuses), None);
        statuses.apply(Report::Clear { record: screen });
        assert_eq!(
            p.reflect(ProviderKind::Codex, &statuses),
            Some(if child { Working } else { AwaitingInstruction })
        );
        if let Some(id) = id {
            assert_eq!(
                p.subagent_turns_observed(&[(id.clone(), SubagentTurn::Ended)]),
                Some(AwaitingInstruction)
            );
        }
        root(&mut statuses, S::Done);
        root(&mut statuses, S::Working);
        assert_eq!(p.reflect(ProviderKind::Codex, &statuses), Some(Working));
    }
}

#[test]
fn test_子の上限_終了した子だけを入れ替えプロセス終了で全員を忘れる() {
    // Given
    let mut p = ConversationProgress::launched(true);
    for n in 0..ConversationProgress::MAX_SUBAGENTS {
        start(&mut p, &n.to_string());
    }
    // When
    let new = start(&mut p, "new");
    assert_eq!(
        p.subagent_turns_observed(&[(new.clone(), SubagentTurn::Ended)]),
        None
    );
    p.subagent_turns_observed(&[(SubagentId::parse("0").unwrap(), SubagentTurn::Ended)]);
    start(&mut p, "new");
    // Then
    assert_eq!(
        p.transcribed_subagents().len(),
        ConversationProgress::MAX_SUBAGENTS
    );
    assert_eq!(
        p.subagent_turns_observed(&[(new.clone(), SubagentTurn::Ended)]),
        Some(Working)
    );
    p.process_exited(None);
    assert!(p.transcribed_subagents().is_empty());
    assert_eq!(p.activity(), AwaitingInstruction);
}

#[test]
fn test_親の停止_doneを挟まずidleになっても子の終了を待つ() {
    // Given
    let mut p = ConversationProgress::launched(true);
    let child = start(&mut p, "a");
    let mut statuses = TerminalProgramStatuses::new(1.into());
    root(&mut statuses, S::Working);
    p.stopped(Some(&statuses), NotReported);
    // When
    root(&mut statuses, S::Idle);
    let activity = p.reflect(ProviderKind::Codex, &statuses);
    // Then
    assert_eq!(activity, Some(Working));
    assert_eq!(
        p.subagent_turns_observed(&[(child.clone(), SubagentTurn::Ended)]),
        Some(AwaitingInstruction)
    );
}

#[test]
fn test_子の照合_終了と再開をまとめて受け順序によらず作業中を保つ() {
    for reverse in [false, true] {
        // Given
        let mut p = ConversationProgress::launched(true);
        let a = start(&mut p, "a");
        let b = start(&mut p, "b");
        p.subagent_turns_observed(&[(b.clone(), SubagentTurn::Ended)]);
        p.stopped(None, NotReported);
        let mut turns = [(a, SubagentTurn::Ended), (b, SubagentTurn::Running)];
        if reverse {
            turns.reverse();
        }
        assert!(p.subagent_turns_change(&turns));
        // When
        let activity = p.read(ConversationReading::SubagentTurns { turns: &turns });
        // Then
        assert_eq!(activity, Some(Working));
        assert!(p.awaits_subagents());
        assert!(!p.subagent_turns_change(&turns));
        assert_eq!(p.subagent_turns_observed(&turns), None);
    }
}

#[test]
fn test_子の通知_記録による観測と許可待ちを区別し同じ識別子の新しい通知で置き換える() {
    // Given
    let mut p = ConversationProgress::launched(true);
    let id = start(&mut p, "a");
    p.stopped(None, NotReported);
    // When
    for notice in [SubagentNotice::Progressed, SubagentNotice::Stopped] {
        assert_eq!(p.subagent_noticed(id.clone(), notice), Working);
    }
    p.subagent_noticed(id.clone(), SubagentNotice::AwaitsPermission);
    let turns = [(id.clone(), SubagentTurn::Ended)];
    // Then
    assert!(p.transcribed_subagents().is_empty());
    assert!(!p.subagent_turns_change(&turns));
    assert_eq!(p.subagent_turns_observed(&turns), None);
    assert_eq!(p.activity(), AwaitingAnswer);
    assert_eq!(
        p.subagent_noticed(
            id,
            SubagentNotice::Started {
                transcript_ref: "new".into()
            }
        ),
        Working
    );
    assert_eq!(p.transcribed_subagents()[0].transcript_ref(), "new");
}

#[test]
fn test_プロセス終了_世代のない終了を重ねても終了済みの版を反映せず次の世代を反映する() {
    // Given
    let mut progress = ConversationProgress::launched(true);
    let mut exited = TerminalProgramStatuses::new(7.into());
    root(&mut exited, S::Blocked);
    let mut next = TerminalProgramStatuses::new(8.into());
    root(&mut next, S::Blocked);
    assert!(progress.awaits(exited.version()));
    // When
    progress.process_exited(Some(7.into()));
    let awaiting = progress.awaits(exited.version());
    progress.process_exited(None);
    // Then
    assert!(!awaiting);
    assert!(!progress.awaits(exited.version()));
    assert_eq!(progress.reflect(ProviderKind::Codex, &exited), None);
    assert!(progress.awaits(next.version()));
    assert_eq!(
        progress.reflect(ProviderKind::Codex, &next),
        Some(AwaitingAnswer)
    );
}
