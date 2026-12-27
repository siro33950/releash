use super::*;

#[test]
fn test_provider起動設定_resumeの空session_idを拒否する() {
    // Given — 空白の会話ID
    // When / Then
    assert_eq!(
        ProviderSessionLaunch::resume(" ").unwrap_err(),
        ProviderSessionLaunchError::ProviderSessionIdMissing
    );
}

#[test]
fn test_provider起動設定_空の初回指示を拒否する() {
    // Given — 空白の指示
    // When / Then
    assert_eq!(
        InitialSessionLaunch::new_with_initial_instruction(" ").unwrap_err(),
        ProviderSessionLaunchError::InitialInstructionMissing
    );
}
