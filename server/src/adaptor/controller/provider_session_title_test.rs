use super::*;
use crate::usecase::agent_session::provider_session_title_ingestion::provider_session_title_ingestion_tests::{
    session, FixedTitleGateway, RecordingNotifier, RecordingRepository,
};
use futures_util::StreamExt;
use std::sync::atomic::Ordering;

fn usecase(
    repository: Arc<RecordingRepository>,
    gateway: Arc<FixedTitleGateway>,
    notifier: Arc<RecordingNotifier>,
) -> Arc<ProviderSessionTitleIngestionUsecase> {
    Arc::new(ProviderSessionTitleIngestionUsecase::new(
        repository,
        gateway,
        notifier.subscriptions.clone(),
    ))
}

#[tokio::test(start_paused = true)]
async fn test_providerタイトル入口_一覧の一時失敗は次の周期を待たずに再試行する() {
    // Given
    let repository = Arc::new(RecordingRepository::new(vec![session(
        "queued",
        "provider-queued",
        None,
    )]));
    *repository.list_failures.lock().unwrap() = usize::MAX;
    let gateway = Arc::new(FixedTitleGateway::new([]));
    let notifier = Arc::new(RecordingNotifier::default());
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    // When
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        run(
            retrying,
            usecase(repository.clone(), gateway, notifier),
            Box::pin(
                crate::infrastructure::timer::ticks(std::time::Duration::from_secs(20)).take(3),
            ),
        ),
    )
    .await
    .unwrap_err();
    // Then
    assert!(repository.list_calls.load(Ordering::SeqCst) > 1);
    assert!(store.records("*").is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_providerタイトル入口_やり直さない失敗の対象は次の周期で取り直さない() {
    // Given
    let repository = Arc::new(RecordingRepository::new(vec![
        session("broken", "provider-broken", None),
        session("fine", "provider-fine", None),
    ]));
    let gateway = Arc::new(FixedTitleGateway::new([
        (
            "provider-broken",
            Err(crate::domain::agent_session::ProviderSessionTitleGatewayError::Corrupt),
        ),
        ("provider-fine", Ok(None)),
    ]));
    let notifier = Arc::new(RecordingNotifier::default());
    let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
    // When
    run(
        retrying,
        usecase(repository.clone(), gateway.clone(), notifier),
        Box::pin(crate::infrastructure::timer::ticks(std::time::Duration::from_secs(20)).take(3)),
    )
    .await;
    gateway.wait_for_reads("provider-fine", 3).await;
    // Then
    assert_eq!(repository.list_calls.load(Ordering::SeqCst), 3);
    assert_eq!(gateway.read_count("provider-broken"), 1);
    assert_eq!(gateway.read_count("provider-fine"), 3);
    assert!(store.records("*").is_empty());
}

use crate::domain::agent_session::repository::AgentSessionRepositoryError;
#[tokio::test(start_paused = true)]
async fn test_provider_title入口_開始の一時失敗と対象の分類別再試行を行う() {
    // Given
    for failure in [
        AgentSessionRepositoryError::Unavailable,
        AgentSessionRepositoryError::Conflict,
    ] {
        let repository = Arc::new(RecordingRepository::new(vec![session(
            "queued",
            "provider-queued",
            None,
        )]));
        *repository.list_failures.lock().unwrap() = 2;
        *repository.save_failures.lock().unwrap() = vec![failure.clone(), failure.clone()];
        let gateway = Arc::new(FixedTitleGateway::new([(
            "provider-queued",
            Ok(Some("title")),
        )]));
        let notifier = Arc::new(RecordingNotifier::default());
        let usecase = Arc::new(ProviderSessionTitleIngestionUsecase::new(
            repository.clone(),
            gateway.clone(),
            notifier.subscriptions.clone(),
        ));
        let (retrying, store) = crate::test_support::retry::test_retrying_with_store();
        let mut changes = notifier.subscriptions.changes();
        // When
        run(retrying, usecase, futures_util::stream::iter([()])).await;
        let change = tokio::time::timeout(std::time::Duration::from_secs(1), changes.recv())
            .await
            .unwrap_or_else(|_| {
                panic!(
                    "queued の保存通知を待機中に期限切れ: 保存済み={:?}, 読取回数={}",
                    repository.saved_titles.lock().unwrap(),
                    gateway.read_count("provider-queued")
                )
            })
            .unwrap();
        // Then
        assert_eq!(
            change,
            crate::usecase::state_subscription::StateChangeSource::Worktree("/repo/queued".into())
        );
        assert_eq!(repository.list_calls.load(Ordering::SeqCst), 3);
        let expected_reads = if failure == AgentSessionRepositoryError::Conflict {
            3
        } else {
            1
        };
        assert_eq!(repository.find_calls.load(Ordering::SeqCst), expected_reads);
        assert_eq!(gateway.read_count("provider-queued"), expected_reads);
        assert_eq!(repository.saved_titles.lock().unwrap().len(), 1);
        let records = store.records("queued");
        assert!(records.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn test_provider_session_title_ingestion_読み取り失敗で他sessionの処理を止めない() {
    // Given
    use crate::domain::agent_session::ProviderSessionTitleGatewayError;
    let repository = Arc::new(RecordingRepository::new(vec![
        session("failed", "provider-failed", None),
        session("continued", "provider-continued", None),
    ]));
    let gateway = Arc::new(FixedTitleGateway::new([
        (
            "provider-failed",
            Err(ProviderSessionTitleGatewayError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Transient,
                    message: "unavailable".into(),
                },
            )),
        ),
        ("provider-continued", Ok(Some("Available title"))),
    ]));
    let notifier = Arc::new(RecordingNotifier::default());
    let (retrying, _) = crate::test_support::retry::test_retrying_with_store();
    let mut changes = notifier.subscriptions.changes();
    // When
    run(
        retrying,
        usecase(repository.clone(), gateway.clone(), notifier.clone()),
        futures_util::stream::iter([()]),
    )
    .await;
    gateway.wait_for_reads("provider-failed", 1).await;
    let change = tokio::time::timeout(std::time::Duration::from_secs(1), changes.recv())
        .await
        .unwrap_or_else(|_| {
            panic!(
                "continued の保存通知を待機中に期限切れ: 保存済み={:?}, 読取回数={}",
                repository.saved_titles.lock().unwrap(),
                gateway.read_count("provider-continued")
            )
        })
        .unwrap();
    // Then
    assert_eq!(
        change,
        crate::usecase::state_subscription::StateChangeSource::Worktree("/repo/continued".into())
    );
    assert_eq!(
        repository.saved_titles.lock().unwrap().as_slice(),
        &[("continued".to_string(), "Available title".to_string())]
    );
    assert_eq!(
        notifier.worktrees.lock().unwrap().as_slice(),
        &["/repo/continued".to_string()]
    );
}
