use super::*;
use crate::domain::failure::TechnicalFailureNature;
use crate::domain::workflow::entities::workflow_execution::LeafKind;
use crate::usecase::failure::{BusinessFailure, Failure};
use std::sync::Mutex;

async fn retry_failed_nodes(
    gateway: &FakeStartup,
    failed: Vec<FailedNodeStart>,
) -> Result<(), FailedStartupRetry> {
    super::retry_failed_nodes(
        gateway,
        failed,
        &crate::usecase::test_helpers::retry::test_retrying(),
    )
    .await
}

fn failed(id: &str) -> FailedNodeStart {
    FailedNodeStart {
        id: NodeExecutionId::new(id.into()).unwrap(),
        kind: Failure::Business(BusinessFailure::VersionConflict),
    }
}

struct FakeStartup {
    origin: tokio::time::Instant,
    failures_left: Mutex<usize>,
    starts: Mutex<Vec<Vec<String>>>,
    restarts: Mutex<Vec<String>>,
    waits: Mutex<Vec<std::time::Duration>>,
    restart_error: Mutex<Option<WorkflowError>>,
    start_error: Mutex<Option<WorkflowError>>,
    cancelled: bool,
    wait_cancelled: bool,
    pending_restart: bool,
    pending_start: Option<fn() -> tokio::time::Sleep>,
}

impl FakeStartup {
    fn new(failures: usize) -> Self {
        Self {
            origin: tokio::time::Instant::now(),
            failures_left: Mutex::new(failures),
            starts: Mutex::new(Vec::new()),
            restarts: Mutex::new(Vec::new()),
            waits: Mutex::new(Vec::new()),
            restart_error: Mutex::new(None),
            start_error: Mutex::new(None),
            cancelled: false,
            wait_cancelled: false,
            pending_restart: false,
            pending_start: None,
        }
    }
}

fn leaf(id: &str, kind: LeafKind) -> NodeStart {
    crate::domain::workflow::entities::workflow_execution::test_helpers::startup_leaf(
        NodeExecutionId::new(id.into()).unwrap(),
        kind,
    )
}

#[async_trait::async_trait]
impl StartupAttempts for FakeStartup {
    async fn start(&self, starts: Vec<NodeStart>) -> Result<Vec<FailedNodeStart>, WorkflowError> {
        if self.pending_start.is_some()
            && starts[0]
                .node_execution_id()
                .as_str()
                .starts_with("blocked")
        {
            return std::future::pending().await;
        }
        if let Some(error) = self.start_error.lock().unwrap().take() {
            return Err(error);
        }
        let ids: Vec<_> = starts
            .iter()
            .map(|start| start.node_execution_id().to_string())
            .collect();
        self.starts.lock().unwrap().push(ids.clone());
        let mut remaining = self.failures_left.lock().unwrap();
        if *remaining == 0 {
            return Ok(Vec::new());
        }
        *remaining -= 1;
        Ok(vec![FailedNodeStart {
            id: NodeExecutionId::new(ids[0].clone()).unwrap(),
            kind: Failure::Business(BusinessFailure::VersionConflict),
        }])
    }

    async fn restart(
        &self,
        id: &NodeExecutionId,
        action: AttemptProgress,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        self.restarts.lock().unwrap().push(id.to_string());
        self.waits.lock().unwrap().push(self.origin.elapsed());
        let id = id.as_str();
        if id == "blocked" {
            if self.pending_restart {
                return std::future::pending().await;
            }
            if let Some(delay) = self.pending_start {
                delay().await;
            }
        }
        if id == "first" {
            if let Some(error) = self.restart_error.lock().unwrap().take() {
                return Err(error);
            }
        }
        Ok((!self.cancelled).then(|| {
            leaf(
                &if action == AttemptProgress::Continue {
                    id.to_string()
                } else {
                    format!("{id}-next")
                },
                LeafKind::Session,
            )
        }))
    }

    async fn cancelled(&self) {
        if !self.wait_cancelled {
            std::future::pending::<()>().await;
        }
    }

    fn stopped(&self) -> bool {
        self.wait_cancelled
    }
}

async fn start_nodes(gateway: &FakeStartup, starts: Vec<NodeStart>) -> Result<(), WorkflowError> {
    let failed = gateway.start(starts).await?;
    retry_failed_nodes(gateway, failed)
        .await
        .map_err(|failure| failure.error)
}

#[tokio::test(start_paused = true)]
async fn test_起動再試行_4回を超えて成功まで継続する() {
    for kind in [LeafKind::Session, LeafKind::Command] {
        let gateway = FakeStartup::new(5);
        start_nodes(&gateway, vec![leaf("first", kind)])
            .await
            .unwrap();
        let starts = gateway.starts.lock().unwrap();
        assert_eq!(starts.len(), 6);
        assert_eq!(gateway.restarts.lock().unwrap().len(), 5);
        assert!(starts.windows(2).all(|pair| pair[0] != pair[1]));
        let waits = gateway.waits.lock().unwrap();
        assert_eq!(waits.len(), 5);
        let mut previous = std::time::Duration::ZERO;
        for (index, instant) in waits.iter().enumerate() {
            let delay = *instant - previous;
            previous = *instant;
            let base = RetryBackoff::CONFLICT.delay(index as u64 + 1, 1.0);
            assert!(delay >= base.mul_f64(0.8) && delay <= base.mul_f64(1.2));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn startup_stops_retrying_after_success_and_leaves_successful_siblings_alone() {
    let gateway = FakeStartup::new(1);
    start_nodes(
        &gateway,
        vec![
            leaf("failed", LeafKind::Session),
            leaf("live", LeafKind::Command),
        ],
    )
    .await
    .unwrap();
    assert_eq!(
        *gateway.starts.lock().unwrap(),
        vec![vec!["failed", "live"], vec!["failed-next"]]
    );
    assert_eq!(*gateway.restarts.lock().unwrap(), vec!["failed"]);
}

#[tokio::test(start_paused = true)]
async fn startup_does_not_launch_an_attempt_cancelled_during_backoff() {
    let mut gateway = FakeStartup::new(usize::MAX);
    gateway.cancelled = true;
    start_nodes(&gateway, vec![leaf("first", LeafKind::Session)])
        .await
        .unwrap();
    assert_eq!(gateway.starts.lock().unwrap().len(), 1);
    assert_eq!(gateway.restarts.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn test_自動再試行_待機の取消後は新attemptを作らない() {
    let mut gateway = FakeStartup::new(usize::MAX);
    gateway.wait_cancelled = true;
    retry_failed_nodes(&gateway, vec![failed("first")])
        .await
        .unwrap();
    assert!(gateway.restarts.lock().unwrap().is_empty());
    assert!(gateway.starts.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_自動再試行_restartエラーを分類し後続nodeも処理する() {
    // Given
    for retryable in [true, false] {
        let gateway = FakeStartup::new(5);
        *gateway.restart_error.lock().unwrap() = Some(if retryable {
            WorkflowError::Conflict("advanced".into())
        } else {
            WorkflowError::technical("broken")
        });
        // When
        let result = retry_failed_nodes(&gateway, vec![failed("first"), failed("second")]).await;
        // Then
        if retryable {
            result.unwrap();
        } else {
            assert_eq!(
                result
                    .unwrap_err()
                    .node_execution_id
                    .as_ref()
                    .map(NodeExecutionId::as_str),
                Some("first")
            );
        }
        assert!(gateway.starts.lock().unwrap().len() > 4);
        assert!(gateway
            .starts
            .lock()
            .unwrap()
            .iter()
            .any(|ids| ids == &["second-next"]));
    }
}

#[tokio::test(start_paused = true)]
async fn test_自動再試行_後続nodeがなくても競合を再試行する() {
    // Given
    let gateway = FakeStartup::new(0);
    *gateway.restart_error.lock().unwrap() = Some(WorkflowError::Conflict("advanced".into()));
    // When
    retry_failed_nodes(&gateway, vec![failed("first")])
        .await
        .unwrap();
    // Then
    assert_eq!(gateway.restarts.lock().unwrap().len(), 2);
    assert_eq!(gateway.starts.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn test_自動再試行_startエラーにrestartの発生元を割り当てない() {
    // Given
    let gateway = FakeStartup::new(0);
    *gateway.restart_error.lock().unwrap() =
        Some(WorkflowError::InvalidState("restart failed".into()));
    *gateway.start_error.lock().unwrap() = Some(WorkflowError::technical("start failed"));
    // When
    let failure = retry_failed_nodes(&gateway, vec![failed("first"), failed("second")])
        .await
        .unwrap_err();
    // Then
    assert!(failure.node_execution_id.is_none());
    assert!(
        matches!(failure.error, WorkflowError::Technical(reason) if reason.to_string() == "start failed")
    );
}

#[tokio::test(start_paused = true)]
async fn test_自動再試行_一時失敗は同じattemptを起動する() {
    // Given
    let gateway = FakeStartup::new(0);
    // When
    retry_failed_nodes(
        &gateway,
        vec![FailedNodeStart {
            id: NodeExecutionId::new("first".into()).unwrap(),
            kind: Failure::Technical(TechnicalFailureNature::Transient),
        }],
    )
    .await
    .unwrap();
    // Then
    assert_eq!(gateway.starts.lock().unwrap()[0], ["first"]);
}

#[tokio::test(start_paused = true)]
async fn test_node起動再試行_restartとstartに共通の20秒期限を適用し対象を解放する() {
    // Given
    for pending_restart in [true, false] {
        let mut gateway = FakeStartup::new(0);
        gateway.pending_restart = pending_restart;
        if !pending_restart {
            gateway.pending_start = Some(|| tokio::time::sleep(std::time::Duration::from_secs(7)));
        }
        let (queue, store) = crate::usecase::test_helpers::retry::test_retrying_with_store();
        let started = tokio::time::Instant::now();
        // When
        let failure = tokio::time::timeout(
            std::time::Duration::from_secs(21),
            super::retry_failed_nodes(&gateway, vec![failed("blocked"), failed("other")], &queue),
        )
        .await
        .expect("node attempt must end at its 20 second deadline")
        .unwrap_err();
        // Then
        assert_eq!(
            Failure::from(&failure.error),
            Failure::Technical(TechnicalFailureNature::TimedOut)
        );
        let target = if pending_restart {
            "blocked"
        } else {
            "blocked-next"
        };
        assert_eq!(
            failure
                .node_execution_id
                .as_ref()
                .map(NodeExecutionId::as_str),
            Some(target)
        );
        assert_eq!(started.elapsed(), std::time::Duration::from_millis(20_010));
        let mut restarts = gateway.restarts.lock().unwrap().clone();
        restarts.sort();
        assert_eq!(restarts, ["blocked", "other"]);
        assert_eq!(*gateway.starts.lock().unwrap(), [vec!["other-next"]]);
        assert!(store.records(target).is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn test_起動の再試行_同じ実行木の対象だけを待ち打ち切りでも待機を終える() {
    // Given
    let (progress, _) = super::super::test_helpers::lost_session();
    let origin = failed("one");
    let id = origin.id.clone();
    progress
        .schedule_startup_retries("tree", "/repo", vec![origin])
        .await;
    // When
    let other_tree = futures_util::poll!(Box::pin(progress.wait_startup_retries("other", &id)));
    let other_node = futures_util::poll!(Box::pin(
        progress.wait_startup_retries("tree", &failed("two").id)
    ));
    let wait = progress.wait_startup_retries("tree", &id);
    tokio::pin!(wait);
    let pending = futures_util::poll!(&mut wait).is_pending();
    progress
        .startup_retries
        .lock()
        .await
        .values()
        .next()
        .unwrap()
        .handle
        .abort();
    let completed = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        wait.await;
        progress.wait_startup_retries("tree", &id).await;
    })
    .await;
    // Then
    assert!(other_tree.is_ready());
    assert!(other_node.is_ready());
    assert!(pending);
    assert!(completed.is_ok());
    // When
    progress
        .schedule_startup_retries("next", "/repo", vec![failed("two")])
        .await;
    let retained = progress
        .startup_retries
        .lock()
        .await
        .values()
        .any(|task| task.execution_id == "tree" && task.handle.is_finished());
    progress.shutdown_startup_retries().await;
    // Then
    assert!(retained);
    assert!(progress.startup_retries.lock().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_起動の再試行_同じ起動で失敗した別のnodeの再試行も終わるまで待つ() {
    // Given
    let (progress, _) = super::super::test_helpers::lost_session();
    let mut first = failed("first");
    first.kind = Failure::Technical(TechnicalFailureNature::Other);
    let second = failed("second");
    let first_id = first.id.clone();
    let second_id = second.id.clone();
    progress
        .schedule_startup_retries("tree", "/repo", vec![first, second])
        .await;
    // When
    let wait = progress.wait_startup_retries("tree", &first_id);
    tokio::pin!(wait);
    let before = futures_util::poll!(&mut wait);
    tokio::task::yield_now().await;
    let after = futures_util::poll!(&mut wait);
    let other = futures_util::poll!(Box::pin(progress.wait_startup_retries("tree", &second_id)));
    let shutdown = progress.shutdown_startup_retries();
    tokio::pin!(shutdown);
    assert!(futures_util::poll!(&mut shutdown).is_pending());
    let late_wait = progress.wait_startup_retries("tree", &first_id);
    tokio::pin!(late_wait);
    // Then
    assert!(futures_util::poll!(&mut late_wait).is_pending());
    // When
    shutdown.await;
    let completed = futures_util::poll!(&mut wait);
    let late_completed = futures_util::poll!(&mut late_wait);
    // Then
    assert!(late_completed.is_ready());
    assert!(completed.is_ready());
    assert!(before.is_pending());
    assert!(after.is_pending());
    assert!(other.is_pending());
}
