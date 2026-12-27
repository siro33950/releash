use crate::state_subscription_reads::Fixture as StateReadsFixture;
use futures_util::StreamExt;
use releashd::test_support::integration::fixtures::fixtures_infrastructure_state_subscription_start_read as start_read;
use releashd::test_support::integration::fixtures::fixtures_infrastructure_state_subscription_stop_read as stop_read;
use releashd::test_support::integration::subscriptions::same;
use releashd::test_support::integration::subscriptions::Event;
use releashd::test_support::integration::subscriptions::StateChangeSource;
use releashd::test_support::integration::subscriptions::StateSubscriptionEvent;
use releashd::test_support::integration::subscriptions::StateValue;
use releashd::test_support::integration::subscriptions::SubscriptionTarget;
use releashd::test_support::integration::subscriptions::WatchRequirement;
use std::sync::Arc;

#[tokio::test]
pub async fn test_workspaces購読_最後の停止と切断で実際のgit監視を解放する() {
    for disconnect in [false, true] {
        // Given
        let fixture = StateReadsFixture::new();
        let repository = fixture.repository_state.clone();
        let files =
            Arc::new(releashd::test_support::integration::platform::SubscriptionFiles::default());
        let usecase = fixture.subscriptions.clone().with_reads(
            Arc::new(fixture.reads.clone()),
            Some(Arc::new(
                releashd::test_support::integration::platform::WatcherUsecase::new(
                    Some(repository.clone()),
                    files.clone(),
                ),
            )),
            vec![],
            String::new(),
        );
        let first = usecase.open("first".into()).unwrap();
        let second = usecase.open("second".into()).unwrap();
        start_read(&usecase, "first", "workspaces").await.unwrap();
        start_read(&usecase, "second", "workspaces").await.unwrap();
        let requirement = WatchRequirement::Git(fixture.path.clone());
        let id = usecase.test_watches()[&requirement];
        let snapshot = repository.get_snapshot(&fixture.path).unwrap();
        assert_eq!(usecase.test_watches().len(), 1);
        // When / Then
        stop_read(&usecase, "first", "workspaces").await.unwrap();
        assert_eq!(usecase.test_watches()[&requirement], id);
        assert!(Arc::ptr_eq(
            &snapshot,
            &repository.get_snapshot(&fixture.path).unwrap()
        ));
        if !disconnect {
            stop_read(&usecase, "second", "workspaces").await.unwrap();
        }
        drop(second);
        assert!(usecase.test_watches().is_empty());
        assert_eq!(usecase.test_worker_count(), 0);
        assert!(!repository.stop_watching(id).unwrap());
        assert!(!Arc::ptr_eq(
            &snapshot,
            &repository.get_snapshot(&fixture.path).unwrap()
        ));
        assert!(files.active.lock().unwrap().is_empty());
        drop(first);
    }
}
#[tokio::test]
pub async fn test_review_threads購読_comment操作で再配信し最後の停止でfile監視を解放する() {
    // Given
    let fixture = StateReadsFixture::new();
    let files =
        Arc::new(releashd::test_support::integration::platform::SubscriptionFiles::default());
    let usecase = fixture.subscriptions.clone().with_reads(
        Arc::new(fixture.reads.clone()),
        Some(Arc::new(
            releashd::test_support::integration::platform::WatcherUsecase::new(
                Some(fixture.repository_state.clone()),
                files.clone(),
            ),
        )),
        vec![],
        String::new(),
    );
    let mut stream = Box::pin(usecase.open("client".into()).unwrap());
    next_event(&mut stream, "review-threads initial event, no events yet").await;
    let target = SubscriptionTarget::from_parts("review-threads", &[&fixture.path, "head"])
        .unwrap()
        .to_string();
    // When
    start_read(&usecase, "client", &target).await.unwrap();
    // Then
    let mut stream = stream.filter(|event| {
        std::future::ready(!matches!(
            event,
            StateSubscriptionEvent::Bookmark | StateSubscriptionEvent::Item(_, Event::Bookmark(_))
        ))
    });
    assert!(
        matches!(next_event(&mut stream, "review-threads snapshot after subscription, no snapshot yet").await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if same(&value, StateValue::ThreadExcerpts(vec![])))
    );

    let requirement = WatchRequirement::Files(
        fixture
            .reads
            .review_comments_dir
            .to_string_lossy()
            .into_owned(),
        StateChangeSource::ReviewComments(None),
    );
    assert!(usecase.test_watches().contains_key(&requirement));
    let thread = fixture
        .reads
        .comments
        .create_thread(
            &fixture.reads.data_dir,
            &fixture.path,
            releashd::test_support::integration::platform::ReviewActor::human(),
            releashd::test_support::integration::platform::ReviewTarget {
                file_path: None,
                line_number: None,
                end_line: None,
                side: None,
                end_side: None,
            },
            "subscription comment".into(),
            Default::default(),
        )
        .unwrap();
    assert!(
        matches!(next_event(&mut stream, "review-threads change after creation, last snapshot empty").await, Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, value))) if same(&value, StateValue::ThreadExcerpts(vec![(thread, Ok(vec![]))])))
    );
    stop_read(&usecase, "client", &target).await.unwrap();
    assert!(usecase.test_watches().is_empty());
    assert_eq!(usecase.test_worker_count(), 0);
    assert!(files.active.lock().unwrap().is_empty());
}

#[tokio::test]
pub async fn test_ファイルthread購読_作成した行の側を変更配信と再購読で保持する() {
    use releashd::test_support::integration::platform::{
        ReviewActor, ReviewLineSide, ReviewTarget,
    };
    // Given
    let fixture = StateReadsFixture::new();
    let usecase = fixture.subscriptions.clone().with_reads(
        Arc::new(fixture.reads.clone()),
        None,
        vec![],
        String::new(),
    );
    let mut stream = Box::pin(usecase.open("client".into()).unwrap());
    next_event(&mut stream, "file threads initial event, no events yet").await;
    let target = SubscriptionTarget::FileThreads("repository".into(), "file.rs".into()).to_string();
    start_read(&usecase, "client", &target).await.unwrap();
    assert!(
        matches!(next_event(&mut stream, "file threads snapshot after subscription, no snapshot yet").await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if same(&value, StateValue::FileThreads(vec![])))
    );
    next_event(&mut stream, "file threads bookmark after empty snapshot").await;
    // When
    let thread = fixture
        .reads
        .comments
        .create_thread(
            &fixture.reads.data_dir,
            "repository",
            ReviewActor::human(),
            ReviewTarget {
                file_path: Some("file.rs".into()),
                line_number: Some(2),
                end_line: Some(2),
                side: Some(ReviewLineSide::Deletions),
                end_side: Some(ReviewLineSide::Deletions),
            },
            "deleted b".into(),
            Default::default(),
        )
        .unwrap();
    // Then
    assert!(
        matches!(next_event(&mut stream, "file threads change after creation, last snapshot empty").await, Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, value))) if same(&value, StateValue::FileThreads(vec![thread.clone().into()])))
    );
    stop_read(&usecase, "client", &target).await.unwrap();
    // When
    start_read(&usecase, "client", &target).await.unwrap();
    // Then
    assert!(
        matches!(next_event(&mut stream, "file threads snapshot after resubscription, last event was creation").await, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(_, value))) if same(&value, StateValue::FileThreads(vec![thread.into()])))
    );
    stop_read(&usecase, "client", &target).await.unwrap();
}

async fn next_event<S: futures_util::Stream + Unpin>(
    stream: &mut S,
    condition: &str,
) -> Option<S::Item> {
    tokio::time::timeout(std::time::Duration::from_secs(30), stream.next())
        .await
        .expect(condition)
}
