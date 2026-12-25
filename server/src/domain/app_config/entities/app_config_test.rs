use super::*;

fn config() -> AppConfig {
    config_with_paths(vec![], HashMap::new())
}

fn config_with_paths(paths: Vec<String>, trusts: HashMap<String, RepositoryTrust>) -> AppConfig {
    AppConfig::new(
        false,
        false,
        paths,
        trusts,
        String::new(),
        String::new(),
        TelemetryConfig {
            crash_reporting: false,
            performance_telemetry: false,
        },
        WorkflowConfig {
            approval_auto_approve: false,
        },
        HashMap::new(),
        HashMap::new(),
    )
}

#[test]
fn test_terminal起動設定_nulを含む入力で既存設定を変えない() {
    // Given
    let mut app = AppConfig {
        auto_launch: false,
        start_minimized: false,
        repo_paths: vec![],
        external_editor: String::new(),
        terminal_startup_command: "echo ready".into(),
        ..config()
    };
    // When
    let result = app.update_terminal_startup_command("bad\0command".into());
    // Then
    assert!(result.is_err());
    assert_eq!(app.terminal_startup_command, "echo ready");
}

#[test]
fn test_追加_新規パス() {
    let mut app = config();

    let added = app.add_repo_path("/repo/a");
    assert!(added);
    assert_eq!(app.repo_paths(), vec!["/repo/a"]);
}

#[test]
fn test_追加_重複はfalse() {
    let mut app = config();

    app.add_repo_path("/repo/a");
    let added = app.add_repo_path("/repo/a");
    assert!(!added);
    assert_eq!(app.repo_paths().len(), 1);
}

#[test]
fn test_追加_正規化してから重複判定() {
    let mut app = config();

    app.add_repo_path("/repo/a/");
    let added = app.add_repo_path("/repo/a");
    assert!(!added);
}

#[test]
fn test_追加_空パスはfalse() {
    let mut app = config();

    let added = app.add_repo_path("");
    assert!(!added);
    assert!(app.repo_paths().is_empty());
}

#[test]
fn test_削除_既存() {
    let mut app = config();

    app.add_repo_path("/repo/a");
    let removed = app.remove_repo_path("/repo/a");
    assert!(removed);
    assert!(app.repo_paths().is_empty());
}

#[test]
fn test_削除_未存在はfalse() {
    let mut app = config();

    let removed = app.remove_repo_path("/repo/a");
    assert!(!removed);
}

#[test]
fn test_信用_登録先だけに記録し登録解除で忘れる() {
    // Given
    let mut app = config();
    app.add_repo_path("/repo");
    // When / Then
    assert!(app.decide_repository_trust("/other", true).is_err());
    assert!(app.repository_trusts().is_empty());
    for (trusted, expected) in [
        (true, RepositoryTrust::Trusted),
        (false, RepositoryTrust::Declined),
    ] {
        app.decide_repository_trust("/repo/", trusted).unwrap();
        assert_eq!(app.repository_trust("/repo").unwrap(), expected);
    }
    app.remove_repo_path("/repo/");
    assert!(app.repository_trust("/repo").is_err());
    app.add_repo_path("/repo");
    assert_eq!(
        app.repository_trust("/repo").unwrap(),
        RepositoryTrust::Undecided
    );
}

#[test]
fn test_設定復元_登録パスと信用のキーの末尾の区切りを正規化する() {
    // Given
    let paths = vec!["/one/".into(), "/two".into()];
    let trusts = HashMap::from([
        ("/one".into(), RepositoryTrust::Trusted),
        ("/two/".into(), RepositoryTrust::Declined),
    ]);
    // When
    let app = config_with_paths(paths, trusts);
    // Then
    assert_eq!(app.repo_paths(), ["/one", "/two"]);
    assert_eq!(
        app.repository_trust("/one").unwrap(),
        RepositoryTrust::Trusted
    );
    assert_eq!(
        app.repository_trust("/two").unwrap(),
        RepositoryTrust::Declined
    );
}
