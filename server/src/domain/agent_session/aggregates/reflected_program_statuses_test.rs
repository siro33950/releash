use super::*;
use crate::domain::terminal_surface::{ProgramStatus, ProgramStatusRecordId, ProgramStatusReport};

#[test]
fn test_活動反映_codexの変更済みの版だけを世代ごとに一度反映する() {
    // Given
    let mut reflected = ReflectedProgramStatuses::default();
    for generation in [1, 2] {
        let mut statuses = TerminalProgramStatuses::new(generation.into());
        assert_eq!(reflected.reflect(ProviderKind::Codex, &statuses), None);
        // When
        statuses.apply(ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status: ProgramStatus::Working,
        });
        // Then
        assert_eq!(
            reflected.reflect(ProviderKind::Codex, &statuses),
            Some(AgentSessionActivity::Working)
        );
        assert_eq!(reflected.reflect(ProviderKind::Codex, &statuses), None);
    }
}

#[test]
fn test_活動反映_停止の受領後は停止前の版を反映せず次の版を反映する() {
    // Given
    let mut reflected = ReflectedProgramStatuses::default();
    let mut statuses = TerminalProgramStatuses::new(1.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Working,
    });
    // When
    reflected.stop_received(&ReceivedProviderStop::for_test("session"), &statuses);
    // Then
    assert_eq!(reflected.reflect(ProviderKind::Codex, &statuses), None);
    // When
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Blocked,
    });
    // Then
    assert_eq!(
        reflected.reflect(ProviderKind::Codex, &statuses),
        Some(AgentSessionActivity::AwaitingAnswer)
    );
}

#[test]
fn test_活動反映_通知があり未反映の版だけが反映を待つ() {
    // Given
    let mut reflected = ReflectedProgramStatuses::default();
    let mut statuses = TerminalProgramStatuses::new(1.into());
    // When
    let initial = reflected.awaits(statuses.version());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Working,
    });
    let pending = reflected.awaits(statuses.version());
    reflected.reflect(ProviderKind::Codex, &statuses);
    let completed = reflected.awaits(statuses.version());
    // Then
    assert!(!initial);
    assert!(pending);
    assert!(!completed);
}

#[test]
fn test_活動反映_claudeは活動を返さず反映した版を覚えて次の変更を待つ() {
    // Given
    let mut reflected = ReflectedProgramStatuses::default();
    let mut statuses = TerminalProgramStatuses::new(1.into());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Working,
    });
    // When
    let activity = reflected.reflect(ProviderKind::Claude, &statuses);
    let awaits_same = reflected.awaits(statuses.version());
    statuses.apply(ProgramStatusReport::Set {
        record: ProgramStatusRecordId::root(),
        status: ProgramStatus::Blocked,
    });
    // Then
    assert_eq!(activity, None);
    assert!(!awaits_same);
    assert!(reflected.awaits(statuses.version()));
}
