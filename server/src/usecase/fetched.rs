//! 持ち主が取得した値の状態。
//!
//! 取得に失敗しても最後に取れた値を残し、初回の取得中・初回の失敗・項目なしを区別する。

/// 最後に取れた値と、直近の取得の失敗。
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched<T, E = crate::domain::failure::WorkFailure> {
    pub value: Option<T>,
    pub error: Option<E>,
}

impl<T, E> Default for Fetched<T, E> {
    fn default() -> Self {
        Self {
            value: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchState {
    Loading,
    InitialFailed,
    Empty,
    Ready,
    RefreshFailed,
}

impl<T, E> Fetched<T, E> {
    pub fn ready(value: T) -> Self {
        Self {
            value: Some(value),
            error: None,
        }
    }

    /// 取得の結果を記録する。失敗のときは最後に取れた値を残す。
    pub fn record(&mut self, result: Result<T, E>) {
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub fn loaded(&self) -> bool {
        self.value.is_some()
    }

    pub fn state(&self, empty: bool) -> FetchState {
        match (self.loaded(), self.error.is_some(), empty) {
            (false, false, _) => FetchState::Loading,
            (false, true, _) => FetchState::InitialFailed,
            (true, true, _) => FetchState::RefreshFailed,
            (true, false, true) => FetchState::Empty,
            (true, false, false) => FetchState::Ready,
        }
    }
}

type FetchedGeneration<T, E> = (u64, Fetched<T, E>);

/// 購読されている対象ごとの、最後に取れた値と、直近の取得の失敗。
/// 持つのは `acquire` から `release` までの間である。
pub struct FetchedResults<K, T, E = crate::domain::failure::WorkFailure> {
    generation: std::sync::atomic::AtomicU64,
    results: parking_lot::Mutex<std::collections::HashMap<K, FetchedGeneration<T, E>>>,
}

impl<K, T, E> Default for FetchedResults<K, T, E> {
    fn default() -> Self {
        Self {
            generation: Default::default(),
            results: Default::default(),
        }
    }
}

impl<K: Eq + std::hash::Hash, T, E> FetchedResults<K, T, E> {
    /// 対象の値を持ち始める。まだ何も取れていない状態から始める。
    pub fn acquire(&self, key: K) {
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.results
            .lock()
            .insert(key, (generation, Fetched::default()));
    }

    /// 対象の値を `fetch` で取り直し、結果を記録する。持っていない対象では `fetch` を待たない。
    /// 取っている間に対象を捨てたか持ち直したときは、結果を捨てる。
    pub async fn refresh(&self, key: &K, fetch: impl std::future::Future<Output = Result<T, E>>) {
        let Some(generation) = self
            .results
            .lock()
            .get(key)
            .map(|(generation, _)| *generation)
        else {
            return;
        };
        let result = fetch.await;
        let mut results = self.results.lock();
        if let Some((_, current)) = results
            .get_mut(key)
            .filter(|(current, _)| *current == generation)
        {
            current.record(result);
        }
    }

    /// 対象の、最後に取れた値と直近の取得の失敗。持っていない対象は `None` である。
    pub fn get(&self, key: &K) -> Option<Fetched<T, E>>
    where
        T: Clone,
        E: Clone,
    {
        self.results.lock().get(key).map(|(_, value)| value.clone())
    }

    /// 対象の値を捨てる。
    pub fn release(&self, key: &K) {
        self.results.lock().remove(key);
    }
}

#[cfg(test)]
#[path = "fetched_test.rs"]
mod fetched_tests;
