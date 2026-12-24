use super::*;
#[test]
fn test_pr状態の保持_最後に取れた値をrepositoryごとに返す() {
    // Given
    let statuses = LatestPrStatuses::default();
    let status = PrStatus::default();
    // When
    statuses.record("/repo", Ok(status.clone()));
    // Then
    assert_eq!(statuses.result("/repo").value, Some(status));
    assert!(statuses.result("/other").value.is_none());
}

#[test]
fn test_git情報の保持_lock保持中のpanic後も読み書きできる() {
    // Given
    let prs = LatestPrStatuses::default();
    // When
    let pr_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = prs.entries.lock();
        panic!("interrupted writer");
    }));
    prs.record("/repo", Ok(PrStatus::default()));
    let pr_result = prs.result("/repo");
    // Then
    assert!(pr_panic.is_err());
    assert_eq!(pr_result.value, Some(PrStatus::default()));
}

#[test]
fn test_pr内容保持_失敗しても最後の内容を残す() {
    use crate::domain::git_host::{
        Checks, PrConversation, PrInfo, PrState, PullRequest, PullRequestCache,
    };
    // Given
    let cache = LatestPullRequests::default();
    cache.hold("/repo");
    let pr = PullRequest {
        info: PrInfo {
            number: 1,
            url: "url".into(),
            state: PrState::Open,
            draft: false,
        },
        title: "title".into(),
        body: "".into(),
        checks: Checks::default(),
        conversation: PrConversation::default(),
    };
    cache.record("/repo", Ok(pr.clone()));
    // When
    cache.record("/repo", Err(GitHostError::External("offline".into())));
    // Then
    assert_eq!(cache.result("/repo").value, Some(pr.clone()));
    assert!(cache.result("/repo").error.is_some());
    assert_eq!(cache.result("/other"), CachedResult::default());
    cache.record("/repo", Ok(pr));
    assert!(cache.result("/repo").error.is_none());
    // When
    cache.forget("/repo");
    // Then
    assert_eq!(cache.result("/repo"), CachedResult::default());
}

#[test]
fn test_pr内容保持_解放したpathの内容と失敗だけを捨てる() {
    // Given
    let cache = LatestPullRequests::default();
    cache.hold("/worktree");
    cache.hold("/other");
    let error = GitHostError::External("offline".into());
    cache.record("/worktree", Err(error.clone()));
    cache.record("/other", Err(error.clone()));
    // When
    cache.forget("/worktree");
    cache.forget("/missing");
    // Then
    assert_eq!(cache.result("/worktree"), CachedResult::default());
    assert_eq!(cache.result("/other").error, Some(error));
}

#[test]
fn test_pr内容保持_保持前と解放後の取得結果を捨てる() {
    // Given
    let cache = LatestPullRequests::default();
    let error = GitHostError::External("offline".into());
    // When
    cache.record("/repo", Err(error.clone()));
    // Then
    assert_eq!(cache.result("/repo"), CachedResult::default());
    // When
    cache.hold("/repo");
    cache.record("/repo", Err(error.clone()));
    cache.hold("/repo");
    // Then
    assert_eq!(cache.result("/repo").error, Some(error.clone()));
    // When
    cache.forget("/repo");
    cache.record("/repo", Err(error));
    // Then
    assert_eq!(cache.result("/repo"), CachedResult::default());
}
