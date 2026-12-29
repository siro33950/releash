use super::*;

fn set(id: &str, status: ProgramStatus) -> ProgramStatusReport {
    ProgramStatusReport::Set {
        record: ProgramStatusRecordId::parse(id).unwrap(),
        status,
    }
}

#[test]
fn test_状態記録_同じ状態の再通知で版を保ち上限では最も古い記録を入れ替える() {
    // Given
    let mut statuses = TerminalProgramStatuses::new(1.into());
    assert!(!statuses.version().has_changed());
    statuses.apply(set("0", ProgramStatus::Idle));
    statuses.apply(set("1", ProgramStatus::Blocked));
    for n in 2..256 {
        statuses.apply(set(&n.to_string(), ProgramStatus::Idle));
    }
    let version = statuses.version();
    // When
    let repeated = statuses.apply(set("0", ProgramStatus::Idle));
    let after_repeat = statuses.version();
    let added = statuses.apply(set("256", ProgramStatus::Working));
    // Then
    assert!(!repeated);
    assert_eq!(after_repeat, version);
    assert!(added);
    assert_ne!(statuses.version(), version);
    assert!(!statuses.has_blocked());
    assert_eq!(statuses.records.len(), 256);
    assert_eq!(
        statuses.records[&ProgramStatusRecordId::parse("256").unwrap()],
        ProgramStatus::Working
    );
}

#[test]
fn test_状態記録_取消は階層単位で子孫を消し根の取消後も変更済みである() {
    // Given
    let mut statuses = TerminalProgramStatuses::new(1.into());
    for id in ["a", "a/b", "ab"] {
        statuses.apply(set(id, ProgramStatus::Blocked));
    }
    let clear = ProgramStatusReport::Clear {
        record: ProgramStatusRecordId::parse("a").unwrap(),
    };
    // When
    assert!(statuses.apply(clear.clone()));
    let version = statuses.version();
    // Then
    assert!(!statuses.apply(clear));
    assert_eq!(statuses.version(), version);
    assert!(statuses.has_blocked());
    assert!(statuses.apply(ProgramStatusReport::Clear {
        record: ProgramStatusRecordId::root()
    }));
    assert!(!statuses.has_blocked());
    assert!(statuses.version().has_changed());
}

#[test]
fn test_状態記録_取消後に上限を超えたら残っている最古の記録を取り除く() {
    // Given
    let mut statuses = TerminalProgramStatuses::new(1.into());
    statuses.apply(set("old", ProgramStatus::Idle));
    statuses.apply(ProgramStatusReport::Clear {
        record: ProgramStatusRecordId::parse("old").unwrap(),
    });
    for n in 0..256 {
        statuses.apply(set(&n.to_string(), ProgramStatus::Idle));
    }
    // When
    statuses.apply(set("256", ProgramStatus::Working));
    // Then
    assert_eq!(statuses.records.len(), 256);
    assert!(!statuses
        .records
        .contains_key(&ProgramStatusRecordId::parse("0").unwrap()));
    assert_eq!(
        statuses.records[&ProgramStatusRecordId::parse("256").unwrap()],
        ProgramStatus::Working
    );
}

#[test]
fn test_根の状態_上限で根が消えても明示的な取消まで作業中である() {
    use crate::domain::terminal_surface::RootWorkState;
    // Given
    let mut statuses = TerminalProgramStatuses::new(1.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Working,
    });
    for n in 0..TerminalProgramStatuses::MAX_RECORDS {
        statuses.apply(set(&n.to_string(), ProgramStatus::Idle));
    }
    assert_eq!(statuses.root(), None);
    assert_eq!(statuses.root_work().state(), RootWorkState::InProgress);
    // When
    let changed = statuses.apply(ProgramStatusReport::Clear {
        record: ProgramStatusRecordId::root(),
    });
    // Then
    assert!(changed);
    assert_eq!(statuses.root_work().state(), RootWorkState::Unreported);
}
