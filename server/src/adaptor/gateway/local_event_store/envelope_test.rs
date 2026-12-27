pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_未知の型と版_元のバイト列を保持する() {
        // Given
        let registry = EventCodecRegistry::new();
        let payload = encode_canonical(&CborValue::Map(vec![])).unwrap();
        // When / Then
        assert_eq!(
            registry.decode("future.event", 1, &payload).unwrap(),
            DecodedStoredEvent::Unknown
        );
        assert_eq!(
            registry
                .decode("application.lifecycle", 999, &payload)
                .unwrap(),
            DecodedStoredEvent::Unknown
        );
        assert_eq!(
            registry
                .decode("provider.lifecycle", 999, &payload)
                .unwrap(),
            DecodedStoredEvent::Unknown
        );
    }
}
