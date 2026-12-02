#![cfg(unix)]
use std::process::Command;

#[test]
fn test_cli_同梱サーバの起動失敗は終了状態とstderrを表示する() {
    use std::os::unix::fs::PermissionsExt;
    // Given
    let dir = tempfile::tempdir().unwrap();
    let cli = dir.path().join("releash");
    std::fs::copy(env!("CARGO_BIN_EXE_releash"), &cli).unwrap();
    let daemon = dir.path().join("releashd");
    std::fs::write(&daemon, "#!/bin/sh\nprintf 'startup failure' >&2\nexit 7\n").unwrap();
    std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o700)).unwrap();
    // When
    let output = Command::new(cli)
        .arg("--data-dir")
        .arg(dir.path().join("data"))
        .args(["server", "start", "--json"])
        .output()
        .unwrap();
    // Then
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("7"));
    assert!(error.contains("startup failure"));
    assert!(error.contains("終了"));
    let value: serde_json::Value = serde_json::from_str(&error).unwrap();
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("startup failure"));
    assert!(value["error"]["guidance"]
        .as_str()
        .unwrap()
        .contains("releash server start"));
}
