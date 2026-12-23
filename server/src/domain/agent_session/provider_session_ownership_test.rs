use super::*;

#[test]
fn test_会話の所有_最初の要求だけを記録し同じ所有者の再要求を受け付け別の要求を拒否する() {
    // Given
    let mut ownership = ProviderSessionOwnership::new(ProviderKind::Codex, "conversation").unwrap();

    // When
    let first = ownership.claim("session");
    let repeated = ownership.claim("session");
    let other = ownership.claim("other");

    // Then
    assert_eq!(first, Ok(ProviderSessionOwnershipClaimOutcome::Claimed));
    assert_eq!(
        repeated,
        Ok(ProviderSessionOwnershipClaimOutcome::AlreadyClaimed)
    );
    assert_eq!(
        other,
        Err(ProviderSessionAlreadyOwned {
            agent_session_id: "session".into()
        })
    );
    assert_eq!(ownership.agent_session_id(), Some("session"));
    assert_eq!(
        ownership.take_uncommitted_events(),
        vec![ProviderSessionOwnershipEvent::Claimed {
            provider: ProviderKind::Codex,
            provider_session_id: "conversation".into(),
            agent_session_id: "session".into(),
        }]
    );
}
