use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn test_local_api_token_空でなく起動ごとに異なる値を生成する() {
    // Given
    let first = generate_token();
    // When
    let second = generate_token();
    // Then
    assert_eq!(first.len(), 64);
    assert_ne!(first, second);
}

#[tokio::test(start_paused = true)]
pub async fn test_local_api_server終了_timeout時にtaskをabortして待機する() {
    // Given
    struct DropFlag(Arc<AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    let dropped = Arc::new(AtomicBool::new(false));
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let task_dropped = Arc::clone(&dropped);
    let task = tokio::spawn(async move {
        let _drop_flag = DropFlag(task_dropped);
        started_tx.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    started_rx.await.unwrap();

    // When
    wait_for_server_task(task, Duration::from_millis(1))
        .await
        .unwrap();

    // Then
    assert!(dropped.load(Ordering::SeqCst));
}
