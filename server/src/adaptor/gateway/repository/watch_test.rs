use super::*;
use notify_debouncer_mini::DebouncedEventKind;

fn make_event(path: &str) -> DebouncedEvent {
    DebouncedEvent {
        path: PathBuf::from(path),
        kind: DebouncedEventKind::Any,
    }
}

#[test]
fn test_worktree登録変更_最初のdirectory作成と配下の追加削除を検出する() {
    for path in [
        "/repo/.git/worktrees",
        "/repo/.git/worktrees/first",
        "/repo/.git/worktrees/first/gitdir",
    ] {
        assert_eq!(classify_git_dir_events(&[make_event(path)]), (true, false));
    }
}

#[test]
fn test_git監視_変更したパスからブランチと索引の更新対象を判定する() {
    // Given
    for (path, branch, index) in [
        ("/repo/.git/index", false, true),
        ("/repo/.git/index.lock", false, true),
        ("/repo/.git/HEAD", true, false),
        ("/repo/.git/refs/heads/main", true, false),
        ("/repo/.git/COMMIT_EDITMSG", false, true),
        ("/repo/.git/config", false, false),
        ("/repo/.git/worktrees/feat/index", false, true),
    ] {
        // When
        let changes = classify_git_dir_events(&[make_event(path)]);
        // Then
        assert_eq!(changes, (branch, index), "{path}");
    }
}

#[test]
fn classify_mixed_events() {
    let events = vec![
        make_event("/repo/.git/refs/heads/feature"),
        make_event("/repo/.git/index"),
    ];
    let (branch, index) = classify_git_dir_events(&events);
    assert!(branch);
    assert!(index);
}
