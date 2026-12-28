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

#[test]
fn test_活動通知の解釈_claudeの信号の不備を返しcodexでは信号を作らない() {
    // Given
    let activity = |provider| {
        ProviderPayloadInterpretation::activity(
            "binding",
            provider,
            ProviderLifecycleScope::new("session").unwrap(),
            "",
            None,
            AgentSessionActivity::Working,
        )
    };
    // When
    let claude = activity(ProviderKind::Claude);
    let codex = activity(ProviderKind::Codex);
    // Then
    assert_eq!(
        claude,
        Err(ProviderLifecycleInputError::Empty("provider_session_id"))
    );
    assert_eq!(
        codex,
        Ok(ProviderPayloadInterpretation::HookActivityNotUsed)
    );
}
