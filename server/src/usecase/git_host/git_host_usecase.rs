use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::domain::git_host::{
    GitHostError, GitHostProvider, IssueFilter, IssueLookup, IssueOptions, IssuePage, PrStatus,
    PrStatusCache,
};
use crate::usecase::fetched::{Fetched, FetchedResults};

/// 購読する Issue の一覧の範囲。Repository と、絞り込みと、開始位置と件数で決まる。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IssueListRequest {
    pub repo_path: String,
    pub filter: IssueFilter,
    pub cursor: Option<String>,
    pub count: NonZeroUsize,
}

#[derive(Clone)]
pub struct GitHostUsecase {
    state_publisher: Option<crate::usecase::state_subscription::StateSubscriptionUsecase>,
    provider: Arc<dyn GitHostProvider>,
    pr_cache: Arc<dyn PrStatusCache>,
    issue_results: Arc<FetchedResults<IssueListRequest, IssuePage, GitHostError>>,
    issue_options_results: Arc<FetchedResults<String, IssueOptions, GitHostError>>,
}

impl GitHostUsecase {
    pub fn with_state_publisher(
        mut self,
        publisher: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> Self {
        self.state_publisher = Some(publisher);
        self
    }

    pub fn new(provider: Arc<dyn GitHostProvider>, pr_cache: Arc<dyn PrStatusCache>) -> Self {
        Self {
            state_publisher: None,
            provider,
            pr_cache,
            issue_results: Default::default(),
            issue_options_results: Default::default(),
        }
    }

    pub(crate) fn pr_status_result(
        &self,
        path: &str,
    ) -> crate::usecase::fetched::Fetched<PrStatus> {
        let result = self.pr_cache.result(path);
        fetched(result.value, result.error)
    }

    /// Repository の PR の一覧の、最後に取れた値と、直近の取得の失敗。
    pub(crate) fn pr_status(
        &self,
        repo_path: &str,
    ) -> crate::domain::git_host::CachedResult<PrStatus> {
        self.pr_cache.result(repo_path)
    }

    /// PR の状態を取りに行って保持する。変わったときは Workspaces の購読へ知らせる。
    pub async fn refresh_pr_status(&self, repo_path: &str) -> Result<(), GitHostError> {
        let result = self.provider.fetch_pr_status(repo_path).await;
        let previous = self.pr_cache.result(repo_path);
        let unchanged = match &result {
            Ok(value) => previous.error.is_none() && previous.value.as_ref() == Some(value),
            Err(error) => previous.error.as_ref() == Some(error),
        };
        if unchanged {
            return result.map(|_| ());
        }
        self.pr_cache.record(repo_path, result.clone());
        if let Some(publisher) = &self.state_publisher {
            publisher.notify(crate::usecase::state_subscription::StateChangeSource::WorkspaceList);
        }
        result.map(|_| ())
    }

    /// Issue の一覧の購読が始まる範囲の、一覧を持ち始める。
    pub(crate) fn acquire_issues(&self, request: &IssueListRequest) {
        self.issue_results.acquire(request.clone());
    }

    /// その範囲の Issue の一覧を GitHub から取り直して持つ。
    /// GitHub から取れなかった失敗は、持っている値に記録し、戻り値では返さない。
    pub(crate) async fn refresh_issues(&self, request: &IssueListRequest) {
        self.issue_results
            .refresh(request, async {
                match request.filter.lookup() {
                    IssueLookup::List(mut criteria) => {
                        criteria.cursor.clone_from(&request.cursor);
                        self.provider
                            .list_open_issues(&request.repo_path, &criteria, request.count)
                            .await
                    }
                    IssueLookup::Number(number) => self
                        .provider
                        .fetch_issue(&request.repo_path, number)
                        .await
                        .map(|issue| request.filter.numbered_page(issue)),
                    IssueLookup::Nothing => Ok(IssuePage::default()),
                }
            })
            .await;
    }

    /// その範囲の Issue の一覧を、持っている値から読む。GitHub には取りに行かない。
    /// 持ち始めていない範囲は `None` である。
    pub(crate) fn issues(&self, request: &IssueListRequest) -> Option<Fetched<IssuePage>> {
        self.issue_results
            .get(request)
            .map(|result| fetched(result.value, result.error))
    }

    /// Issue の一覧の購読が無くなった範囲の、持っている一覧を捨てる。
    pub(crate) fn release_issues(&self, request: &IssueListRequest) {
        self.issue_results.release(request);
    }

    /// Issue の絞り込みの選択肢の購読が始まる Repository の、選択肢を持ち始める。
    pub(crate) fn acquire_issue_options(&self, repo_path: &str) {
        self.issue_options_results.acquire(repo_path.to_owned());
    }

    /// Repository の Issue の絞り込みの選択肢を GitHub から取り直して持つ。
    /// GitHub から取れなかった失敗は、持っている値に記録し、戻り値では返さない。
    pub(crate) async fn refresh_issue_options(&self, repo_path: &str) {
        self.issue_options_results
            .refresh(
                &repo_path.to_owned(),
                self.provider.fetch_issue_options(repo_path),
            )
            .await;
    }

    /// Repository の Issue の絞り込みの選択肢を、持っている値から読む。GitHub には取りに行かない。
    /// 持ち始めていない Repository は `None` である。
    pub(crate) fn issue_options(&self, repo_path: &str) -> Option<Fetched<IssueOptions>> {
        self.issue_options_results
            .get(&repo_path.to_owned())
            .map(|result| fetched(result.value, result.error))
    }

    /// Issue の絞り込みの選択肢の購読が無くなった Repository の、持っている選択肢を捨てる。
    pub(crate) fn release_issue_options(&self, repo_path: &str) {
        self.issue_options_results.release(&repo_path.to_owned());
    }
}

/// 最後に取れた値と直近の取得の失敗を、購読で届ける形にする。
fn fetched<T>(value: Option<T>, error: Option<GitHostError>) -> Fetched<T> {
    Fetched {
        value,
        error: error
            .as_ref()
            .map(crate::domain::failure::WorkFailure::from_error),
    }
}

#[cfg(test)]
#[path = "git_host_usecase_test.rs"]
mod git_host_usecase_tests;
