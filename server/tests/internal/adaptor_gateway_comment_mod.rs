pub(crate) mod tests {

    use releashd::test_support::integration::platform::Deadline;
    use releashd::test_support::integration::platform::OperationContext;
    use releashd::test_support::integration::platform::OperationStopped;

    use releashd::test_support::integration::platform::acquire_worktree_file_lock;
    use releashd::test_support::integration::platform::find_review_threads_by_ids;
    use releashd::test_support::integration::platform::lock_file;
    use releashd::test_support::integration::platform::state_file;
    use releashd::test_support::integration::platform::FileReviewEventStore;
    use releashd::test_support::integration::platform::ReviewActor;
    use releashd::test_support::integration::platform::ReviewError;
    use releashd::test_support::integration::platform::ReviewTarget;
    use releashd::test_support::integration::platform::SystemReviewClock;
    use releashd::test_support::integration::platform::UuidReviewIdGenerator;
    use std::time::Duration;
    use std::time::Instant;

    use releashd::test_support::integration::platform::ReviewCommentUsecase;
    use releashd::test_support::integration::platform::ReviewThreadState;
    use releashd::test_support::integration::platform::MAX_REVIEW_TEXT_BYTES;
    use releashd::test_support::integration::workspace::WorkspaceIdentity;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::sync::Barrier;
    use tempfile::TempDir;

    fn usecase(store: Arc<FileReviewEventStore>) -> ReviewCommentUsecase {
        ReviewCommentUsecase::new(
            store,
            Arc::new(SystemReviewClock),
            Arc::new(UuidReviewIdGenerator),
        )
    }

    fn target() -> ReviewTarget {
        ReviewTarget {
            file_path: None,
            line_number: None,
            end_line: None,
            side: None,
            end_side: None,
        }
    }

    fn agent(session_id: &str) -> ReviewActor {
        ReviewActor::provider_agent("codex".to_string(), Some(session_id.to_string()))
    }

    #[test]
    pub fn test_thread取得_指定workspaceのidを要求順で復元する() {
        // Given
        let dir = TempDir::new().unwrap();
        let comments = usecase(Arc::new(FileReviewEventStore::default()));
        let first = comments
            .create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target(),
                "first".into(),
                Default::default(),
            )
            .unwrap();
        let second = comments
            .create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target(),
                "second".into(),
                Default::default(),
            )
            .unwrap();
        std::fs::write(dir.path().join("releash.toml"), "invalid config").unwrap();
        std::fs::write(state_file(dir.path(), "other"), "{not-json").unwrap();

        // When
        let threads = find_review_threads_by_ids(
            dir.path(),
            &WorkspaceIdentity::new("wt"),
            &[second.id.clone(), first.id.clone(), second.id.clone()],
        )
        .unwrap();

        // Then
        assert_eq!(threads, vec![second.clone(), first, second]);
    }

    #[test]
    pub fn test_thread取得_別workspaceだけに存在するidはnotfound() {
        // Given
        let dir = TempDir::new().unwrap();
        let comments = usecase(Arc::new(FileReviewEventStore::default()));
        let thread = comments
            .create_thread(
                dir.path(),
                "other",
                ReviewActor::human(),
                target(),
                "body".into(),
                Default::default(),
            )
            .unwrap();

        // When
        let result =
            find_review_threads_by_ids(dir.path(), &WorkspaceIdentity::new("wt"), &[thread.id]);

        // Then
        assert!(matches!(result, Err(ReviewError::NotFound(_))));
    }

    #[test]
    pub fn test_thread取得_空の要求は保存データを読まず空を返す() {
        // Given
        let dir = TempDir::new().unwrap();
        let file = state_file(dir.path(), "wt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{not-json").unwrap();

        // When
        let threads =
            find_review_threads_by_ids(dir.path(), &WorkspaceIdentity::new("wt"), &[]).unwrap();

        // Then
        assert!(threads.is_empty());
    }

    #[test]
    pub fn test_thread取得_壊れた保存データはserializeを返す() {
        // Given
        let dir = TempDir::new().unwrap();
        let file = state_file(dir.path(), "wt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "{not-json").unwrap();

        // When
        let result = find_review_threads_by_ids(
            dir.path(),
            &WorkspaceIdentity::new("wt"),
            &["requested".into()],
        );

        // Then
        assert!(matches!(result, Err(ReviewError::Serialize(_))));
    }

    #[test]
    pub fn test_thread取得_読めない保存データはioを返す() {
        // Given
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(state_file(dir.path(), "wt")).unwrap();

        // When
        let result = find_review_threads_by_ids(
            dir.path(),
            &WorkspaceIdentity::new("wt"),
            &["requested".into()],
        );

        // Then
        assert!(matches!(result, Err(ReviewError::Io(_))));
    }

    #[test]
    pub fn test_thread保存_小数秒の時刻を読み戻しても保持する() {
        use releashd::test_support::integration::platform::ReviewClock;

        struct Clock;
        impl ReviewClock for Clock {
            fn now(&self) -> f64 {
                1_792_026_000.000_002_1
            }
        }
        // Given
        let dir = TempDir::new().unwrap();
        let comments = ReviewCommentUsecase::new(
            Arc::new(FileReviewEventStore::default()),
            Arc::new(Clock),
            Arc::new(UuidReviewIdGenerator),
        );
        // When
        let created = comments
            .create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target(),
                "A".into(),
                Default::default(),
            )
            .unwrap();
        let loaded = comments.get_thread(dir.path(), "wt", &created.id).unwrap();
        // Then
        assert_eq!(loaded, created);
    }

    #[test]
    pub fn test_スレッド一覧_未作成なら空を返す() {
        // Given
        let dir = TempDir::new().unwrap();
        let store = Arc::new(FileReviewEventStore::default());

        // When
        let threads = usecase(store)
            .list_threads(dir.path(), "wt", None, ReviewActor::human())
            .unwrap();

        // Then
        assert!(threads.is_empty());
    }

    #[test]
    pub fn test_スレッド作成_壊れた記録を上書きせず解析エラーを返す() {
        // Given
        let dir = TempDir::new().unwrap();
        let file = state_file(dir.path(), "wt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{not-json").unwrap();
        let store = Arc::new(FileReviewEventStore::default());

        // When
        let result = usecase(store).create_thread(
            dir.path(),
            "wt",
            ReviewActor::human(),
            target(),
            "A".to_string(),
            Default::default(),
        );

        // Then
        assert!(matches!(result, Err(ReviewError::Serialize(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{not-json");
    }

    #[test]
    pub fn test_スレッド保存_末尾の名前が同じ作業場所を区別する() {
        // Given
        let dir = TempDir::new().unwrap();
        let parent_a = TempDir::new().unwrap();
        let parent_b = TempDir::new().unwrap();
        let wt_a = parent_a.path().join("repo");
        let wt_b = parent_b.path().join("repo");
        std::fs::create_dir(&wt_a).unwrap();
        std::fs::create_dir(&wt_b).unwrap();
        let store = Arc::new(FileReviewEventStore::default());
        let usecase = usecase(store);

        // When
        usecase
            .create_thread(
                dir.path(),
                &wt_a.to_string_lossy(),
                ReviewActor::human(),
                target(),
                "A".to_string(),
                Default::default(),
            )
            .unwrap();

        // Then
        assert!(usecase
            .list_threads(
                dir.path(),
                &wt_b.to_string_lossy(),
                None,
                ReviewActor::human()
            )
            .unwrap()
            .is_empty());
    }

    #[test]
    pub fn test_コメントの排他_既存のロックファイルを解放後も残す() {
        // Given
        let dir = TempDir::new().unwrap();
        let lock = lock_file(dir.path(), "wt");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        std::fs::write(&lock, "").unwrap();

        // When
        let guard = acquire_worktree_file_lock(dir.path(), "wt").unwrap();
        // Then
        assert!(lock.exists());
        drop(guard);
        assert!(lock.exists());
    }

    #[test]
    pub fn test_コメント保存_並行追記を両方残し解決は一度だけ許す() {
        use releashd::test_support::integration::platform::MetadataValue::Text;
        // Given
        let dir = TempDir::new().unwrap();
        let first_store = Arc::new(FileReviewEventStore::default());
        let first_usecase = usecase(first_store);
        let thread = first_usecase
            .create_thread(
                dir.path(),
                "wt",
                agent("s1"),
                target(),
                "Claim".to_string(),
                Default::default(),
            )
            .unwrap();

        // When
        let mut handles = Vec::new();
        for content in ["A", "B"] {
            let path = dir.path().to_path_buf();
            let thread_id = thread.id.clone();
            handles.push(std::thread::spawn(move || {
                let store = Arc::new(FileReviewEventStore::default());
                usecase(store)
                    .append_comment(
                        &path,
                        "wt",
                        agent(content),
                        &thread_id,
                        content.to_string(),
                        [(content.to_owned(), Text(content.to_owned()))]
                            .into_iter()
                            .collect(),
                    )
                    .unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }

        let current = first_usecase
            .get_thread(dir.path(), "wt", &thread.id)
            .unwrap();
        // Then
        assert_eq!(current.comments.len(), 3);
        assert_eq!(
            current.metadata.iter().collect::<Vec<_>>(),
            [("A", &Text("A".into())), ("B", &Text("B".into()))]
        );

        // When
        let resolved = usecase(Arc::new(FileReviewEventStore::default()))
            .resolve_thread(
                dir.path(),
                "wt",
                agent("s2"),
                &thread.id,
                "accepted".to_string(),
                "done".to_string(),
            )
            .unwrap();

        let second = usecase(Arc::new(FileReviewEventStore::default())).resolve_thread(
            dir.path(),
            "wt",
            ReviewActor::human(),
            &thread.id,
            "accepted".to_string(),
            "again".to_string(),
        );
        // Then
        assert_eq!(resolved.state, ReviewThreadState::Resolved);
        assert!(matches!(second, Err(ReviewError::AlreadyResolved(_))));
    }

    #[test]
    pub fn test_コメント読取_並行書込中も一覧と詳細で件数が後退しない() {
        // Given
        let dir = TempDir::new().unwrap();
        let initial_usecase = usecase(Arc::new(FileReviewEventStore::default()));
        let thread = initial_usecase
            .create_thread(
                dir.path(),
                "wt",
                agent("s1"),
                target(),
                "Claim".to_string(),
                Default::default(),
            )
            .unwrap();
        let app_data_dir = dir.path().to_path_buf();
        let thread_id = thread.id.clone();
        let start = Arc::new(Barrier::new(2));

        let (observed, first_read) = std::sync::mpsc::channel();
        let writer_start = Arc::clone(&start);

        // When
        let writer = std::thread::spawn(move || {
            writer_start.wait();
            for index in 0..30 {
                usecase(Arc::new(FileReviewEventStore::default()))
                    .append_comment(
                        &app_data_dir,
                        "wt",
                        agent(&format!("writer-{index}")),
                        &thread_id,
                        format!("comment-{index}"),
                        Default::default(),
                    )
                    .unwrap();
                if index == 0 {
                    first_read
                        .recv_timeout(Duration::from_secs(5))
                        .expect("first comment written but reader has not observed it");
                }
            }
        });

        let reader_usecase = usecase(Arc::new(FileReviewEventStore::default()));
        let mut last_list_count = 1;
        let mut last_get_count = 1;
        let mut observed_concurrent_write = false;
        start.wait();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !writer.is_finished() {
            assert!(Instant::now() < deadline, "waiting for 30 writes, writer unfinished, list={last_list_count}, detail={last_get_count}, first read acknowledged={observed_concurrent_write}");
            let threads = reader_usecase
                .list_threads(dir.path(), "wt", None, ReviewActor::human())
                .unwrap();
            assert_eq!(threads.len(), 1);
            let list_count = threads[0].comments.len();
            assert!(
                list_count >= last_list_count,
                "list observed comment count rollback: {last_list_count} -> {list_count}"
            );
            last_list_count = list_count;

            let got = reader_usecase
                .get_thread(dir.path(), "wt", &thread.id)
                .unwrap();
            let get_count = got.comments.len();
            assert!(
                get_count >= last_get_count,
                "get observed comment count rollback: {last_get_count} -> {get_count}"
            );
            if get_count > 1 && !observed_concurrent_write {
                observed.send(()).unwrap();
                observed_concurrent_write = true;
            }
            last_get_count = get_count;
            std::thread::yield_now();
        }

        // Then
        writer.join().unwrap();
        assert!(observed_concurrent_write);
        let final_thread = reader_usecase
            .get_thread(dir.path(), "wt", &thread.id)
            .unwrap();
        assert_eq!(final_thread.comments.len(), 31);
    }

    #[test]
    fn test_コメント変更_プロセス内とファイルのロック待ちを期限と取消で終了する() {
        for file_lock in [false, true] {
            for expire in [false, true] {
                // Given
                let dir = TempDir::new().unwrap();
                let store = Arc::new(FileReviewEventStore::default());
                let local = (!file_lock).then(|| store.test_file_lock().lock());
                let disk = file_lock.then(|| acquire_worktree_file_lock(dir.path(), "wt").unwrap());
                let token = Arc::new(tokio_util::sync::CancellationToken::new());
                let start = Instant::now();
                let deadline = start + Duration::from_millis(if file_lock { 100 } else { 50 });
                let waited = Arc::new(AtomicBool::new(false));
                let observed = waited.clone();
                let context =
                    OperationContext::new(expire.then(|| Deadline::new(deadline)), token.clone())
                        .with_test_lock_clock(start, move |now| {
                            assert!(
                                !observed.swap(true, Ordering::Relaxed),
                                "lock wait continued after stop"
                            );
                            if expire {
                                deadline
                            } else {
                                token.cancel();
                                now
                            }
                        });
                // When
                let result =
                    releashd::test_support::integration::platform::sync_scope(context, || {
                        usecase(store.clone()).create_thread(
                            dir.path(),
                            "wt",
                            agent("s1"),
                            target(),
                            "Claim".into(),
                            Default::default(),
                        )
                    });
                // Then
                assert!(waited.load(Ordering::Relaxed));
                assert!(
                    matches!(result, Err(ReviewError::Technical(error)) if error == if expire { OperationStopped::Expired.into() } else { OperationStopped::Cancelled.into() })
                );
                assert!(!state_file(dir.path(), "wt").try_exists().unwrap());
                drop((local, disk));
                assert!(acquire_worktree_file_lock(dir.path(), "wt").is_ok());
            }
        }
    }

    #[test]
    pub fn test_comment資源期限_親が無期限でも長い期限でも十秒で終了する() {
        for parent_deadline in [false, true] {
            // Given
            let dir = TempDir::new().unwrap();
            let guard = acquire_worktree_file_lock(dir.path(), "wt").unwrap();
            let start = Instant::now();
            let context = OperationContext::new(
                parent_deadline.then(|| Deadline::new(start + Duration::from_secs(30))),
                Arc::new(tokio_util::sync::CancellationToken::new()),
            )
            .with_test_lock_clock(start, move |now| {
                assert_eq!(
                    releashd::test_support::integration::platform::current().remaining(start),
                    Some(Duration::from_secs(10))
                );
                assert_eq!(
                    now, start,
                    "lock still waiting at ten seconds, parent_deadline={parent_deadline}"
                );
                start + Duration::from_secs(10)
            });
            // When
            let result = releashd::test_support::integration::platform::sync_scope(context, || {
                acquire_worktree_file_lock(dir.path(), "wt")
            });
            // Then
            assert!(matches!(result, Err(ReviewError::Technical(releashd::test_support::integration::platform::TechnicalFailure {
nature: releashd::test_support::integration::platform::TechnicalFailureNature::TimedOut,..}))));
            drop(guard);
            assert!(acquire_worktree_file_lock(dir.path(), "wt").is_ok());
        }
    }

    #[test]
    pub fn test_スレッド読取_プロセス内とファイルの書込ロックを待たず一覧と詳細を返す() {
        // Given
        for file_lock in [false, true] {
            let dir = TempDir::new().unwrap();
            let store = Arc::new(FileReviewEventStore::default());
            let thread = usecase(Arc::clone(&store))
                .create_thread(
                    dir.path(),
                    "wt",
                    agent("s1"),
                    target(),
                    "Claim".to_string(),
                    Default::default(),
                )
                .unwrap();
            let in_process = (!file_lock).then(|| store.test_file_lock().lock());
            let on_disk = file_lock.then(|| acquire_worktree_file_lock(dir.path(), "wt").unwrap());
            // When
            let reader = usecase(store.clone());
            let (sent, received) = std::sync::mpsc::channel();
            let path = dir.path().to_path_buf();
            let id = thread.id.clone();
            let worker = std::thread::spawn(move || {
                let threads = reader
                    .list_threads(&path, "wt", None, ReviewActor::human())
                    .unwrap();
                let got = reader.get_thread(&path, "wt", &id).unwrap();
                sent.send((threads.len(), got.id)).unwrap();
            });
            let result = received.recv_timeout(Duration::from_secs(2));
            drop((in_process, on_disk));
            worker.join().unwrap();
            // Then
            assert_eq!(
                result.unwrap_or_else(|error| panic!(
                    "expected list and detail with file_lock={file_lock}, last receive={error}"
                )),
                (1, thread.id)
            );
        }
    }

    #[test]
    pub fn test_スレッド作成_上限超過またはnulを含む本文では保存ファイルを作らない() {
        // Given
        for content in [
            "a".repeat(MAX_REVIEW_TEXT_BYTES + 1),
            "bad\0content".to_string(),
        ] {
            let dir = TempDir::new().unwrap();
            let store = Arc::new(FileReviewEventStore::default());
            // When

            let result = usecase(store).create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target(),
                content,
                Default::default(),
            );

            // Then
            assert!(matches!(result, Err(ReviewError::InvalidInput(_))));
            assert!(!state_file(dir.path(), "wt").exists());
        }
    }

    #[test]
    pub fn test_スレッド作成_不正なパスと行範囲では記録を作らない() {
        // Given
        let dir = TempDir::new().unwrap();
        let store = Arc::new(FileReviewEventStore::default());
        let absolute_path = if cfg!(windows) {
            "C:/repo/src/main.rs"
        } else {
            "/repo/src/main.rs"
        };
        let invalid_targets = [
            ReviewTarget {
                file_path: Some(absolute_path.to_string()),
                line_number: Some(1),
                end_line: None,
                side: None,
                end_side: None,
            },
            ReviewTarget {
                file_path: Some("src\\main.rs".to_string()),
                line_number: Some(1),
                end_line: None,
                side: None,
                end_side: None,
            },
            ReviewTarget {
                file_path: Some("src/main.rs\0".to_string()),
                line_number: Some(1),
                end_line: None,
                side: None,
                end_side: None,
            },
            ReviewTarget {
                file_path: Some("src/main.rs".to_string()),
                line_number: Some(0),
                end_line: None,
                side: None,
                end_side: None,
            },
            ReviewTarget {
                file_path: Some("src/main.rs".to_string()),
                line_number: Some(5),
                end_line: Some(4),
                side: None,
                end_side: None,
            },
        ];

        // When
        for target in invalid_targets {
            let result = usecase(Arc::clone(&store)).create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target,
                "Claim".to_string(),
                Default::default(),
            );

            // Then
            assert!(matches!(result, Err(ReviewError::InvalidInput(_))));
            assert!(!state_file(dir.path(), "wt").exists());
        }
    }

    #[test]
    pub fn test_コメント変更_追記と解決にnulがあると記録を変えない() {
        // Given
        let dir = TempDir::new().unwrap();
        let store = Arc::new(FileReviewEventStore::default());
        let usecase = usecase(store);
        let thread = usecase
            .create_thread(
                dir.path(),
                "wt",
                ReviewActor::human(),
                target(),
                "Claim".to_string(),
                Default::default(),
            )
            .unwrap();
        let file = state_file(dir.path(), "wt");
        let before = std::fs::read_to_string(&file).unwrap();

        // When
        let append = usecase.append_comment(
            dir.path(),
            "wt",
            ReviewActor::human(),
            &thread.id,
            "bad\0comment".to_string(),
            Default::default(),
        );
        // Then
        assert!(matches!(append, Err(ReviewError::InvalidInput(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

        let outcome = usecase.resolve_thread(
            dir.path(),
            "wt",
            ReviewActor::human(),
            &thread.id,
            "bad\0outcome".to_string(),
            "done".to_string(),
        );
        assert!(matches!(outcome, Err(ReviewError::InvalidInput(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

        let summary = usecase.resolve_thread(
            dir.path(),
            "wt",
            ReviewActor::human(),
            &thread.id,
            "accepted".to_string(),
            "bad\0summary".to_string(),
        );
        assert!(matches!(summary, Err(ReviewError::InvalidInput(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    }

    #[test]
    pub fn test_コメント保存_再書込で旧形式の投稿者のセッションを保持する() {
        // Given
        let dir = TempDir::new().unwrap();
        let file = state_file(dir.path(), "wt");
        let thread_id = "018f8f6d-0e6a-7b2c-9d10-111111111111";
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let json = r#"[
  {
    "eventType": "thread_created",
    "eventId": "event-1",
    "threadId": "__THREAD_ID__",
    "commentId": "comment-1",
    "actor": {
      "kind": "agent",
      "backendId": "codex",
      "model": "gpt-5",
      "sessionId": "legacy-session",
      "displayName": "codex/gpt-5"
    },
    "target": {
      "filePath": null,
      "lineNumber": null,
      "endLine": null
    },
    "content": "Claim",
    "at": 1.0
  }
]"#
        .replace("__THREAD_ID__", thread_id);
        std::fs::write(&file, json).unwrap();
        let store = Arc::new(FileReviewEventStore::default());

        // When
        usecase(store)
            .append_comment(
                dir.path(),
                "wt",
                agent("new-session"),
                thread_id,
                "Follow-up".to_string(),
                Default::default(),
            )
            .unwrap();

        let json = std::fs::read_to_string(file).unwrap();
        // Then
        let events: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(events[0]["actor"]["sessionId"], "legacy-session");
        assert_eq!(events[1]["actor"]["sessionId"], "new-session");
    }
}
