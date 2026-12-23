use super::*;

#[test]
fn test_開始信号_codexの識別子が有効でも参照なしを拒否する() {
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();

    // When
    let signal = ProviderLifecycleSignal::session_started(
        "binding",
        ProviderKind::Codex,
        scope,
        "conversation",
        None,
    );

    // Then
    assert_eq!(signal, Err(ProviderLifecycleInputError::MissingTranscript));
}

#[test]
fn test_開始信号_codexの参照の有無にかかわらず空の識別子を拒否する() {
    // Given
    let scope = ProviderLifecycleScope::new("session").unwrap();
    for (binding, session, transcript, field) in [
        ("", "conversation", Some("/rollout.jsonl"), "binding_id"),
        (
            "binding",
            " ",
            Some("/rollout.jsonl"),
            "provider_session_id",
        ),
        (" ", "conversation", None, "binding_id"),
        ("binding", "", None, "provider_session_id"),
    ] {
        // When
        let signal = ProviderLifecycleSignal::session_started(
            binding,
            ProviderKind::Codex,
            scope.clone(),
            session,
            transcript,
        );

        // Then
        assert_eq!(signal, Err(ProviderLifecycleInputError::Empty(field)));
    }
}
