use releash::daemon::{current_executable, executable};

#[cfg(unix)]
#[tokio::test]
async fn test_起動診断_stderrの末尾だけを返し空ファイルも扱う() {
    use std::os::unix::fs::PermissionsExt;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let daemon = directory.path().join("releashd");
    let text = "x".repeat(9000) + "failure";
    for (script, expected) in [
        (
            format!("#!/bin/sh\nprintf '%s' '{text}' >&2\nexit 1\n"),
            Some(text.as_str()),
        ),
        ("#!/bin/sh\nexit 1\n".to_string(), None),
    ] {
        std::fs::write(&daemon, script).unwrap();
        std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o700)).unwrap();
        // When
        let error =
            releash::daemon::start(&daemon, &directory.path().join("data"), directory.path())
                .await
                .unwrap_err();
        // Then
        let releash::daemon::DaemonError::Exited { stderr: tail, .. } = error else {
            panic!("unexpected error: {error}");
        };
        match expected {
            Some(_) => {
                assert_eq!(tail.len(), 8192);
                assert!(tail.ends_with("failure"));
            }
            None => assert_eq!(tail, ""),
        }
    }
}

#[test]
fn test_同梱サーバパス_実行ファイルの実体の隣を返す() {
    // Given
    let current = std::env::current_exe().unwrap().canonicalize().unwrap();
    // When
    let resolved = current_executable().unwrap();
    let daemon = executable(&resolved);
    // Then
    assert_eq!(resolved, current);
    assert_eq!(daemon.parent(), resolved.parent());
    assert_eq!(daemon.file_name().unwrap(), "releashd");
}

#[test]
fn test_同梱サーバパス_存在しない実行ファイルでもパスだけを返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let current = directory.path().join("releash");
    // When
    let daemon = executable(&current);
    // Then
    assert_eq!(daemon, directory.path().join("releashd"));
    assert!(!daemon.exists());
}
