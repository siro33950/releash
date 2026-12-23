use super::*;

#[test]
fn test_開始通知の解釈_codexの参照なしだけを反映対象から外す() {
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    let start = |provider, transcript| {
        ProviderPayloadInterpretation::session_start(
            "binding",
            provider,
            scope.clone(),
            "conversation",
            transcript,
        )
    };

    // When
    let missing = start(ProviderKind::Codex, None);
    let blank = start(ProviderKind::Codex, Some(" "));

    // Then
    assert_eq!(
        missing,
        Ok(ProviderPayloadInterpretation::SessionStartWithoutTranscript)
    );
    assert_eq!(
        blank,
        Err(ProviderLifecycleInputError::Empty("transcript_ref"))
    );
    for (provider, transcript) in [
        (ProviderKind::Claude, None),
        (ProviderKind::Codex, Some("/rollout.jsonl")),
    ] {
        // Given
        let expected = ProviderLifecycleSignal::session_started(
            "binding",
            provider,
            scope.clone(),
            "conversation",
            transcript,
        )
        .unwrap();
        // When
        let actual = start(provider, transcript);
        // Then
        assert_eq!(actual, Ok(ProviderPayloadInterpretation::Signal(expected)));
    }
}
