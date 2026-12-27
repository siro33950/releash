use super::*;
use crate::domain::app_config::value_objects::{TelemetryConfig, WorkflowConfig};
use crate::domain::app_config::{AppConfig, AppConfigError};

struct Config {
    document: parking_lot::Mutex<AppConfig>,
    fail: std::sync::atomic::AtomicBool,
}
impl AppConfigRepository for Config {
    fn load(&self) -> Result<AppConfig, AppConfigError> {
        Ok(self.document.lock().clone())
    }
    fn save(&self, config: AppConfig) -> Result<(), AppConfigError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(AppConfigError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "save failed".into(),
                },
            ));
        }
        *self.document.lock() = config;
        Ok(())
    }
}
fn repository(fail: bool) -> Arc<Config> {
    Arc::new(Config {
        document: parking_lot::Mutex::new(AppConfig::new(
            false,
            false,
            vec!["/repo".into()],
            Default::default(),
            "code".into(),
            String::new(),
            TelemetryConfig {
                crash_reporting: false,
                performance_telemetry: false,
            },
            WorkflowConfig {
                approval_auto_approve: false,
            },
            std::collections::HashMap::new(),
            std::collections::HashMap::new(),
        )),
        fail: fail.into(),
    })
}

#[test]
fn test_設定保存_別のclientからの一般設定保存でも登録希望を保持する() {
    // Given
    let repository = repository(false);
    let mutation = Arc::new(parking_lot::Mutex::new(()));
    let login = AppConfigUsecase::new(repository.clone(), mutation.clone());
    let other_client = AppConfigUsecase::new(repository.clone(), mutation);
    let original = repository.load().unwrap();
    for requested in [true, false] {
        // When
        login.update_login_item_preference(requested).unwrap();
        other_client.update_app_settings(true).unwrap();
        // Then
        let mut expected = original.clone();
        expected.update_auto_launch(requested);
        expected.update_start_minimized(true);
        assert_eq!(repository.load().unwrap(), expected);
        let settings = other_client.desktop_settings().unwrap();
        assert!(settings.start_minimized());
        assert_eq!(settings.auto_launch(), requested);
    }
    // When
    other_client.update_app_settings(false).unwrap();
    login.update_login_item_preference(true).unwrap();
    // Then
    let mut expected = original;
    expected.update_auto_launch(true);
    assert_eq!(repository.load().unwrap(), expected);
}

#[test]
fn test_設定保存_一般設定と登録希望の保存失敗を呼び出し元へ返す() {
    // Given
    let repository = repository(true);
    let original = repository.load().unwrap();
    let usecase = AppConfigUsecase::new(repository.clone(), Default::default());
    // When
    let app_error = usecase.update_app_settings(true).unwrap_err();
    let login_error = usecase.update_login_item_preference(true).unwrap_err();
    let stored = repository.load().unwrap();
    // Then
    assert_eq!(app_error.to_string(), "save failed");
    assert_eq!(login_error.to_string(), "save failed");
    assert_eq!(stored, original);
}

#[test]
fn test_workflow設定_入力を保存し購読用出力で読み取る() {
    // Given
    let repository = repository(false);
    let usecase = AppConfigUsecase::new(repository.clone(), Default::default());

    // When
    usecase
        .update_workflow_config(WorkflowConfigInput {
            approval_auto_approve: true,
        })
        .unwrap();

    // Then
    assert!(repository.load().unwrap().workflow().approval_auto_approve);
    assert!(usecase.get_workflow_config().unwrap().approval_auto_approve);
}

#[test]
fn test_terminal起動設定_保存した値を読み別設定の更新で保持する() {
    // Given
    let repository = repository(false);
    let usecase = AppConfigUsecase::new(repository.clone(), Default::default());
    // When
    usecase
        .update_terminal_startup_command("printf ready".into())
        .unwrap();
    usecase.update_app_settings(true).unwrap();
    // Then
    assert_eq!(usecase.terminal_startup_command().unwrap(), "printf ready");
    assert!(usecase
        .update_terminal_startup_command("bad\0command".into())
        .is_err());
    assert_eq!(usecase.terminal_startup_command().unwrap(), "printf ready");
    let failing = repository_for_failure();
    assert!(failing
        .update_terminal_startup_command("new".into())
        .is_err());
}

fn repository_for_failure() -> AppConfigUsecase {
    let repository = repository(true);
    AppConfigUsecase::new(repository.clone(), Default::default())
}

struct TerminalSettingsReads(Arc<AppConfigUsecase>);

#[async_trait::async_trait]
impl crate::usecase::state_subscription::StateSubscriptionRead for TerminalSettingsReads {
    fn repositories(&self) -> Vec<String> {
        vec![]
    }
    async fn read(
        &self,
        target: &crate::usecase::state_subscription::SubscriptionTarget,
    ) -> Result<
        crate::usecase::state_subscription::StateValue,
        crate::usecase::state_subscription::StateReadError,
    > {
        assert_eq!(
            target,
            &crate::usecase::state_subscription::SubscriptionTarget::TerminalStartupCommand
        );
        self.0
            .terminal_startup_command()
            .map(crate::usecase::state_subscription::StateValue::TerminalStartupCommand)
            .map_err(crate::usecase::state_subscription::StateReadError::from_error)
    }
}

#[tokio::test(start_paused = true)]
async fn test_terminal起動設定_保存成功だけが購読へ通知され新値を配信する() {
    use crate::usecase::state_subscription::{
        StateSubscriptionUsecase, StateValue, SubscriptionTarget,
    };
    use crate::usecase::test_helpers::state_subscription::{FakeDelivery, RecordingOutput};
    // Given
    let repository = repository(false);
    let query = Arc::new(AppConfigUsecase::new(
        repository.clone(),
        Default::default(),
    ));
    let output = Arc::new(RecordingOutput::default());
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        output.clone(),
        crate::test_support::state_subscription::pending_read_driver(),
    )
    .with_reads(
        Arc::new(TerminalSettingsReads(query)),
        None,
        vec![],
        String::new(),
    );
    let usecase = AppConfigUsecase::new(repository.clone(), Default::default())
        .with_state_publisher(subscriptions.clone());
    let target = SubscriptionTarget::TerminalStartupCommand;
    subscriptions.open_client("settings".into()).unwrap();
    subscriptions
        .start_subscription("settings", &target, &FakeDelivery)
        .await
        .unwrap();
    assert!(
        matches!(output.initial_values.lock().as_slice(), [StateValue::TerminalStartupCommand(value)] if value.is_empty())
    );
    // When
    usecase
        .update_terminal_startup_command("echo saved".into())
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), output.updated.notified())
        .await
        .unwrap_or_else(|_| {
            panic!(
                "TerminalStartupCommand の更新待ち、配信件数={}, 失敗={:?}",
                output.update_values.lock().len(),
                output.failures.lock().as_slice()
            )
        });
    assert!(output.failures.lock().is_empty());
    // Then
    let values = output.update_values.lock();
    assert!(
        matches!(values.as_slice(), [StateValue::TerminalStartupCommand(value)] if value == "echo saved")
    );
    let payload = crate::adaptor::presenter::state_subscription_wire::payload(&values[0]).unwrap();
    assert!(
        matches!(payload.value, Some(crate::adaptor::presenter::client::state_payload::Value::TerminalStartupCommand(value)) if value.value.as_deref() == Some("echo saved"))
    );
    drop(values);
    let mut changes = subscriptions.changes();
    repository
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    assert!(usecase
        .update_terminal_startup_command("not saved".into())
        .is_err());
    // Then
    assert_eq!(usecase.terminal_startup_command().unwrap(), "echo saved");
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert_eq!(output.update_values.lock().len(), 1);
    subscriptions
        .stop_subscription("settings", &target, &FakeDelivery)
        .await
        .unwrap();
}

#[test]
fn test_設定の読み取り_repositoryの技術的な失敗を保持する() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};

    struct FailedReads;
    impl AppConfigRepository for FailedReads {
        fn load(&self) -> Result<AppConfig, AppConfigError> {
            Err(AppConfigError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::Transient,
                message: "read failed".into(),
            }))
        }
        fn save(&self, _: AppConfig) -> Result<(), AppConfigError> {
            panic!("読み取りでは保存しない")
        }
    }
    // Given
    let usecase = AppConfigUsecase::new(Arc::new(FailedReads), Default::default());

    // When
    let results = [
        usecase.desktop_settings().map(|_| ()),
        usecase.get_workflow_config().map(|_| ()),
        usecase.terminal_startup_command().map(|_| ()),
    ];

    // Then
    for result in results {
        assert!(
            matches!(result, Err(UsecaseError::AppConfig(AppConfigError::Technical(failure)))
            if failure.nature == TechnicalFailureNature::Transient && failure.message == "read failed")
        );
    }
}

#[test]
fn test_信用の更新_保存失敗では以前の決定が残る() {
    // Given
    let repo = repository(false);
    let app = AppConfigUsecase::new(repo.clone(), Default::default());
    app.decide_repository_trust("/repo", false).unwrap();
    repo.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    let result = app.decide_repository_trust("/repo", true);
    // Then
    assert!(result.is_err());
    assert_eq!(
        app.repository_trust("/repo").unwrap(),
        crate::domain::workflow::RepositoryTrust::Declined
    );
}

#[test]
fn test_信用の決定と取消_保存成功だけを購読に知らせる() {
    use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};
    // Given
    let repo = repository(false);
    let subscriptions = StateSubscriptionUsecase::new_with_output(
        Arc::new(crate::usecase::test_helpers::state_subscription::RecordingOutput::default()),
        crate::test_support::state_subscription::pending_read_driver(),
    );
    let mut changes = subscriptions.changes();
    let app =
        AppConfigUsecase::new(repo.clone(), Default::default()).with_state_publisher(subscriptions);
    for trusted in [true, false] {
        // When
        app.decide_repository_trust("/repo", trusted).unwrap();
        // Then
        assert!(matches!(
            changes.try_recv(),
            Ok(StateChangeSource::WorkflowDefinitions)
        ));
    }
    assert!(app.decide_repository_trust("/other", true).is_err());
    // Given
    repo.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    assert!(app.decide_repository_trust("/repo", true).is_err());
    // Then
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}
