use super::*;
use crate::usecase::repository_dto::FileStatusDto;
use crate::usecase::repository_state::runtime::tests_support::TestRepositoryStateWorkerRuntime;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use crate::test_support::state_subscription::CapturingNotifier;

type OnScanHook = Box<dyn Fn(usize) + Send + Sync>;

struct FakeScanner {
    scans: AtomicUsize,
    value: parking_lot::Mutex<String>,
    fail: AtomicBool,
    prunes: parking_lot::Mutex<Vec<String>>,
    on_scan: parking_lot::Mutex<Option<OnScanHook>>,
}

impl FakeScanner {
    fn new(value: &str) -> Self {
        Self {
            scans: AtomicUsize::new(0),
            value: parking_lot::Mutex::new(value.to_string()),
            fail: AtomicBool::new(false),
            prunes: parking_lot::Mutex::new(Vec::new()),
            on_scan: parking_lot::Mutex::new(None),
        }
    }

    fn block_second_scan(&self) -> (tokio::sync::oneshot::Receiver<()>, std_mpsc::Sender<()>) {
        let (started, pending) = tokio::sync::oneshot::channel();
        let (resume, release) = std_mpsc::channel();
        let barrier = Mutex::new(Some((started, release)));
        self.set_on_scan(move |call| {
            if call == 2 {
                let (started, release) = barrier.lock().take().unwrap();
                started.send(()).unwrap();
                release.recv().unwrap();
            }
        });
        (pending, resume)
    }

    fn set_value(&self, value: &str) {
        *self.value.lock() = value.to_string();
    }

    fn scan_count(&self) -> usize {
        self.scans.load(Ordering::SeqCst)
    }

    fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }

    fn take_prune_calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.prunes.lock())
    }

    fn set_on_scan(&self, f: impl Fn(usize) + Send + Sync + 'static) {
        *self.on_scan.lock() = Some(Box::new(f));
    }
}

#[async_trait::async_trait]

impl RepositoryScanner for FakeScanner {
    async fn scan_async(
        &self,
        repo_path: &str,
    ) -> Result<RepositorySnapshotParts, RepositoryStateError> {
        self.scan(repo_path)
    }

    fn scan(&self, _repo_path: &str) -> Result<RepositorySnapshotParts, RepositoryStateError> {
        let call = self.scans.fetch_add(1, Ordering::SeqCst) + 1;
        let value = self.value.lock().clone();
        if let Some(on_scan) = self.on_scan.lock().as_ref() {
            on_scan(call);
        }
        if self.fail.load(Ordering::SeqCst) {
            return Err(RepositoryStateError::Watcher("scan failed".to_string()));
        }
        Ok(RepositorySnapshotParts {
            status: vec![FileStatusDto {
                path: value,
                index_status: "none".to_string(),
                worktree_status: "modified".to_string(),
                conflict: None,
            }],
            dirty_count: 1,
        })
    }

    fn scan_worktrees(&self, repo_path: &str) -> Result<Vec<Worktree>, RepositoryStateError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(RepositoryStateError::Watcher("scan failed".to_string()));
        }
        Ok(vec![main_worktree(repo_path)])
    }

    fn prune_stale_branch_bases(&self, repo_path: &str) -> Result<(), RepositoryStateError> {
        self.prunes.lock().push(repo_path.to_string());
        Ok(())
    }
}

fn main_worktree(path: &str) -> Worktree {
    Worktree {
        name: "main".to_string(),
        path: path.to_string(),
        branch: "main".to_string(),
        is_main: true,
        is_locked: false,
    }
}

fn test_state(scanner: Arc<dyn RepositoryScanner>, debounce: Duration) -> Arc<WorktreeState> {
    WorktreeState::new(
        "/repo".to_string(),
        true,
        scanner,
        crate::test_support::state_subscription::test_subscriptions(),
        Arc::new(TestRepositoryStateWorkerRuntime),
        crate::test_support::state_subscription::scan_driver(debounce),
    )
}

fn test_state_with_notifier(
    scanner: Arc<dyn RepositoryScanner>,
    subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
) -> Arc<WorktreeState> {
    WorktreeState::new(
        "/repo".to_string(),
        true,
        scanner,
        subscriptions,
        Arc::new(TestRepositoryStateWorkerRuntime),
        crate::test_support::state_subscription::scan_driver(Duration::ZERO),
    )
}

async fn wait_for_version(state: &WorktreeState, version: u64) -> Arc<RepositorySnapshot> {
    crate::test_support::wait_until(
        Duration::from_secs(5),
        &format!("completed snapshot version >= {version}"),
        async || {
            (
                state.snapshot_for_read(),
                state.refreshing.load(Ordering::SeqCst),
            )
        },
        |(snapshot, refreshing)| snapshot.version >= version && !refreshing,
    )
    .await
    .0
}

#[tokio::test(start_paused = true)]
async fn test_変更状態走査_差分と未コミット数に失敗を返し回復で解除する() {
    // Given
    let scanner = Arc::new(FakeScanner::new("first.txt"));
    let state = test_state(scanner.clone(), Duration::ZERO);
    state.invalidate(InvalidateReason::change());
    wait_for_version(&state, 1).await;
    // When
    scanner.set_fail(true);
    let result = state
        .scan_once(scanner.clone(), &TestRepositoryStateWorkerRuntime)
        .await;
    state.finish_scan(Some(result), InvalidateReason::change());
    // Then
    assert!(state.read_snapshot().is_err());
    let dirty = state.dirty_count();
    assert_eq!(dirty.value, Some(1));
    assert!(dirty.error.is_some());
    // When
    scanner.set_fail(false);
    let result = state
        .scan_once(scanner, &TestRepositoryStateWorkerRuntime)
        .await;
    state.finish_scan(Some(result), InvalidateReason::change());
    // Then
    assert!(state.read_snapshot().is_ok());
    assert_eq!(state.dirty_count(), Fetched::ready(1));
}

#[tokio::test(start_paused = true)]
async fn loading_snapshot_becomes_ready_after_scan() {
    let scanner = Arc::new(FakeScanner::new("file.txt"));
    let state = test_state(scanner.clone(), Duration::ZERO);

    let initial = state.snapshot_for_read();
    assert_eq!(initial.version, 0);

    state.invalidate(InvalidateReason::change());
    let ready = wait_for_version(&state, 1).await;

    assert_eq!(ready.version, 1);
    assert_eq!(scanner.take_prune_calls(), vec!["/repo".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn test_走査通知_更新中は前の版を保ち完了時にだけ新しい版を通知する() {
    // Given
    let scanner = Arc::new(FakeScanner::new("first.txt"));
    let subscriptions = crate::test_support::state_subscription::test_subscriptions();
    let notifier = Arc::new(CapturingNotifier::repositories(&subscriptions));
    let state = test_state_with_notifier(scanner.clone(), subscriptions);
    state.invalidate(InvalidateReason::change());
    let first = wait_for_version(&state, 1).await;
    assert_eq!(first.status[0].path, "first.txt");
    assert_eq!(notifier.take().len(), 1);
    let (pending, resume) = scanner.block_second_scan();
    scanner.set_value("second.txt");

    // When
    state.invalidate(InvalidateReason::change());
    pending.await.unwrap();
    // Then
    let snapshot = state.snapshot_for_read();
    assert_eq!(snapshot.version, 1);
    assert!(Arc::ptr_eq(&snapshot, &first));
    assert!(notifier.take().is_empty());

    // When
    resume.send(()).unwrap();
    let snapshot = wait_for_version(&state, 2).await;

    // Then
    assert_eq!(snapshot.version, 2);
    assert_eq!(snapshot.status[0].path, "second.txt");
    let notifications = notifier.take();
    assert_eq!(notifications.len(), 1);
    state.shutdown();
}

#[tokio::test(start_paused = true)]
async fn debounce_groups_multiple_invalidations_into_one_scan() {
    let scanner = Arc::new(FakeScanner::new("file.txt"));
    let state = test_state(scanner.clone(), Duration::from_millis(40));

    state.invalidate(InvalidateReason::change());
    state.invalidate(InvalidateReason::change());
    state.invalidate(InvalidateReason::change());
    wait_for_version(&state, 1).await;

    assert_eq!(scanner.scan_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn test_走査のやり直し_古い結果を保存しない() {
    // Given
    let scanner = Arc::new(FakeScanner::new("old.txt"));
    let state = test_state(scanner.clone(), Duration::ZERO);

    state.invalidate(InvalidateReason::change());
    wait_for_version(&state, 1).await;

    let (pending, resume) = scanner.block_second_scan();
    // When
    state.invalidate(InvalidateReason::change());
    pending.await.unwrap();
    scanner.set_value("new.txt");
    state.invalidate(InvalidateReason::change());

    resume.send(()).unwrap();
    let latest = wait_for_version(&state, 2).await;
    // Then
    assert_eq!(latest.status[0].path, "new.txt");
    assert!(scanner.scan_count() >= 3);
}

#[tokio::test(start_paused = true)]
async fn test_走査失敗_整理も保存もしない() {
    // Given
    let scanner = Arc::new(FakeScanner::new("file.txt"));
    scanner.set_fail(true);
    let state = test_state(scanner.clone(), Duration::ZERO);

    // When
    state.invalidate(InvalidateReason::change());
    let (snapshot, _) = crate::test_support::wait_until(
        Duration::from_secs(5),
        "initial scan failure",
        async || (state.snapshot_for_read(), state.scan_failure.read().clone()),
        |(_, failure)| failure.is_some(),
    )
    .await;
    // Then
    assert_eq!(snapshot.version, 0);
    assert!(scanner.take_prune_calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_worktreeの並び_読み直しに失敗しても最後に読めた並びを残す() {
    // Given
    let scanner = Arc::new(FakeScanner::new("file.txt"));
    let state = test_state(scanner.clone(), Duration::ZERO);
    state.invalidate(InvalidateReason::change());
    wait_for_version(&state, 1).await;
    assert_eq!(
        state.worktrees(),
        Fetched::ready(vec![main_worktree("/repo")])
    );

    // When
    scanner.set_fail(true);
    state.invalidate(InvalidateReason::refs());
    let worktrees = crate::test_support::wait_until(
        Duration::from_secs(5),
        "worktree list refresh failed",
        async || state.worktrees(),
        |result| result.error.is_some(),
    )
    .await;
    // Then
    assert_eq!(worktrees.value, Some(vec![main_worktree("/repo")]));
    assert!(worktrees.error.is_some());
    assert_eq!(scanner.scan_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn test_worktreeの並び_repositoryのrootでなければ読まない() {
    // Given
    let scanner = Arc::new(FakeScanner::new("file.txt"));
    let state = WorktreeState::new(
        "/repo-worktrees/feature".to_string(),
        false,
        scanner.clone(),
        crate::test_support::state_subscription::test_subscriptions(),
        Arc::new(TestRepositoryStateWorkerRuntime),
        crate::test_support::state_subscription::scan_driver(Duration::ZERO),
    );

    // When
    state.invalidate(InvalidateReason::change());
    wait_for_version(&state, 1).await;

    // Then
    assert_eq!(state.worktrees(), Fetched::default());
    assert!(scanner.take_prune_calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_repository走査_駆動への送信失敗は読み込みを終えて性質と対象を公開する() {
    // Given
    let (workers, requests) = tokio::sync::mpsc::unbounded_channel();
    drop(requests);
    // When
    let state = WorktreeState::new(
        "/repo-unavailable".into(),
        true,
        Arc::new(FakeScanner::new("file")),
        crate::test_support::state_subscription::test_subscriptions(),
        Arc::new(TestRepositoryStateWorkerRuntime),
        workers,
    );
    // Then
    let failure = state.scan_failure.read().clone().unwrap();
    assert_eq!(
        failure.kind,
        crate::usecase::failure::Failure::Technical(
            crate::domain::failure::TechnicalFailureNature::Other
        )
    );
    assert!(failure.message.contains("/repo-unavailable"));
    assert!(state.read_snapshot().is_err());
}

#[tokio::test(start_paused = true)]
pub async fn test_snapshot公開_失効世代はversionと前回情報を変更しない() {
    // Given
    let scanner = Arc::new(FakeScanner::new("scan-0"));
    let state = test_state(scanner.clone(), Duration::ZERO);
    let generation = state.requested_generation();
    let previous = state
        .commit_snapshot(scanner.scan("/repo").unwrap(), generation)
        .unwrap();
    scanner.set_value("scan-1");
    let obsolete = scanner.scan("/repo").unwrap();
    // When
    let _scan = state.test_lock_scan().await;
    state.invalidate(crate::usecase::repository_state::worker::InvalidateReason::change());
    let result = state.commit_snapshot(obsolete, generation);
    // Then
    assert!(result.is_none());
    assert!(Arc::ptr_eq(&previous, &state.snapshot_for_read()));
    scanner.set_value("scan-2");
    let current = state
        .commit_snapshot(scanner.scan("/repo").unwrap(), state.requested_generation())
        .unwrap();
    assert_eq!(current.version, previous.version + 1);
    assert_eq!(current.status[0].path, "scan-2");
}
