use parking_lot::Mutex;
#[derive(Default)]
pub(crate) struct OutputPause {
    #[cfg(any(test, feature = "test-support"))]
    waiting: Mutex<usize>,
    #[cfg(any(test, feature = "test-support"))]
    changed: parking_lot::Condvar,
    #[cfg(test)]
    wait_started: Option<std::sync::Barrier>,
    paused: std::sync::atomic::AtomicBool,
    workers: Mutex<Vec<std::thread::Thread>>,
}
impl OutputPause {
    pub(crate) fn set(&self, paused: bool) {
        self.paused
            .store(paused, std::sync::atomic::Ordering::Release);
        #[cfg(any(test, feature = "test-support"))]
        if !paused {
            let _guard = self.waiting.lock();
            self.changed.notify_all();
        }
        if !paused {
            for worker in self.workers.lock().iter() {
                worker.unpark();
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn test_paused(&self) -> bool {
        self.paused.load(std::sync::atomic::Ordering::Acquire)
    }
    pub(crate) fn wait(&self) {
        let current = std::thread::current();
        {
            let mut workers = self.workers.lock();
            if !workers.iter().any(|worker| worker.id() == current.id()) {
                workers.push(current);
            }
        }
        while self.paused.load(std::sync::atomic::Ordering::Acquire) {
            #[cfg(any(test, feature = "test-support"))]
            {
                *self.waiting.lock() += 1;
                self.changed.notify_all();
            }
            std::thread::park();
            #[cfg(any(test, feature = "test-support"))]
            {
                *self.waiting.lock() -= 1;
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn wait_for_workers(&self, count: usize) {
        let mut waiting = self.waiting.lock();
        let pending =
            |n: &mut usize| *n < count && self.paused.load(std::sync::atomic::Ordering::Acquire);
        #[cfg(test)]
        {
            let mut started = self.wait_started.as_ref();
            self.changed.wait_while(&mut waiting, |n| {
                let wait = pending(n);
                if wait {
                    if let Some(barrier) = started.take() {
                        barrier.wait();
                    }
                }
                wait
            });
        }
        #[cfg(not(test))]
        self.changed
            .wait_while_for(&mut waiting, pending, std::time::Duration::from_secs(2));
        assert!(
            self.paused.load(std::sync::atomic::Ordering::Acquire),
            "output resumed while waiting for {count} workers, waiting={}",
            *waiting
        );
        assert_eq!(*waiting, count, "workers waiting for output to resume");
    }
}

#[cfg(test)]
#[path = "output_pause_test.rs"]
mod output_pause_tests;
