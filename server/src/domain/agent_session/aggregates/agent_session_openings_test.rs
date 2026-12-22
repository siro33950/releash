use super::*;
use AgentSessionAccess as Access;
use AgentSessionAvailability as Presence;
use AgentSessionOpenFailure as Failure;
use AgentSessionOpenOutcome as Outcome;

type Openings = AgentSessionOpenings<&'static str>;
const EXIT: AgentSessionLifecycleEvent = AgentSessionLifecycleEvent::ProcessExited {
    last_exit_abnormal: false,
};

fn running(openings: &mut Openings) -> AgentSessionOpeningTrial {
    let trial = openings.begin("s").unwrap();
    assert!(openings.start(&trial));
    trial
}

#[test]
fn test_購読開始_同じ試みを重ねず判定中も待ち再購読の取消で失敗に戻る() {
    // Given
    let mut openings = Openings::default();
    let trial = running(&mut openings);
    // When
    let duplicate = openings.begin("s");
    let restarted = openings.start(&trial);
    openings.abandon(&trial);
    // Then
    assert!(duplicate.is_none());
    assert!(!restarted);
    assert_eq!(
        openings.access("s", Presence::Indeterminate),
        Access::Opening
    );

    // When
    let exit = openings.conclude(&trial, Err(Failure::Archived));
    // Then
    assert!(exit.is_none());
    assert_eq!(openings.access("s", Presence::Archived), Access::Archived);

    // When
    let retry = openings.begin("s").unwrap();
    let duplicate = openings.begin("s");
    // Then
    assert_eq!(openings.access("s", Presence::Paused), Access::Opening);
    assert!(duplicate.is_none());

    // When
    openings.abandon(&retry);
    let started = openings.start(&retry);
    // Then
    assert_eq!(
        openings.access("s", Presence::Paused),
        Access::Failed(Failure::Archived)
    );
    assert_eq!(openings.access("s", Presence::Open), Access::Ready);
    assert!(!started);
}

#[test]
fn test_停止_開始前と失敗後は停止を渡し取消でも失敗に戻さない() {
    for before_start in [true, false] {
        // Given
        let mut openings = Openings::default();
        let trial = running(&mut openings);
        openings.fail(&trial, "failure");
        let retry = before_start.then(|| openings.begin("s").unwrap());
        // When
        let forwarded = openings.observe("s", &[EXIT]);
        if let Some(retry) = retry {
            openings.abandon(&retry);
        }
        // Then
        assert_eq!(forwarded, [EXIT]);
        assert_eq!(openings.access("s", Presence::Paused), Access::Unopened);
    }
}

#[test]
fn test_置換_後継が起動しなければ停止を捨てて失敗理由を残す() {
    for (result, cause) in [
        (Ok(Outcome::Restarted), None),
        (
            Err(Failure::SuccessorNotStarted(Some("spawn"))),
            Some("spawn"),
        ),
    ] {
        // Given
        let mut openings = Openings::default();
        let trial = running(&mut openings);
        // When
        let forwarded = openings.observe("s", &[EXIT]);
        // Then
        assert!(forwarded.is_empty());
        // When
        let exit = openings.conclude(&trial, result);
        openings.fail(&trial, "late");
        // Then
        assert!(exit.is_none());
        assert_eq!(
            openings.access("s", Presence::Paused),
            Access::Failed(Failure::SuccessorNotStarted(cause))
        );
    }
}

#[test]
fn test_停止_置換以外なら結末にかかわらず停止を一度渡し配信結果を反映する() {
    for result in [Ok(Outcome::Attached), Err(Failure::Indeterminate)] {
        for delivery in [Ok(()), Err("save")] {
            // Given
            let mut openings = Openings::default();
            let trial = running(&mut openings);
            let event = AgentSessionLifecycleEvent::InitialInstructionAdmitted;
            // When
            let forwarded = openings.observe("s", &[EXIT, event.clone()]);
            // Then
            assert_eq!(forwarded, [event]);
            // When
            let exit = openings.conclude(&trial, result.clone()).unwrap();
            let duplicate = openings.begin("s");
            let repeated = openings.conclude(&trial, Ok(Outcome::Attached));
            // Then
            assert_eq!(exit.exit(), &EXIT);
            assert!(duplicate.is_none());
            assert!(repeated.is_none());
            // When
            openings.settle_withheld_exit(exit.clone(), delivery);
            openings.settle_withheld_exit(exit, Err("late"));
            // Then
            assert_eq!(
                openings.access("s", Presence::Paused),
                match delivery {
                    Ok(()) => Access::Unopened,
                    Err(error) => Access::Failed(Failure::Procedure(error)),
                }
            );
        }
    }
}

#[test]
fn test_再開と削除と後継起動_古い試みの結末で次の試みを変えない() {
    // Given
    let mut openings = Openings::default();
    let trial = running(&mut openings);
    let _ = openings.observe("s", &[EXIT]);
    // When
    let resumed = openings.observe("s", &[AgentSessionLifecycleEvent::Resumed]);
    let next = running(&mut openings);
    let stale = openings.conclude(&trial, Err(Failure::Indeterminate));
    openings.fail(&trial, "late");
    // Then
    assert_eq!(resumed, [AgentSessionLifecycleEvent::Resumed]);
    assert!(stale.is_none());
    assert_eq!(openings.access("s", Presence::Paused), Access::Opening);

    // Given
    openings.fail(&next, "failed");
    let pending = openings.begin("older").unwrap();
    // When
    let ids = openings.predecessors(&["s".into(), "absent".into(), "older".into()]);
    // Then
    assert_eq!(ids, ["s", "older"]);

    // Given
    let retry = running(&mut openings);
    // When
    openings.successor_started(&ids);
    let started = openings.start(&pending);
    let exit = openings.conclude(&retry, Ok(Outcome::Restarted));
    // Then
    assert!(!started);
    assert!(exit.is_none());
    assert_eq!(openings.access("s", Presence::Paused), Access::Unopened);

    // Given
    let removed = openings.begin("s").unwrap();
    // When
    openings.forget("s");
    let started = openings.start(&removed);
    // Then
    assert!(!started);
}

#[test]
fn test_使えなかった理由_手順が挙げた失敗だけを返す() {
    // Given
    let failures = [
        Failure::Archived,
        Failure::Indeterminate,
        Failure::SuccessorNotStarted(None),
        Failure::SuccessorNotStarted(Some("launch")),
        Failure::Procedure("resume"),
    ];
    // When
    let procedure: Vec<_> = failures.iter().map(Failure::procedure_failure).collect();
    // Then
    assert_eq!(
        procedure,
        [None, None, None, Some(&"launch"), Some(&"resume")]
    );
}
