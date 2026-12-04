use super::retry_history_chains;

#[test]
fn test_過去の試行を置き換え順に最新の実行へまとめる() {
    // Given
    let attempts = [
        ("old", None),
        ("second", Some("old")),
        ("current", Some("second")),
        ("unrelated", None),
    ];
    // When
    let chains = retry_history_chains(attempts);
    // Then
    assert_eq!(
        chains,
        vec![(
            "current".to_owned(),
            vec!["old".to_owned(), "second".to_owned()]
        )]
    );
}

#[test]
fn same_retry_target_requires_matching_name_and_parent_scope() {
    use crate::domain::workflow::services::history::same_retry_target;
    // Given / When / Then
    assert!(same_retry_target("work", None, "work", None));
    assert!(!same_retry_target("work", None, "other", None));
    assert!(!same_retry_target(
        "work",
        Some("lane-1"),
        "work",
        Some("lane-2")
    ));
    assert!(same_retry_target(
        "work",
        Some("lane-1"),
        "work",
        Some("lane-1")
    ));
}
