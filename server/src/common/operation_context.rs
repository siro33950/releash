use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline(Instant);

impl Deadline {
    pub fn new(at: Instant) -> Self {
        Self(at)
    }
    pub fn minimum(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
    pub fn is_expired(self, now: Instant) -> bool {
        now >= self.0
    }
    pub fn remaining(self, now: Instant) -> Duration {
        self.0.saturating_duration_since(now)
    }
}

pub trait Cancellation: Send + Sync {
    fn is_cancelled(&self) -> bool;
}

#[cfg(feature = "test-support")]
struct TestClock {
    now: Arc<parking_lot::Mutex<Instant>>,
    on_wait: Box<dyn Fn(Instant) -> Instant + Send + Sync>,
}

#[derive(Clone, Default)]
pub struct OperationContext {
    deadline: Option<Deadline>,
    cancellation: Option<Arc<dyn Cancellation>>,
    retained: Option<Arc<dyn Send + Sync>>,
    #[cfg(feature = "test-support")]
    clock: Option<Arc<TestClock>>,
}

impl OperationContext {
    pub fn new(deadline: Option<Deadline>, cancellation: Arc<dyn Cancellation>) -> Self {
        Self {
            deadline,
            cancellation: Some(cancellation),
            retained: None,
            #[cfg(feature = "test-support")]
            clock: None,
        }
    }
    pub(crate) fn with_cancellation(mut self, cancellation: Arc<dyn Cancellation>) -> Self {
        struct Either(Arc<dyn Cancellation>, Arc<dyn Cancellation>);
        impl Cancellation for Either {
            fn is_cancelled(&self) -> bool {
                self.0.is_cancelled() || self.1.is_cancelled()
            }
        }
        self.cancellation = Some(match self.cancellation {
            Some(parent) => Arc::new(Either(parent, cancellation)),
            None => cancellation,
        });
        self
    }

    pub fn with_deadline(&self, deadline: Deadline) -> Self {
        Self {
            deadline: Some(
                self.deadline
                    .map_or(deadline, |parent| parent.minimum(deadline)),
            ),
            cancellation: self.cancellation.clone(),
            retained: self.retained.clone(),
            #[cfg(feature = "test-support")]
            clock: self.clock.clone(),
        }
    }
    #[cfg(feature = "test-support")]
    pub fn with_test_clock(mut self, now: Arc<parking_lot::Mutex<Instant>>) -> Self {
        self.clock = Some(Arc::new(TestClock {
            now,
            on_wait: Box::new(std::convert::identity),
        }));
        self
    }
    #[cfg(feature = "test-support")]
    pub fn with_test_lock_clock(
        mut self,
        start: Instant,
        on_wait: impl Fn(Instant) -> Instant + Send + Sync + 'static,
    ) -> Self {
        self.clock = Some(Arc::new(TestClock {
            now: Arc::new(parking_lot::Mutex::new(start)),
            on_wait: Box::new(on_wait),
        }));
        self
    }
    #[cfg(feature = "test-support")]
    pub(crate) fn lock_wait_started(&self) {
        if let Some(clock) = &self.clock {
            let now = *clock.now.lock();
            let next = (clock.on_wait)(now);
            *clock.now.lock() = next;
        }
    }
    pub(crate) fn sync_now(&self) -> Instant {
        #[cfg(feature = "test-support")]
        if let Some(clock) = &self.clock {
            return *clock.now.lock();
        }
        tokio::time::Instant::now().into_std()
    }
    pub fn retaining(mut self, resource: Arc<dyn Send + Sync>) -> Self {
        self.retained = Some(resource);
        self
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.deadline.map(|deadline| deadline.remaining(now))
    }
    pub fn check(&self, now: Instant) -> Result<(), OperationStopped> {
        if self
            .deadline
            .is_some_and(|deadline| deadline.is_expired(now))
        {
            Err(OperationStopped::Expired)
        } else if self
            .cancellation
            .as_ref()
            .is_some_and(|cancellation| cancellation.is_cancelled())
        {
            Err(OperationStopped::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationStopped {
    Expired,
    Cancelled,
}

impl std::fmt::Display for OperationStopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Expired => "Operation deadline exceeded",
            Self::Cancelled => "Operation cancelled",
        })
    }
}
impl std::error::Error for OperationStopped {}

use std::cell::RefCell;
use std::future::Future;

tokio::task_local! { static ASYNC_CONTEXT: OperationContext; }
thread_local! { static SYNC_CONTEXT: RefCell<OperationContext> = RefCell::default(); }

pub fn current() -> OperationContext {
    ASYNC_CONTEXT
        .try_with(Clone::clone)
        .unwrap_or_else(|_| SYNC_CONTEXT.with_borrow(Clone::clone))
}

pub async fn scope<T>(context: OperationContext, future: impl Future<Output = T>) -> T {
    ASYNC_CONTEXT.scope(context, future).await
}

pub fn sync_scope<T>(context: OperationContext, operation: impl FnOnce() -> T) -> T {
    struct Restore(Option<OperationContext>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SYNC_CONTEXT.set(self.0.take().unwrap());
        }
    }
    let _restore = Restore(Some(SYNC_CONTEXT.replace(context)));
    operation()
}

pub fn spawn_blocking<F, T>(operation: F) -> tokio::task::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let context = current();
    tokio::task::spawn_blocking(move || sync_scope(context, operation))
}

pub fn check() -> Result<(), OperationStopped> {
    let context = current();
    context.check(context.sync_now())
}

pub fn with_timeout(duration: Duration) -> OperationContext {
    let context = current();
    context.with_deadline(Deadline::new(context.sync_now() + duration))
}

pub async fn wait<T>(
    context: &OperationContext,
    future: impl Future<Output = T>,
) -> Result<T, OperationStopped> {
    tokio::pin!(future);
    loop {
        let now = context.sync_now();
        context.check(now)?;
        let interval = context
            .remaining(now)
            .unwrap_or(Duration::from_millis(10))
            .min(Duration::from_millis(10));
        tokio::select! {
            value = &mut future => { context.check(context.sync_now())?; return Ok(value); }
            _ = tokio::time::sleep(interval) => {}
        }
    }
}

pub fn sleep(context: &OperationContext, duration: Duration) -> Result<(), OperationStopped> {
    let until = Instant::now() + duration;
    loop {
        context.check(context.sync_now())?;
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(
            remaining
                .min(context.remaining(context.sync_now()).unwrap_or(remaining))
                .min(Duration::from_millis(10)),
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
pub async fn ingress<T>(
    deadline: Option<Instant>,
    operation: impl Future<Output = T>,
) -> Result<T, OperationStopped> {
    ingress_result(deadline, async { Ok(operation.await) }, |_, stopped| {
        stopped
    })
    .await
}

pub async fn ingress_result<T, E>(
    deadline: Option<Instant>,
    operation: impl Future<Output = Result<T, E>>,
    stopped: impl FnOnce(&OperationContext, OperationStopped) -> E,
) -> Result<T, E> {
    let cancellation = tokio_util::sync::CancellationToken::new();
    let _cancel_on_drop = cancellation.clone().drop_guard();
    let context = OperationContext::new(deadline.map(Deadline::new), Arc::new(cancellation));
    let result = scope(context.clone(), operation).await;
    match context.check(context.sync_now()) {
        Ok(()) => result,
        Err(error) => Err(stopped(&context, error)),
    }
}

impl Cancellation for tokio_util::sync::CancellationToken {
    fn is_cancelled(&self) -> bool {
        self.is_cancelled()
    }
}

pub async fn owned<T: Send + 'static>(
    deadline: Option<Instant>,
    operation: impl Future<Output = T> + Send + 'static,
) -> Result<Result<T, OperationStopped>, tokio::task::JoinError> {
    let mut context = OperationContext::default().retaining(Arc::new(current()));
    if let Some(deadline) = deadline {
        context = context.with_deadline(Deadline::new(deadline));
    }
    tokio::spawn(scope(context, async move {
        check()?;
        let result = operation.await;
        check()?;
        Ok(result)
    }))
    .await
}

pub async fn spawned<T: Send + 'static>(
    operation: impl Future<Output = T> + Send + 'static,
) -> Result<Result<T, OperationStopped>, tokio::task::JoinError> {
    let cancellation = tokio_util::sync::CancellationToken::new();
    let _cancel_on_drop = cancellation.clone().drop_guard();
    tokio::spawn(scope(current(), async move {
        cancellation
            .run_until_cancelled(operation)
            .await
            .ok_or(OperationStopped::Cancelled)
    }))
    .await
}

pub fn before<T>(operation: impl FnOnce() -> T) -> Result<T, OperationStopped> {
    check()?;
    Ok(operation())
}

pub fn checked<T>(operation: impl FnOnce() -> T) -> Result<T, OperationStopped> {
    let result = before(operation)?;
    check()?;
    Ok(result)
}

pub fn poll<T>(mut attempt: impl FnMut() -> Option<T>) -> Result<T, OperationStopped> {
    loop {
        if let Some(value) = before(&mut attempt)? {
            return Ok(value);
        }
        #[cfg(feature = "test-support")]
        current().lock_wait_started();
    }
}

pub fn timeout_sync<T>(duration: Duration, operation: impl FnOnce() -> T) -> T {
    sync_scope(with_timeout(duration), operation)
}

pub async fn timeout<T>(
    duration: Duration,
    operation: impl Future<Output = T>,
) -> Result<T, OperationStopped> {
    let context = with_timeout(duration);
    scope(context.clone(), wait(&context, operation)).await
}

#[cfg(test)]
#[path = "operation_context_test.rs"]
mod operation_context_tests;
