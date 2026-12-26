use super::*;

#[test]
fn test_定義フォルダ_保持したパスを外部編集に渡す() {
    // Given
    let path = PathBuf::from("/workflows");
    let directory = WorkflowDirectory::new(path.clone());
    // When / Then
    assert_eq!(directory.path(), path);
    assert_eq!(directory.editor_paths(), [path]);
}

#[test]
fn test_移行_指定先と既存の移行先には混ぜない() {
    // Given
    let home = PathBuf::from("/home/.releash");
    let legacy = PathBuf::from("/old");
    // When
    let specified = UserLayerPlacement::decide(UserLayerCandidates::Specified("/custom".into()));
    let existing = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: true,
        legacy: Some(legacy.clone()),
    });
    // Then
    assert_eq!(specified.directory().path(), Path::new("/custom"));
    assert_eq!(specified.leftover(), None);
    assert_eq!(existing.leftover(), Some(legacy.as_path()));
    assert_eq!(existing.directory().path(), home);
    for placement in [existing, specified] {
        assert_eq!(placement.migrate_from(), None);
        assert!(!placement.carries_over(OsStr::new("a.yml")));
    }
}
#[test]
fn test_補完設定_未作成と生成済みだけを書き換える() {
    // Given
    for (text, state, write) in [
        (None, LuarcState::Absent, true),
        (Some("old"), LuarcState::Generated, true),
        (Some("new"), LuarcState::Generated, true),
        (Some("old "), LuarcState::Edited, false),
    ] {
        // When
        let actual = LuarcState::of(text, &["old", "new"]);
        // Then
        assert_eq!(actual, state);
        assert_eq!(actual.should_write(), write);
    }
}
