mod daemon_tests {
    use super::super::*;
    fn daemon() -> Daemon {
        Daemon::new(
            DaemonIdentity {
                daemon_id: "daemon".into(),
                pid: 42,
                process_started_at: 123,
            },
            "release".into(),
            1,
            Ok(crate::domain::installation::CliInstallation::Allowed),
        )
    }
    #[test]
    fn test_daemon受付_全状態で情報と停止だけが常に許可される() {
        // Given
        let mut daemon = daemon();
        // When / Then
        for status in [
            ServingStatus::Starting,
            ServingStatus::Serving,
            ServingStatus::Stopping,
            ServingStatus::Stopped,
            ServingStatus::Failed(StartupFailure::new(
                StartupFailureKind::StoreInUse,
                "correlation".into(),
            )),
        ] {
            daemon.info.serving_status = status.clone();
            assert!(daemon.admits(DaemonRequest::Status));
            assert!(daemon.admits(DaemonRequest::Stop));
            assert_eq!(
                daemon.admits(DaemonRequest::Operation),
                status == ServingStatus::Serving
            );
        }
    }
    #[test]
    fn test_daemon遷移_最初の停止コードを保持し重複を受理する() {
        // Given
        let mut daemon = daemon();
        assert_eq!(daemon.info().serving_status, ServingStatus::Starting);
        // When / Then
        daemon.serve();
        let info = daemon.info();
        assert_eq!(info.serving_status, ServingStatus::Serving);
        assert_eq!(info.identity.daemon_id, "daemon");
        assert_eq!(info.release, "release");
        assert_eq!(info.protocol, 1);
        assert!(info.capabilities.is_empty());
        assert_eq!(
            daemon.stop(StopRequest::Exit { code: -7 }),
            StopAcceptance::Started { code: -7 }
        );
        for code in 0..100 {
            assert_eq!(
                daemon.stop(StopRequest::Exit { code }),
                StopAcceptance::AlreadyAccepted
            );
        }
        assert_eq!(daemon.exit_code, Some(-7));
        assert_eq!(daemon.info().serving_status, ServingStatus::Stopping);
        daemon.serve();
        assert_eq!(daemon.info().serving_status, ServingStatus::Stopping);
        daemon.stopped();
        assert_eq!(daemon.info().serving_status, ServingStatus::Stopped);
    }
    #[test]
    fn test_daemon起動失敗_理由と相関idを状態として保持する() {
        // Given
        let mut daemon = daemon();
        let failure = StartupFailure::new(
            StartupFailureKind::StoreValidationFailed,
            "correlation".into(),
        );
        // When
        daemon.fail(failure.clone());
        // Then
        assert_eq!(daemon.info().serving_status, ServingStatus::Failed(failure));
        assert!(!daemon.admits(DaemonRequest::Operation));
    }
}
