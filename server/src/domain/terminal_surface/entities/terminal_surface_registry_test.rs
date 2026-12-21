use super::*;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workspace_tree::WorkspaceIdentity;

fn session(
    runtime_generation: u64,
    session_key: &str,
    worktree_path: Option<&str>,
    label: Option<&str>,
) -> TerminalSurface {
    let workspace = WorkspaceIdentity::new(worktree_path.unwrap_or("/"));
    let mut session = TerminalSurface::new_with_session_key(
        runtime_generation,
        session_key.to_string(),
        TerminalSurfaceOwner::session(workspace, session_key).unwrap(),
        label.map(str::to_string),
    );
    session.worktree_path = worktree_path.map(str::to_string);
    session
}

#[test]
fn test_ターミナル画面_実行世代_単調増加で採番する() {
    let mut registry = TerminalSurfaceRegistry::default();

    assert_eq!(registry.next_runtime_generation(), 1);
    assert_eq!(registry.next_runtime_generation(), 2);
    assert_eq!(registry.next_runtime_generation(), 3);
}

#[test]
fn test_ターミナル画面_登録簿_追加参照削除が一致する() {
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(10, "key-1", Some("/repo"), Some("dev")));

    let found = registry.find_by_session_key("key-1").unwrap();
    assert_eq!(found.runtime_generation.value(), 10);
    assert_eq!(found.label.as_deref(), Some("dev"));

    assert!(registry.find_by_session_key("missing").is_none());
    assert_eq!(registry.remove(10).unwrap().session_key, "key-1");
    assert_eq!(registry.len(), 0);
}

#[test]
fn test_ターミナル画面登録簿_概要を可変セッションを公開せず列挙する() {
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key-1", Some("/repo"), Some("dev")));
    registry.insert(session(2, "key-2", Some("/repo2"), None));

    let snapshots = registry.list_summaries();

    assert_eq!(snapshots.len(), 2);
    assert!(snapshots
        .iter()
        .any(|snapshot| snapshot.runtime_generation.value() == 1));
    assert!(snapshots
        .iter()
        .any(|snapshot| snapshot.runtime_generation.value() == 2));
}

#[test]
fn test_ターミナル画面終了対象_作業木が一致する画面だけを選ぶ() {
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key-1", Some("/repo"), Some("dev")));
    registry.insert(session(2, "key-2", Some("/repo"), Some("test")));
    registry.insert(session(3, "key-3", Some("/other"), None));
    registry.insert(session(4, "key-4", None, None));

    let mut targets = registry.select_kill_targets_by_worktree("/repo");
    targets.sort_unstable();

    assert_eq!(targets, vec![1, 2]);
}

#[test]
fn test_ターミナル画面終了_登録簿内のプロセス状態を更新する() {
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key-1", Some("/repo"), None));

    assert_eq!(registry.mark_exited(1, Some(42)), Some(0));
    let snapshot = registry.get(1).unwrap().clone();
    assert!(snapshot.process_state.is_exited());
    assert_eq!(snapshot.process_state.exit_code(), Some(42));
    assert!(registry.mark_exited(999, None).is_none());
}

#[test]
fn test_ターミナル画面生成予約_同一作業木で旧上限を超えて成功する() {
    let mut registry = TerminalSurfaceRegistry::default();

    for index in 0..33 {
        let session_key = format!("key-{index}");
        let reservation = registry.reserve_spawn_slot(&session_key).unwrap();
        registry.complete_spawn_slot(&reservation);
        registry.insert(session(index + 1, &session_key, Some("/repo"), None));
    }

    assert_eq!(registry.len(), 33);
}

#[test]
fn test_ターミナル画面生成予約_生存中または予約済み所有者を拒否する() {
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "live-key", Some("/repo"), None));

    assert_eq!(
        registry.reserve_spawn_slot("live-key"),
        Err(TerminalSurfaceSpawnReservationError::OwnerOccupied(
            "live-key".to_string()
        ))
    );

    let reservation = registry.reserve_spawn_slot("reserved-key").unwrap();
    assert_eq!(
        registry.reserve_spawn_slot("reserved-key"),
        Err(TerminalSurfaceSpawnReservationError::OwnerOccupied(
            "reserved-key".to_string()
        ))
    );

    registry.rollback_spawn_slot(&reservation);
    assert!(registry.reserve_spawn_slot("reserved-key").is_ok());
}

#[test]
fn test_貼り付け_受付のたびに保留分だけを順番に一度返す() {
    // Given
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key", None, None));

    // When
    let a = registry.submit_paste("key", "a".into());
    let stopped = registry.observe_paste_acceptance(1, false);
    let b = registry.submit_paste("key", "b".into());
    let ready = registry.observe_paste_acceptance(1, true);
    let repeated = registry.observe_paste_acceptance(1, true);
    let empty = registry.submit_paste("key", String::new());
    let immediate = registry.submit_paste("key", "c".into()).unwrap().unwrap();
    registry.observe_paste_acceptance(1, false);
    let d = registry.submit_paste("key", "d".into());
    let resumed = registry.observe_paste_acceptance(1, true);

    // Then
    assert_eq!(a, Ok(None));
    assert!(stopped.is_empty());
    assert_eq!(b, Ok(None));
    assert_eq!(
        ready
            .into_iter()
            .map(|p| (p.runtime_generation(), p.into_text()))
            .collect::<Vec<_>>(),
        [(1, "a".to_owned()), (1, "b".to_owned())]
    );
    assert!(repeated.is_empty());
    assert_eq!(empty, Ok(None));
    assert_eq!(
        (immediate.runtime_generation(), immediate.into_text()),
        (1, "c".to_owned())
    );
    assert_eq!(d, Ok(None));
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed.into_iter().next().unwrap().into_text(), "d");
}

#[test]
fn test_貼り付け_上限は世代別の本文バイト数で最初の一件は制限しない() {
    // Given
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "a", None, None));
    registry.insert(session(2, "b", None, None));
    let cap = HELD_PASTE_BYTES_CAPACITY;
    registry.submit_paste("a", "x".repeat(cap - 3)).unwrap();
    registry.submit_paste("b", String::new()).unwrap();

    // When
    let over = registry.submit_paste("a", "あx".into());
    let exact = registry.submit_paste("a", "あ".into());
    let first = registry.submit_paste("b", "x".repeat(cap + 1));

    let ready_a = registry.observe_paste_acceptance(1, true);
    let ready_b = registry.observe_paste_acceptance(2, true);

    // Then
    assert_eq!(over, Err(TerminalSurfacePasteError::HeldCapacityExceeded));
    assert_eq!(exact, Ok(None));
    assert_eq!(first, Ok(None));
    assert_eq!(ready_a.len(), 2);
    assert_eq!(ready_b.len(), 1);
}

#[test]
fn test_貼り付け_終了と削除で破棄し古い通知を次の世代に使わない() {
    // Given
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key", None, None));
    registry.submit_paste("key", "old".into()).unwrap();

    // When
    let exit = registry.mark_exited(1, Some(0));
    let repeated = registry.mark_exited(1, None);
    let after_exit = registry.observe_paste_acceptance(1, true);
    let cleared = registry.paste_ingresses.is_empty();
    let late = registry.submit_paste("key", "late".into());
    let empty_after_exit = registry.submit_paste("key", String::new());
    registry.remove(1);
    let empty = registry.submit_paste("key", String::new());
    let missing = registry.submit_paste("key", "late".into());
    registry.insert(session(2, "key", None, None));
    let new = registry.submit_paste("key", "new".into());
    let stale = registry.observe_paste_acceptance(1, true);
    registry.remove(2);

    // Then
    assert_eq!(exit, Some(0));
    assert_eq!(repeated, None);
    assert!(after_exit.is_empty());
    assert!(cleared);
    assert_eq!(
        late,
        Err(TerminalSurfacePasteError::WriteTarget(
            TerminalSurfaceWriteTargetError::NotWritable
        ))
    );
    assert_eq!(
        empty_after_exit,
        Err(TerminalSurfacePasteError::WriteTarget(
            TerminalSurfaceWriteTargetError::NotWritable
        ))
    );
    assert_eq!(
        empty,
        Err(TerminalSurfacePasteError::WriteTarget(
            TerminalSurfaceWriteTargetError::NotFound
        ))
    );
    assert_eq!(
        missing,
        Err(TerminalSurfacePasteError::WriteTarget(
            TerminalSurfaceWriteTargetError::NotFound
        ))
    );
    assert_eq!(new, Ok(None));
    assert!(stale.is_empty());
    assert!(registry.paste_ingresses.is_empty());
}

#[test]
fn test_貼り付け_引き渡した本文は次の預かりの上限に含めない() {
    // Given
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "key", None, None));
    registry
        .submit_paste("key", "x".repeat(HELD_PASTE_BYTES_CAPACITY))
        .unwrap();

    // When
    registry.observe_paste_acceptance(1, true);
    registry.observe_paste_acceptance(1, false);
    let first = registry.submit_paste("key", "a".into());
    let second = registry.submit_paste("key", "b".into());

    // Then
    assert_eq!(first, Ok(None));
    assert_eq!(second, Ok(None));
}

#[test]
fn test_書き込み先_動作中の世代を返し終了済みと宛先不在を区別する() {
    // Given
    let mut registry = TerminalSurfaceRegistry::default();
    registry.insert(session(1, "stopped", None, None));
    registry.mark_exited(1, Some(0));
    registry.insert(session(2, "running", None, None));

    // When
    let running = registry.write_target("running");
    let stopped = registry.write_target("stopped");
    let missing = registry.write_target("missing");

    // Then
    assert_eq!(running, Ok(2));
    assert_eq!(stopped, Err(TerminalSurfaceWriteTargetError::NotWritable));
    assert_eq!(missing, Err(TerminalSurfaceWriteTargetError::NotFound));
}
