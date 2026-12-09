use crate::domain::daemon::{DaemonRequest, StartupFailure, StopAcceptance, StopRequest};

pub(crate) struct FakeDaemon(parking_lot::Mutex<crate::domain::daemon::Daemon>);
pub(crate) fn serving() -> std::sync::Arc<FakeDaemon> {
    use crate::domain::daemon::{Daemon, DaemonIdentity};
    let mut daemon = Daemon::new(
        DaemonIdentity {
            daemon_id: "test".into(),
            pid: 1,
            process_started_at: 1,
        },
        "test".into(),
        1,
        Ok(crate::domain::installation::CliInstallation::Allowed),
    );
    daemon.serve();
    std::sync::Arc::new(FakeDaemon(parking_lot::Mutex::new(daemon)))
}
#[async_trait::async_trait]
impl crate::domain::daemon::DaemonRepository for FakeDaemon {
    async fn info(&self) -> crate::domain::daemon::DaemonInfo {
        self.0.lock().info()
    }
    async fn admits(&self, request: DaemonRequest) -> bool {
        self.0.lock().admits(request)
    }
    async fn serve(&self) {
        self.0.lock().serve();
    }
    async fn fail(&self, failure: StartupFailure) {
        self.0.lock().fail(failure);
    }
    async fn stop(&self, request: StopRequest) -> StopAcceptance {
        self.0.lock().stop(request)
    }
    async fn stopped(&self) {
        self.0.lock().stopped();
    }
}
