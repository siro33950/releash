use super::*;

#[test]
fn test_別名_本番と開発のコマンド名を区別する() {
    // Given
    for (profile, expected) in [
        (BuildProfile::Production, "releash"),
        (BuildProfile::Development, "releash-dev"),
    ] {
        // When
        let name = alias_name_for_profile(profile);
        // Then
        assert_eq!(name, expected);
    }
}
