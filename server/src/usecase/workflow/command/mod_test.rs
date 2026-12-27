use super::*;
use crate::domain::workflow::WorkflowError;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test(start_paused = true)]
async fn test_競合再試行_版競合は成功まで繰り返し恒久失敗なら直ちに返す() {
    for (conflicts, message) in [
        (0, "advanced"),
        (1, "advanced"),
        (4, "advanced"),
        (1, "stale workflow head"),
        (5, "stale workflow head"),
    ] {
        // Given
        let attempts = AtomicUsize::new(0);
        let retrying = crate::usecase::test_helpers::retry::test_retrying();
        // When
        let result = retry_control_plane_conflicts(&retrying, "test", || async {
            if attempts.fetch_add(1, Ordering::SeqCst) < conflicts {
                Err(WorkflowError::Conflict(message.into()))
            } else {
                Ok("committed")
            }
        })
        .await;
        // Then
        assert_eq!(result.unwrap(), "committed");
        assert_eq!(attempts.load(Ordering::SeqCst), conflicts + 1);
    }
    // Given
    let attempts = AtomicUsize::new(0);
    let retrying = crate::usecase::test_helpers::retry::test_retrying();
    // When
    let result = retry_control_plane_conflicts(&retrying, "test", || async {
        assert_eq!(attempts.fetch_add(1, Ordering::SeqCst), 0);
        Err::<(), _>(WorkflowError::technical("unavailable"))
    })
    .await;
    // Then
    assert_eq!(result, Err(WorkflowError::technical("unavailable")));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}
