use super::*;

#[test]
fn test_data_dir解決_明示指定と環境変数と既定の優先順() {
    // Given
    let explicit = PathBuf::from("explicit");
    let environment = PathBuf::from("environment");
    let default = default_data_dir_for_profile(BuildProfile::current())
        .ok_or_else(|| "OS data directory is unavailable".to_string());
    let resolve = |path, value: Option<&str>| {
        resolve_data_dir_with(path, |key| {
            assert_eq!(key, "RELEASH_DATA_DIR");
            value.map(Into::into)
        })
    };

    // When / Then
    assert_eq!(
        resolve(Some(explicit.clone()), Some("environment")),
        Ok(explicit)
    );
    assert_eq!(resolve(None, Some("environment")), Ok(environment));
    assert_eq!(resolve(None, Some("")), default);
    assert_eq!(resolve(None, None), default);
}

#[test]
fn test_workflow保存先_指定されたディレクトリを使い空指定は既定へ戻る() {
    // Given
    let resolve = |value: Option<&str>| {
        specified_workflows_dir_with(|key| {
            assert_eq!(key, "RELEASH_WORKFLOWS_DIR");
            value.map(Into::into)
        })
        .unwrap()
    };
    // When / Then
    assert_eq!(resolve(Some("")), None);
    assert_eq!(
        resolve(Some("custom/workflows")),
        Some(std::env::current_dir().unwrap().join("custom/workflows"))
    );
    assert_eq!(
        resolve(Some("/isolated/workflows")),
        Some(PathBuf::from("/isolated/workflows"))
    );
    assert_eq!(resolve(None), None);
}

#[test]
fn test_同梱定義_アプリ内はresourcesでそれ以外はリポジトリを使う() {
    // Given
    let app = PathBuf::from("/Releash.app/Contents/Helpers/releashd");
    let standalone = PathBuf::from("/target/debug/releashd");
    // When
    let bundled = builtin_directory(&app);
    let repository = builtin_directory(&standalone);
    // Then
    assert_eq!(
        bundled,
        PathBuf::from("/Releash.app/Contents/Resources/workflows")
    );
    assert_eq!(
        repository,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../workflows")
    );
}
