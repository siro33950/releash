use super::ProviderKind;

#[test]
fn test_provider表示名_各providerの利用者向けの名前を返す() {
    // Given
    let providers = [ProviderKind::Claude, ProviderKind::Codex];

    // When
    let names = providers.map(ProviderKind::display_name);

    // Then
    assert_eq!(names, ["Claude", "Codex"]);
}

#[test]
fn test_背景の作業_claudeは停止通知を使いcodexは子の記録を使う() {
    use super::BackgroundWorkSource::*;
    // Given
    let providers = [ProviderKind::Claude, ProviderKind::Codex];
    // When
    let sources = providers.map(ProviderKind::background_work_source);
    // Then
    assert_eq!(sources, [StopNotification, SubagentTranscript]);
}
