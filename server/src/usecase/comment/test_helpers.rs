use super::Error;

#[derive(Default)]
pub(super) struct Store(pub(super) std::sync::Mutex<Vec<crate::domain::comment::ReviewEvent>>);
impl super::ReviewEventStore for Store {
    fn load(
        &self,
        _: &std::path::Path,
        _: &str,
    ) -> Result<Vec<crate::domain::comment::ReviewEvent>, Error> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn mutate(
        &self,
        _: &std::path::Path,
        _: &str,
        mutation: super::ReviewEventMutation<'_>,
    ) -> Result<Vec<crate::domain::comment::ReviewEvent>, Error> {
        let mut events = self.0.lock().unwrap();
        let appended = mutation(&events)?;
        events.extend(appended);
        Ok(events.clone())
    }
}
pub(super) struct Clock;
impl super::ReviewClock for Clock {
    fn now(&self) -> f64 {
        1.0
    }
}
#[derive(Default)]
pub(super) struct Ids(std::sync::atomic::AtomicU64);
impl super::ReviewIdGenerator for Ids {
    fn event_id(&self) -> String {
        self.0
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            .to_string()
    }
}
