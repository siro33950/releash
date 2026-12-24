use parking_lot::Mutex;
use std::collections::HashMap;

use crate::domain::git_host::{
    CachedResult, GitHostError, PrStatus, PrStatusCache, PullRequest, PullRequestCache,
};

/// Repository ごとに、最後に取れた PR の状態を持つ。期限では捨てない。
#[derive(Default)]
pub struct LatestPrStatuses {
    entries: Mutex<HashMap<String, CachedResult<PrStatus>>>,
}

impl PrStatusCache for LatestPrStatuses {
    fn result(&self, repo_path: &str) -> CachedResult<PrStatus> {
        self.entries
            .lock()
            .get(repo_path)
            .cloned()
            .unwrap_or_default()
    }
    fn record(&self, repo_path: &str, result: Result<PrStatus, GitHostError>) {
        self.entries
            .lock()
            .entry(repo_path.into())
            .or_default()
            .record(result);
    }
}

#[derive(Default)]
pub(crate) struct LatestPullRequests {
    entries: Mutex<HashMap<String, CachedResult<PullRequest>>>,
}
impl PullRequestCache for LatestPullRequests {
    fn hold(&self, path: &str) {
        self.entries.lock().entry(path.into()).or_default();
    }
    fn result(&self, path: &str) -> CachedResult<PullRequest> {
        self.entries.lock().get(path).cloned().unwrap_or_default()
    }
    fn record(&self, path: &str, result: Result<PullRequest, GitHostError>) {
        if let Some(entry) = self.entries.lock().get_mut(path) {
            entry.record(result);
        }
    }
    fn forget(&self, path: &str) {
        self.entries.lock().remove(path);
    }
}

#[cfg(test)]
#[path = "cache_test.rs"]
mod cache_tests;
