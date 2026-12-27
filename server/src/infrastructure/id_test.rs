use super::unique_simple_id;

#[test]
fn test_id生成_uuid_v4のsimple形式32桁hexを返す() {
    // Given
    let previous = unique_simple_id();
    // When
    let id = unique_simple_id();
    // Then
    assert_eq!(id.len(), 32);
    assert!(id.chars().all(|char| char.is_ascii_hexdigit()));
    assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
    assert_ne!(id, previous);
}
