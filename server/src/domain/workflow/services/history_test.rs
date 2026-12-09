use super::retry_history_chains;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;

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
    let work =
        crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id();
    let other =
        crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id();
    // Given / When / Then
    assert!(same_retry_target(&work, None, &work, None));
    assert!(!same_retry_target(&work, None, &other, None));
    assert!(!same_retry_target(
        &work,
        Some(&test_execution_id("lane-1")),
        &work,
        Some(&test_execution_id("lane-2"))
    ));
    assert!(same_retry_target(
        &work,
        Some(&test_execution_id("lane-1")),
        &work,
        Some(&test_execution_id("lane-1"))
    ));
}
