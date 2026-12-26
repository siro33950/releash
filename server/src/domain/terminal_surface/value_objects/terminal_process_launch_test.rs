use super::{ChildProcessEnvironment, TerminalProcessLaunch, TerminalProcessLaunchError};

#[test]
fn test_terminal_process_launch_構造化された実行情報を保持する() {
    // Given
    let environment = ChildProcessEnvironment::new(vec![(
        "RELEASH_BINDING_ID".to_string(),
        "binding-1".to_string(),
    )])
    .unwrap();
    // When
    let launch = TerminalProcessLaunch::new(
        "/usr/bin/provider",
        vec!["resume".to_string(), "provider-session-1".to_string()],
        environment,
    )
    .unwrap();

    // Then
    assert_eq!(launch.executable(), "/usr/bin/provider");
    assert_eq!(
        launch.arguments(),
        &["resume".to_string(), "provider-session-1".to_string()]
    );
    assert_eq!(
        launch.environment().variables(),
        &[("RELEASH_BINDING_ID".to_string(), "binding-1".to_string())]
    );
}

#[test]
fn test_端末起動_実行ファイルが空か空白だけなら拒否する() {
    for executable in ["", " "] {
        // Given
        let environment = ChildProcessEnvironment::new(vec![]).unwrap();
        // When
        let result = TerminalProcessLaunch::new(executable, vec![], environment);
        // Then
        assert_eq!(
            result.unwrap_err(),
            TerminalProcessLaunchError::ExecutableMissing
        );
    }
}
