use super::*;
use crate::domain::failure::TechnicalFailureNature;
use crate::usecase::failure::{BusinessFailure, Failure};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Flushes {
    calls: AtomicUsize,
    sessions: Mutex<Vec<String>>,
    completed: tokio::sync::Notify,
    failures: std::sync::Mutex<Vec<WorkFailure>>,
    release: tokio::sync::Notify,
    entered: tokio::sync::Notify,
    block_first: bool,
}

impl Flushes {
    async fn wait_for_calls(&self, count: usize) {
        while self.calls.load(Ordering::SeqCst) < count {
            self.completed.notified().await;
        }
    }
}

fn spawn(
    flushes: Arc<Flushes>,
) -> (
    Arc<crate::adaptor::gateway::failure_records::FailureRecordStore>,
    DirtyNotifier,
    tokio::task::JoinHandle<()>,
) {
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    let (dirty, receiver) = dirty_channel();
    let task = tokio::spawn(run(
        retrying,
        move |session| {
            let flushes = flushes.clone();
            async move {
                let call = flushes.calls.fetch_add(1, Ordering::SeqCst);
                if call == 0 && flushes.block_first {
                    flushes.entered.notify_one();
                    flushes.release.notified().await;
                }
                flushes.sessions.lock().unwrap().push(session);
                flushes.completed.notify_one();
                match flushes.failures.lock().unwrap().pop() {
                    Some(failure) => Err(failure),
                    None => Ok(()),
                }
            }
        },
        receiver,
        crate::infrastructure::timer::delays(CHECKPOINT_PERSIST_INTERVAL),
    ));
    (store, dirty, task)
}

fn flushes(failures: Vec<WorkFailure>, block_first: bool) -> Arc<Flushes> {
    Arc::new(Flushes {
        calls: AtomicUsize::new(0),
        sessions: Default::default(),
        completed: Default::default(),
        failures: std::sync::Mutex::new(failures),
        release: tokio::sync::Notify::new(),
        entered: tokio::sync::Notify::new(),
        block_first,
    })
}

#[tokio::test(start_paused = true)]
async fn test_ターミナル保存_間隔の後に一度だけ保存し失敗はやり直す() {
    // Given
    let flushes = flushes(
        vec![WorkFailure {
            kind: Failure::Technical(TechnicalFailureNature::Transient),
            message: "temporary storage failure".into(),
        }],
        false,
    );
    let (store, dirty, _task) = spawn(flushes.clone());
    // When
    for _ in 0..100 {
        dirty("terminal");
    }
    tokio::time::sleep(Duration::from_millis(249)).await;
    assert_eq!(flushes.calls.load(Ordering::SeqCst), 0);
    flushes.wait_for_calls(2).await;
    // Then
    assert_eq!(flushes.calls.load(Ordering::SeqCst), 2);
    let records = store.records("terminal");
    assert!(records.is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_ターミナル保存_停止分類の失敗後は新しい出力だけで保存を再開する() {
    for kind in [
        Failure::Technical(TechnicalFailureNature::Other),
        Failure::Business(BusinessFailure::Other),
        Failure::Technical(TechnicalFailureNature::Cancelled),
        Failure::Technical(TechnicalFailureNature::TimedOut),
    ] {
        // Given
        let flushes = flushes(
            vec![WorkFailure {
                kind,
                message: "failed checkpoint".into(),
            }],
            false,
        );
        let (store, dirty, _task) = spawn(flushes.clone());
        dirty("terminal");
        flushes.wait_for_calls(1).await;
        // When / Then
        assert_eq!(flushes.calls.load(Ordering::SeqCst), 1);
        assert!(store.records("terminal").is_empty());
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(flushes.calls.load(Ordering::SeqCst), 1);
        dirty("terminal");
        flushes.wait_for_calls(2).await;
        assert_eq!(flushes.calls.load(Ordering::SeqCst), 2);
        let records = store.records("terminal");
        assert!(records.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn test_ターミナル保存_保存中の新しい出力は停止分類の失敗でも失わない() {
    // Given
    let flushes = flushes(
        vec![WorkFailure {
            kind: Failure::Technical(TechnicalFailureNature::Other),
            message: "failed checkpoint".into(),
        }],
        true,
    );
    let (_, dirty, task) = spawn(flushes.clone());
    dirty("terminal");
    flushes.entered.notified().await;
    // When
    dirty("terminal");
    drop(dirty);
    task.await.unwrap();
    flushes.release.notify_one();
    flushes.wait_for_calls(2).await;
    // Then
    assert_eq!(flushes.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn test_ターミナル保存_対象ごとに保存し終わった対象を覚え続けない() {
    // Given
    let flushes = flushes(Vec::new(), false);
    let (_, dirty, task) = spawn(flushes.clone());
    // When
    dirty("first");
    dirty("second");
    flushes.wait_for_calls(2).await;
    let mut sessions = flushes.sessions.lock().unwrap().clone();
    sessions.sort();
    assert_eq!(sessions, ["first", "second"]);
    assert_eq!(flushes.calls.load(Ordering::SeqCst), 2);
    dirty("first");
    drop(dirty);
    task.await.unwrap();
    flushes.wait_for_calls(3).await;
    // Then
    assert_eq!(flushes.sessions.lock().unwrap().last().unwrap(), "first");
    assert_eq!(flushes.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn test_ターミナル保存_偽の遅延で待機中のdirtyを一度の保存に含める() {
    // Given
    let (dirty, receiver) = dirty_channel();
    let elapsed = Arc::new(tokio::sync::Notify::new());
    let armed = Arc::new(tokio::sync::Notify::new());
    let (flushed, mut flushes) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(run(
        crate::test_support::retry::test_retrying(),
        move |session| {
            let flushed = flushed.clone();
            async move {
                flushed.send(session).unwrap();
                Ok(())
            }
        },
        receiver,
        Arc::new({
            let elapsed = elapsed.clone();
            let armed = armed.clone();
            move || {
                armed.notify_one();
                let elapsed = elapsed.clone();
                Box::pin(async move {
                    elapsed.notified().await;
                })
            }
        }),
    ));
    dirty("terminal");
    armed.notified().await;
    assert_eq!(
        flushes.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    );
    // When
    dirty("terminal");
    drop(dirty);
    task.await.unwrap();
    elapsed.notify_one();
    assert_eq!(flushes.recv().await.as_deref(), Some("terminal"));
    // Then
    assert_eq!(flushes.recv().await, None);
    use futures_util::FutureExt;
    assert!(armed.notified().now_or_never().is_none());
}
