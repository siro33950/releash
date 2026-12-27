use super::TerminalSurfaceRuntimeLifecycle;

#[test]
fn test_ターミナル実行環境_識別子を保持し終了開始後は変更を再受理しない() {
    // Given
    let mut lifecycle = TerminalSurfaceRuntimeLifecycle::new("application-process".to_string());
    assert_eq!(lifecycle.runtime_id(), "application-process");
    assert!(lifecycle.admit_mutation().is_ok());

    // When
    lifecycle.begin_shutdown();
    lifecycle.begin_shutdown();

    // Then
    assert!(lifecycle.admit_mutation().is_err());
}
