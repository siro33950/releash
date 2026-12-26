use super::*;

#[test]
fn alias_name_for_profile_returns_releash_for_production() {
    assert_eq!(alias_name_for_profile(BuildProfile::Production), "releash");
}

#[test]
fn alias_name_for_profile_returns_releash_dev_for_development() {
    assert_eq!(
        alias_name_for_profile(BuildProfile::Development),
        "releash-dev"
    );
}
