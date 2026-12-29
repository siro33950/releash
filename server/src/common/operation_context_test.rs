use super::*;
use std::sync::Arc;

#[tokio::test]
async fn test_実行context_同期処理へ引き継ぎ次の処理へ漏らさない() {
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    let context = OperationContext::new(None, Arc::new(token));
    let result = scope(context, async { spawn_blocking(check).await.unwrap() }).await;
    assert_eq!(result, Err(OperationStopped::Cancelled));
    assert_eq!(spawn_blocking(check).await.unwrap(), Ok(()));
}

#[test]
fn test_実行context_panic時も元のcontextに戻す() {
    // Given
    let context = with_timeout(Duration::ZERO);
    // When
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sync_scope(context, || panic!("test"))
    }));
    // Then
    assert!(result.is_err());
    assert_eq!(check(), Ok(()));
}

#[tokio::test]
async fn test_受け口_期限を超えても処理の完了を待ってから期限切れを返す() {
    // Given
    let (finish, done) = tokio::sync::oneshot::channel();
    let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = completed.clone();
    let mut call = Box::pin(ingress(Some(Instant::now()), async move {
        done.await.unwrap();
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    // When
    assert!(futures_util::poll!(&mut call).is_pending());
    finish.send(()).unwrap();
    // Then
    assert_eq!(call.await, Err(OperationStopped::Expired));
    assert!(completed.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(ingress(None, async { 42 }).await, Ok(42));
}

#[tokio::test]
async fn test_受け口_dropで同期処理へ取り消しを伝える() {
    // Given
    let (started, ready) = tokio::sync::oneshot::channel();
    let (resume, resumed) = tokio::sync::oneshot::channel();
    let (stopped, done) = tokio::sync::oneshot::channel();
    let call = tokio::spawn(ingress(None, async {
        spawn_blocking(move || {
            let context = current();
            let _ = started.send(());
            resumed.blocking_recv().unwrap();
            let result = sleep(&context, Duration::from_secs(5));
            let _ = stopped.send(result);
        })
        .await
        .unwrap();
    }));
    ready.await.unwrap();
    // When
    call.abort();
    // Then
    assert!(call.await.unwrap_err().is_cancelled());
    resume.send(()).unwrap();
    assert_eq!(done.await.unwrap(), Err(OperationStopped::Cancelled));
}

#[tokio::test]
async fn test_実行task_dropで内部taskを中止しpanicを返す() {
    // Given
    let token = tokio_util::sync::CancellationToken::new();
    let signal = token.clone();
    let (started, ready) = tokio::sync::oneshot::channel();
    let mut task = Box::pin(spawned(async move {
        let _guard = signal.drop_guard();
        let _ = started.send(());
        std::future::pending::<()>().await;
    }));
    assert!(futures_util::poll!(&mut task).is_pending());
    ready.await.unwrap();
    // When
    drop(task);
    token.cancelled().await;
    // Then
    assert!(spawned(async { crate::test_support::panic_in_test_task() })
        .await
        .unwrap_err()
        .is_panic());
}

#[test]
fn test_同期境界_停止済みなら呼ばず実行後の停止も伝える() {
    let context = with_timeout(Duration::ZERO);
    assert_eq!(
        sync_scope(context.clone(), || before(|| panic!("must not run"))),
        Err(OperationStopped::Expired)
    );
    assert_eq!(
        sync_scope(context, || poll(|| Some(42))),
        Err(OperationStopped::Expired)
    );
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(None, Arc::new(token.clone()));
    assert_eq!(
        sync_scope(context, || checked(|| {
            token.cancel();
            42
        })),
        Err(OperationStopped::Cancelled)
    );
    let mut attempts = 0;
    assert_eq!(
        poll(|| {
            attempts += 1;
            (attempts == 2).then_some(42)
        }),
        Ok(42)
    );
    assert_eq!(attempts, 2);
}

struct Cancelled;
impl Cancellation for Cancelled {
    fn is_cancelled(&self) -> bool {
        true
    }
}

#[test]
fn test_期限_早い方を採り境界で期限切れになる() {
    let now = Instant::now();
    let early = Deadline::new(now + Duration::from_secs(1));
    let late = Deadline::new(now + Duration::from_secs(2));
    assert_eq!(early.minimum(late), early);
    assert_eq!(late.minimum(early), early);
    assert_eq!(early.remaining(now), Duration::from_secs(1));
    assert!(early.is_expired(now + Duration::from_secs(1)));
    assert_eq!(
        early.remaining(now + Duration::from_secs(2)),
        Duration::ZERO
    );
}

#[test]
fn test_停止理由_期限切れと取り消しを区別する() {
    let now = Instant::now();
    let context = OperationContext::new(None, Arc::new(Cancelled));
    assert_eq!(context.check(now), Err(OperationStopped::Cancelled));
    assert_eq!(
        context.with_deadline(Deadline::new(now)).check(now),
        Err(OperationStopped::Expired)
    );
    assert_eq!(OperationContext::default().check(now), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn test_接続期限_親より長くせず結果と内部contextを保つ() {
    // Given
    let parent = current().with_deadline(Deadline::new(tokio::time::Instant::now().into_std()));
    // When / Then
    assert_eq!(
        scope(
            parent,
            timeout(Duration::from_secs(10), async {
                panic!("expired operation ran")
            })
        )
        .await,
        Err(OperationStopped::Expired)
    );
    assert_eq!(
        timeout(Duration::from_secs(1), async { Ok::<_, &str>(42) }).await,
        Ok(Ok(42))
    );
    assert_eq!(
        timeout(Duration::from_secs(1), async { Err::<(), _>("io") }).await,
        Ok(Err("io"))
    );
    assert_eq!(
        timeout(Duration::ZERO, async { 42 }).await,
        Err(OperationStopped::Expired)
    );
    assert!(timeout(Duration::from_secs(1), async {
        current().remaining(Instant::now()).is_some()
    })
    .await
    .expect("timed out waiting for 接続期限_親より長くせず結果と内部contextを保つ"));
    assert_eq!(check(), Ok(()));
}

#[test]
fn test_同期接続期限_親期限と取消を維持し終了後はcontextを復元する() {
    // Given
    let expired = with_timeout(Duration::ZERO);
    let cancelled = OperationContext::new(None, Arc::new(Cancelled));
    // When / Then
    for (parent, expected) in [
        (expired, OperationStopped::Expired),
        (cancelled, OperationStopped::Cancelled),
    ] {
        assert_eq!(
            sync_scope(parent, || timeout_sync(Duration::from_secs(1), check)),
            Err(expected)
        );
        assert_eq!(check(), Ok(()));
    }
    assert_eq!(
        timeout_sync(Duration::ZERO, check),
        Err(OperationStopped::Expired)
    );
    assert_eq!(timeout_sync(Duration::from_secs(1), || 42), 42);
}

#[tokio::test(start_paused = true)]
async fn test_接続期限_期限切れで資源を破棄する() {
    // Given
    let token = tokio_util::sync::CancellationToken::new();
    let guard = token.clone().drop_guard();
    // When
    let result = timeout(Duration::from_millis(20), async move {
        let _guard = guard;
        std::future::pending::<()>().await
    })
    .await;
    // Then
    assert_eq!(result, Err(OperationStopped::Expired));
    assert!(token.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn test_所有task_呼出元が消えても処理を完了する() {
    // Given
    let (started, ready) = tokio::sync::oneshot::channel();
    let (finish, done) = tokio::sync::oneshot::channel();
    let (completed, completion) = tokio::sync::oneshot::channel();
    let call = tokio::spawn(owned(
        Some(tokio::time::Instant::now().into_std() + Duration::from_secs(5)),
        async move {
            started.send(()).unwrap();
            done.await.unwrap();
            completed
                .send(current().check(tokio::time::Instant::now().into_std()))
                .unwrap();
        },
    ));
    ready.await.unwrap();
    // When
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    finish.send(()).unwrap();
    // Then
    assert_eq!(completion.await.unwrap(), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn test_所有task_期限を超えても完了を待ち期限切れとpanicを返す() {
    // Given
    let deadline = tokio::time::Instant::now() + Duration::from_millis(50);
    let (started, ready) = tokio::sync::oneshot::channel();
    let (finish, done) = tokio::sync::oneshot::channel();
    let (completed, completion) = tokio::sync::oneshot::channel();
    let call = tokio::spawn(owned(Some(deadline.into_std()), async move {
        started.send(()).unwrap();
        done.await.unwrap();
        completed.send(()).unwrap();
    }));
    ready.await.unwrap();
    // When
    tokio::time::advance(Duration::from_millis(50)).await;
    assert!(!call.is_finished());
    finish.send(()).unwrap();
    // Then
    completion.await.unwrap();
    assert_eq!(call.await.unwrap().unwrap(), Err(OperationStopped::Expired));
    assert!(
        owned(None, async { crate::test_support::panic_in_test_task() })
            .await
            .unwrap_err()
            .is_panic()
    );
    assert_eq!(
        owned(Some(tokio::time::Instant::now().into_std()), async {
            panic!("期限切れの処理は開始しない")
        })
        .await
        .unwrap(),
        Err(OperationStopped::Expired)
    );
}

#[tokio::test(start_paused = true)]
async fn test_実行期限_仮想時計を進めた後も同期と非同期が同じ期限を使う() {
    // Given
    tokio::time::advance(Duration::from_secs(10)).await;
    let context = with_timeout(Duration::from_secs(1));
    // When
    let before = wait(&context, async {}).await;
    tokio::time::advance(Duration::from_secs(1)).await;
    // Then
    assert_eq!(before, Ok(()));
    assert_eq!(sync_scope(context, check), Err(OperationStopped::Expired));
}

#[tokio::test(start_paused = true)]
async fn test_実行context_親の期限と取り消しを引き継ぎ子の取り消しは親に伝えない() {
    // Given
    let now = tokio::time::Instant::now().into_std();
    let deadline = now + Duration::from_secs(1);
    let parent = tokio_util::sync::CancellationToken::new();
    let child = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(Some(Deadline::new(deadline)), Arc::new(parent.clone()));
    let nested = context.clone().with_cancellation(Arc::new(child.clone()));
    let sibling = context
        .clone()
        .with_cancellation(Arc::new(tokio_util::sync::CancellationToken::new()));
    // When
    child.cancel();
    let before = context.check(now);
    let independent = sibling.check(now);
    let cancelled = nested.check(now);
    parent.cancel();
    // Then
    assert_eq!(before, Ok(()));
    assert_eq!(independent, Ok(()));
    assert_eq!(cancelled, Err(OperationStopped::Cancelled));
    assert_eq!(sibling.check(now), Err(OperationStopped::Cancelled));
    assert_eq!(nested.check(deadline), Err(OperationStopped::Expired));
}
