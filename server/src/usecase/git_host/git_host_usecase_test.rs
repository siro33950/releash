use crate::usecase::git_host::test_helpers::{sample_issue, sample_pr_status, FakePrCache};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::domain::git_host::{IssueCriteria, IssueInfo, PrStatus};

struct FakeProvider {
    pr_status: Result<PrStatus, GitHostError>,
    issues: Vec<IssueInfo>,
    pr_fetch_count: AtomicUsize,
    issue_fetch_count: AtomicUsize,
    criteria: parking_lot::Mutex<Option<IssueCriteria>>,
}

impl FakeProvider {
    fn new(pr_status: PrStatus, issues: Vec<IssueInfo>) -> Self {
        Self {
            pr_status: Ok(pr_status),
            issues,
            pr_fetch_count: AtomicUsize::new(0),
            issue_fetch_count: AtomicUsize::new(0),
            criteria: Default::default(),
        }
    }

    fn empty() -> Self {
        Self::new(PrStatus::default(), Vec::new())
    }

    fn pr_fetch_count(&self) -> usize {
        self.pr_fetch_count.load(Ordering::SeqCst)
    }

    fn issue_fetch_count(&self) -> usize {
        self.issue_fetch_count.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]

impl GitHostProvider for FakeProvider {
    async fn fetch_pull_request(
        &self,
        _: &str,
        _: u64,
    ) -> Result<crate::domain::git_host::PullRequest, crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn create_pull_request(
        &self,
        _: &str,
        _: &str,
        _: &crate::domain::git_host::NewPullRequest,
    ) -> Result<(), crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn post_pull_request_comment(
        &self,
        _: &str,
        _: u64,
        _: &crate::domain::git_host::PrCommentText,
    ) -> Result<(), crate::domain::git_host::GitHostError> {
        panic!("unused")
    }
    async fn fetch_check_log(
        &self,
        _: &str,
        _: crate::domain::git_host::ActionsJobId,
    ) -> Result<String, crate::domain::git_host::GitHostError> {
        panic!("unused")
    }

    async fn fetch_pr_status(&self, _repo_path: &str) -> Result<PrStatus, GitHostError> {
        self.pr_fetch_count.fetch_add(1, Ordering::SeqCst);
        self.pr_status.clone()
    }

    async fn list_open_issues(
        &self,
        _: &str,
        criteria: &IssueCriteria,
        count: NonZeroUsize,
    ) -> Result<IssuePage, GitHostError> {
        self.issue_fetch_count.fetch_add(1, Ordering::SeqCst);
        *self.criteria.lock() = Some(criteria.clone());
        Ok(IssuePage {
            next_cursor: None,
            issues: self.issues.iter().take(count.get()).cloned().collect(),
            has_more: self.issues.len() > count.get(),
        })
    }
    async fn fetch_issue(&self, _: &str, number: u64) -> Result<Option<IssueInfo>, GitHostError> {
        self.issue_fetch_count.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .issues
            .iter()
            .find(|issue| issue.number == number)
            .cloned())
    }
    async fn fetch_issue_options(&self, _: &str) -> Result<IssueOptions, GitHostError> {
        Ok(IssueOptions::new(vec!["bug".into()], vec![]))
    }
}

fn request(search: &str) -> IssueListRequest {
    IssueListRequest {
        cursor: None,
        repo_path: "/repo".into(),
        count: NonZeroUsize::MIN,
        filter: IssueFilter {
            search: crate::domain::search_term::SearchTerm::new(search),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn test_pr読取_取得失敗を前の成功と区別し回復時に解除する() {
    // Given
    struct Provider(parking_lot::RwLock<bool>);
    #[async_trait::async_trait]
    impl GitHostProvider for Provider {
        async fn fetch_pull_request(
            &self,
            _: &str,
            _: u64,
        ) -> Result<crate::domain::git_host::PullRequest, crate::domain::git_host::GitHostError>
        {
            panic!("unused")
        }
        async fn create_pull_request(
            &self,
            _: &str,
            _: &str,
            _: &crate::domain::git_host::NewPullRequest,
        ) -> Result<(), crate::domain::git_host::GitHostError> {
            panic!("unused")
        }
        async fn post_pull_request_comment(
            &self,
            _: &str,
            _: u64,
            _: &crate::domain::git_host::PrCommentText,
        ) -> Result<(), crate::domain::git_host::GitHostError> {
            panic!("unused")
        }
        async fn fetch_check_log(
            &self,
            _: &str,
            _: crate::domain::git_host::ActionsJobId,
        ) -> Result<String, crate::domain::git_host::GitHostError> {
            panic!("unused")
        }

        async fn fetch_pr_status(&self, _: &str) -> Result<PrStatus, GitHostError> {
            if *self.0.read() {
                Err(GitHostError::External("denied".into()))
            } else {
                Ok(PrStatus::default())
            }
        }
        async fn list_open_issues(
            &self,
            _: &str,
            _: &IssueCriteria,
            _: std::num::NonZeroUsize,
        ) -> Result<IssuePage, GitHostError> {
            panic!("unused")
        }
        async fn fetch_issue(&self, _: &str, _: u64) -> Result<Option<IssueInfo>, GitHostError> {
            panic!("unused")
        }
        async fn fetch_issue_options(&self, _: &str) -> Result<IssueOptions, GitHostError> {
            panic!("unused")
        }
    }
    let provider = Arc::new(Provider(parking_lot::RwLock::new(false)));
    let usecase = GitHostUsecase::new(provider.clone(), Arc::new(FakePrCache::default()));
    // When
    usecase.refresh_pr_status("/repo").await.unwrap();
    let initial = usecase.pr_status_result("/repo");
    *provider.0.write() = true;
    let failure = usecase.refresh_pr_status("/repo").await;
    let failed = usecase.pr_status_result("/repo");
    *provider.0.write() = false;
    usecase.refresh_pr_status("/repo").await.unwrap();
    let recovered = usecase.pr_status_result("/repo");
    // Then
    assert_eq!(initial.value, Some(PrStatus::default()));
    assert!(initial.error.is_none());
    assert!(failure.is_err());
    assert_eq!(failed.value, initial.value);
    assert_eq!(
        failed.error.unwrap().kind,
        crate::domain::failure::Failure::Technical(
            crate::domain::failure::TechnicalFailureNature::Other
        )
    );
    assert_eq!(recovered.value, initial.value);
    assert!(recovered.error.is_none());
}

#[tokio::test]
async fn test_issue購読_一覧と番号と範囲外を分けて取得し解放する() {
    // Given
    let provider = Arc::new(FakeProvider::new(
        PrStatus::default(),
        vec![sample_issue(2), sample_issue(1)],
    ));
    let uc = GitHostUsecase::new(provider.clone(), Arc::new(FakePrCache::default()));
    let mut list = request("fix");
    list.filter.labels = vec!["bug".into(), "ui".into()];
    list.filter.milestone = Some("v1".into());
    let numbered = request("#1");
    let overflow = request("18446744073709551616");
    // When
    for key in [&list, &numbered, &overflow] {
        uc.acquire_issues(key);
        uc.refresh_issues(key).await;
    }
    uc.acquire_issue_options("/repo");
    uc.refresh_issue_options("/repo").await;
    // Then
    assert_eq!(
        uc.issues(&list),
        Some(Fetched::ready(IssuePage {
            next_cursor: None,
            issues: vec![sample_issue(2)],
            has_more: true
        }))
    );
    assert_eq!(
        uc.issues(&numbered),
        Some(Fetched::ready(IssuePage {
            next_cursor: None,
            issues: vec![sample_issue(1)],
            has_more: false
        }))
    );
    assert_eq!(
        uc.issues(&overflow),
        Some(Fetched::ready(IssuePage::default()))
    );
    assert_eq!(
        uc.issue_options("/repo"),
        Some(Fetched::ready(IssueOptions::new(
            vec!["bug".into()],
            vec![]
        )))
    );
    assert_eq!(
        *provider.criteria.lock(),
        Some(IssueCriteria {
            cursor: None,
            title: list.filter.search.clone(),
            labels: list.filter.labels.clone(),
            milestone: list.filter.milestone.clone(),
        })
    );
    assert_eq!(provider.issue_fetch_count(), 2);
    uc.release_issues(&list);
    uc.release_issue_options("/repo");
    assert!(uc.issues(&list).is_none());
    assert!(uc.issues(&numbered).is_some());
    assert!(uc.issue_options("/repo").is_none());
}

#[tokio::test]
async fn forced_refresh_updates_caches_even_when_previous_values_are_fresh() {
    let fetched_pr = sample_pr_status();
    let fetched_issues = vec![sample_issue(2)];
    let provider = Arc::new(FakeProvider::new(
        fetched_pr.clone(),
        fetched_issues.clone(),
    ));
    let pr_cache = Arc::new(FakePrCache::with_lookup(Some(PrStatus::default())));
    let uc = GitHostUsecase::new(provider.clone(), pr_cache.clone());
    let request = request("");
    uc.acquire_issues(&request);
    uc.refresh_issues(&request).await;
    assert_eq!(uc.refresh_pr_status("/repo").await, Ok(()));
    assert_eq!(
        uc.issues(&request).unwrap().value.unwrap().issues,
        fetched_issues
    );
    assert_eq!(pr_cache.stored_values(), vec![fetched_pr]);
    assert_eq!(provider.pr_fetch_count(), 1);
    assert_eq!(provider.issue_fetch_count(), 1);
}

#[tokio::test]
async fn forced_pr_refresh_failure_keeps_the_previous_cache() {
    // Given
    let previous = sample_pr_status();
    let provider = Arc::new(FakeProvider {
        pr_status: Err(GitHostError::External("offline".into())),
        ..FakeProvider::empty()
    });
    let pr_cache = Arc::new(FakePrCache::with_lookup(Some(previous.clone())));
    let uc = GitHostUsecase::new(provider, pr_cache.clone());
    // When
    let result = uc.refresh_pr_status("/repo").await;
    // Then
    assert_eq!(result, Err(GitHostError::External("offline".into())));
    assert!(pr_cache.stored_values().is_empty());
    assert_eq!(uc.pr_status_result("/repo").value, Some(previous));
}

#[tokio::test]
async fn provider_absent_fetches_empty_values() {
    let provider = Arc::new(FakeProvider::empty());
    let pr_cache = Arc::new(FakePrCache::default());
    let uc = GitHostUsecase::new(provider, pr_cache.clone());

    assert_eq!(uc.refresh_pr_status("/repo").await, Ok(()));
    assert_eq!(pr_cache.stored_values(), vec![PrStatus::default()]);
    let request = request("");
    uc.acquire_issues(&request);
    uc.refresh_issues(&request).await;
    assert!(uc
        .issues(&request)
        .unwrap()
        .value
        .unwrap()
        .issues
        .is_empty());
}

#[tokio::test]
async fn test_pr状態の読み取り_最後に取れた値を返し取りに行かない() {
    // Given
    let known = sample_pr_status();
    let provider = Arc::new(FakeProvider::new(PrStatus::default(), Vec::new()));
    let uc = GitHostUsecase::new(
        provider.clone(),
        Arc::new(FakePrCache::with_lookup(Some(known.clone()))),
    );
    // When
    let result = uc.pr_status_result("/repo");
    // Then
    assert_eq!(result.value, Some(known));
    assert_eq!(provider.pr_fetch_count(), 0);
}
#[tokio::test]
async fn test_pr状態の読み取り_未取得なら取りに行かず未設定を返す() {
    // Given
    let provider = Arc::new(FakeProvider::empty());
    let uc = GitHostUsecase::new(provider.clone(), Arc::new(FakePrCache::default()));
    // When
    let result = uc.pr_status_result("/repo");
    // Then
    assert_eq!(result.value, None);
    assert_eq!(provider.pr_fetch_count(), 0);
}

#[tokio::test]
async fn test_pr状態の取り直し_変わったときだけ保持してworkspacesの購読へ知らせる() {
    use crate::usecase::state_subscription::StateChangeSource;
    // Given
    let fetched = sample_pr_status();
    let provider = Arc::new(FakeProvider::new(fetched.clone(), Vec::new()));
    for (known, changed) in [(None, true), (Some(fetched.clone()), false)] {
        let pr_cache = Arc::new(FakePrCache::with_lookup(known));
        let publisher = crate::test_support::state_subscription::test_subscriptions();
        let mut changes = crate::test_support::state_subscription::changes(&publisher);
        let uc =
            GitHostUsecase::new(provider.clone(), pr_cache.clone()).with_state_publisher(publisher);
        // When
        uc.refresh_pr_status("/repo").await.unwrap();
        // Then
        assert_eq!(pr_cache.stored_values().len(), usize::from(changed));
        assert_eq!(
            crate::test_support::state_subscription::take_changes(&mut changes),
            if changed {
                vec![StateChangeSource::WorkspaceList]
            } else {
                Vec::new()
            }
        );
    }
}

#[tokio::test]
async fn test_pr状態の取り直し_同じ失敗なら記録も通知もしない() {
    // Given
    let error = GitHostError::External("offline".into());
    let provider = Arc::new(FakeProvider {
        pr_status: Err(error.clone()),
        ..FakeProvider::empty()
    });
    let cache = Arc::new(FakePrCache::default());
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let uc = GitHostUsecase::new(provider, cache.clone()).with_state_publisher(publisher);
    uc.refresh_pr_status("/repo").await.unwrap_err();
    crate::test_support::state_subscription::take_changes(&mut changes);
    // When
    let result = uc.refresh_pr_status("/repo").await;
    // Then
    assert_eq!(result, Err(error));
    assert_eq!(cache.records.load(Ordering::SeqCst), 1);
    assert!(crate::test_support::state_subscription::take_changes(&mut changes).is_empty());
}

#[tokio::test]
async fn test_pr状態の取り直し_違う失敗なら記録して通知する() {
    // Given
    let error = GitHostError::External("offline".into());
    let provider = Arc::new(FakeProvider {
        pr_status: Err(error.clone()),
        ..FakeProvider::empty()
    });
    let cache = Arc::new(FakePrCache::default());
    cache.record("/repo", Err(GitHostError::External("denied".into())));
    let publisher = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = crate::test_support::state_subscription::changes(&publisher);
    let uc = GitHostUsecase::new(provider, cache.clone()).with_state_publisher(publisher);
    // When
    let result = uc.refresh_pr_status("/repo").await;
    // Then
    assert_eq!(result, Err(error));
    assert_eq!(cache.records.load(Ordering::SeqCst), 2);
    assert_eq!(
        crate::test_support::state_subscription::take_changes(&mut changes),
        vec![crate::usecase::state_subscription::StateChangeSource::WorkspaceList]
    );
}
