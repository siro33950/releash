use super::test_helpers::{Clock, Ids, Store};
use super::*;
use crate::domain::comment::{test_helpers::agent, AuthorScope, State};

#[test]
fn test_メタ情報上限_超過する作成と追記は保存せず別々の操作の合計は制限しない() {
    use crate::domain::comment::MetadataValue::{Integer, Text};
    // Given
    let usecase = ReviewCommentUsecase::new(
        Arc::new(Store::default()),
        Arc::new(Clock),
        Arc::new(Ids::default()),
    );
    let path = Path::new("/unused");
    let target = Target {
        file_path: None,
        line_number: None,
        end_line: None,
        side: None,
        end_side: None,
    };
    let actor = Author::human();
    let initial = [
        ("a".into(), Integer(1)),
        ("b".into(), Text("x".repeat(65534))),
    ]
    .into_iter()
    .collect();
    let thread = usecase
        .create_thread(
            path,
            "wt",
            actor.clone(),
            target.clone(),
            "first".into(),
            initial,
        )
        .unwrap();
    let oversize: Metadata = [
        ("a".into(), Integer(2)),
        ("c".into(), Text("x".repeat(65535))),
    ]
    .into_iter()
    .collect();
    // When
    let create = usecase.create_thread(
        path,
        "wt",
        actor.clone(),
        target,
        "second".into(),
        oversize.clone(),
    );
    let append = usecase.append_comment(
        path,
        "wt",
        actor.clone(),
        &thread.id,
        "reply".into(),
        oversize,
    );
    let threads = usecase
        .list_threads(path, "wt", None, actor.clone())
        .unwrap();
    let valid = usecase.append_comment(
        path,
        "wt",
        actor,
        &thread.id,
        "reply".into(),
        [("c".into(), Integer(3))].into_iter().collect(),
    );
    // Then
    assert!(matches!(create, Err(Error::InvalidInput(_))));
    assert!(matches!(append, Err(Error::InvalidInput(_))));
    assert_eq!(threads, [thread]);
    assert_eq!(valid.unwrap().metadata.iter().count(), 3);
}

#[derive(Default)]
struct SequentialClock(std::sync::atomic::AtomicU32);

impl ReviewClock for SequentialClock {
    fn now(&self) -> f64 {
        f64::from(self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1)
    }
}

fn usecase() -> ReviewCommentUsecase {
    ReviewCommentUsecase::new(
        Arc::new(Store::default()),
        Arc::new(SequentialClock::default()),
        Arc::new(Ids::default()),
    )
}

#[test]
fn test_コメント変更_成功した操作だけ購読口へ通知する() {
    use crate::usecase::state_subscription::StateChangeSource;
    // Given
    let subscriptions = crate::test_support::state_subscription::test_subscriptions();
    let mut changes = subscriptions.changes();
    let usecase = usecase().with_subscriptions(subscriptions);
    let dir = Path::new("/unused");
    // When
    let thread = usecase
        .create_thread(
            dir,
            "repository",
            Author::human(),
            target(),
            "first".into(),
            Default::default(),
        )
        .unwrap();
    usecase
        .append_comment(
            dir,
            "repository",
            Author::human(),
            &thread.id,
            "second".into(),
            Default::default(),
        )
        .unwrap();
    usecase
        .resolve_thread(
            dir,
            "repository",
            Author::human(),
            &thread.id,
            "done".into(),
            "summary".into(),
        )
        .unwrap();
    assert!(usecase
        .append_comment(
            dir,
            "repository",
            Author::human(),
            &thread.id,
            "late".into(),
            Default::default()
        )
        .is_err());
    // Then
    for _ in 0..3 {
        assert_eq!(
            changes.try_recv().unwrap(),
            StateChangeSource::ReviewComments(Some("repository".into()))
        );
    }
    assert!(changes.try_recv().is_err());
}

fn target() -> Target {
    Target {
        file_path: None,
        line_number: None,
        end_line: None,
        side: None,
        end_side: None,
    }
}

fn file_target(file_path: &str, line_number: u32) -> Target {
    Target {
        file_path: Some(file_path.to_string()),
        line_number: Some(line_number),
        end_line: None,
        side: None,
        end_side: None,
    }
}

#[test]
fn test_スレッド履歴_作成と追記と解決を順に保存する() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let thread = usecase
        .create_thread(
            dir,
            "wt",
            Author::human(),
            target(),
            "Claim".to_string(),
            Default::default(),
        )
        // Then
        .unwrap();
    assert_eq!(thread.state, State::Open);
    assert_eq!(thread.comments.len(), 1);

    let appended = usecase
        .append_comment(
            dir,
            "wt",
            Author::human(),
            &thread.id,
            "Follow-up".to_string(),
            Default::default(),
        )
        .unwrap();
    assert_eq!(appended.comments.len(), 2);

    let resolved = usecase
        .resolve_thread(
            dir,
            "wt",
            Author::human(),
            &thread.id,
            "accepted".to_string(),
            "done".to_string(),
        )
        .unwrap();
    assert_eq!(resolved.state, State::Resolved);

    let history = usecase.history(dir, "wt", &thread.id).unwrap();
    assert_eq!(history.len(), 3);
}

#[test]
fn test_スレッド作成_空白だけの本文は保存しない() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let result = usecase.create_thread(
        dir,
        "wt",
        Author::human(),
        target(),
        " ".to_string(),
        Default::default(),
    );

    // Then
    assert!(matches!(result, Err(Error::InvalidInput(_))));
    assert!(usecase
        .list_threads(dir, "wt", None, Author::human())
        .unwrap()
        .is_empty());
}

#[test]
fn test_コメント変更_ヌル文字を含む入力は履歴に残さない() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let create = usecase.create_thread(
        dir,
        "wt",
        Author::human(),
        target(),
        "bad\0content".to_string(),
        Default::default(),
    );
    // Then
    assert!(matches!(create, Err(Error::InvalidInput(_))));
    assert!(usecase
        .list_threads(dir, "wt", None, Author::human())
        .unwrap()
        .is_empty());

    let thread = usecase
        .create_thread(
            dir,
            "wt",
            Author::human(),
            target(),
            "Claim".to_string(),
            Default::default(),
        )
        .unwrap();
    let append = usecase.append_comment(
        dir,
        "wt",
        Author::human(),
        &thread.id,
        "bad\0comment".to_string(),
        Default::default(),
    );
    assert!(matches!(append, Err(Error::InvalidInput(_))));

    let outcome = usecase.resolve_thread(
        dir,
        "wt",
        Author::human(),
        &thread.id,
        "bad\0outcome".to_string(),
        "done".to_string(),
    );
    assert!(matches!(outcome, Err(Error::InvalidInput(_))));

    let summary = usecase.resolve_thread(
        dir,
        "wt",
        Author::human(),
        &thread.id,
        "accepted".to_string(),
        "bad\0summary".to_string(),
    );
    assert!(matches!(summary, Err(Error::InvalidInput(_))));

    let history = usecase.history(dir, "wt", &thread.id).unwrap();
    assert_eq!(history.len(), 1);
}

#[test]
fn test_コメント追記_存在しない場合と解決済みの場合を区別して拒否する() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let missing = usecase.append_comment(
        dir,
        "wt",
        Author::human(),
        "missing-thread",
        "Comment".to_string(),
        Default::default(),
    );
    // Then
    assert!(matches!(missing, Err(Error::NotFound(_))));

    let thread = usecase
        .create_thread(
            dir,
            "wt",
            Author::human(),
            target(),
            "Claim".to_string(),
            Default::default(),
        )
        .unwrap();
    usecase
        .resolve_thread(
            dir,
            "wt",
            Author::human(),
            &thread.id,
            "accepted".to_string(),
            "done".to_string(),
        )
        .unwrap();

    let late = usecase.append_comment(
        dir,
        "wt",
        Author::human(),
        &thread.id,
        "Late".to_string(),
        Default::default(),
    );
    assert!(matches!(late, Err(Error::AlreadyResolved(_))));
}

#[test]
fn test_スレッド解決_存在しない場合と解決済みの場合を区別して拒否する() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let missing = usecase.resolve_thread(
        dir,
        "wt",
        Author::human(),
        "missing-thread",
        "accepted".to_string(),
        "done".to_string(),
    );
    // Then
    assert!(matches!(missing, Err(Error::NotFound(_))));

    let thread = usecase
        .create_thread(
            dir,
            "wt",
            Author::human(),
            target(),
            "Claim".to_string(),
            Default::default(),
        )
        .unwrap();
    usecase
        .resolve_thread(
            dir,
            "wt",
            Author::human(),
            &thread.id,
            "accepted".to_string(),
            "done".to_string(),
        )
        .unwrap();

    let second = usecase.resolve_thread(
        dir,
        "wt",
        Author::human(),
        &thread.id,
        "accepted".to_string(),
        "again".to_string(),
    );
    assert!(matches!(second, Err(Error::AlreadyResolved(_))));
}

#[test]
fn test_スレッド履歴_存在しなければ未検出を返す() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();

    // When
    let history = usecase.history(dir, "wt", "missing-thread");
    // Then
    assert!(matches!(history, Err(Error::NotFound(_))));
}

#[test]
fn test_スレッド一覧_状態とファイルと作者と未読と識別子を組み合わせて絞り込む() {
    // Given
    let dir = Path::new("/unused");
    let usecase = usecase();
    let viewer = agent("codex", "gpt-5");
    let other = agent("claude", "opus");

    let mine = usecase
        .create_thread(
            dir,
            "wt",
            viewer.clone(),
            file_target("src/a.rs", 1),
            "Mine".to_string(),
            Default::default(),
        )
        .unwrap();
    let resolved_other = usecase
        .create_thread(
            dir,
            "wt",
            Author::human(),
            file_target("src/b.rs", 2),
            "Other".to_string(),
            Default::default(),
        )
        .unwrap();
    usecase
        .append_comment(
            dir,
            "wt",
            viewer.clone(),
            &resolved_other.id,
            "viewer follow-up".to_string(),
            Default::default(),
        )
        .unwrap();
    usecase
        .resolve_thread(
            dir,
            "wt",
            Author::human(),
            &resolved_other.id,
            "accepted".to_string(),
            "done".to_string(),
        )
        .unwrap();
    let unread = usecase
        .create_thread(
            dir,
            "wt",
            viewer.clone(),
            file_target("src/c.rs", 3),
            "Unread".to_string(),
            Default::default(),
        )
        .unwrap();
    usecase
        .append_comment(
            dir,
            "wt",
            other,
            &unread.id,
            "other follow-up".to_string(),
            Default::default(),
        )
        .unwrap();

    // When
    let by_file = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                file: Some("src/b.rs".to_string()),
                ..Default::default()
            }),
            viewer.clone(),
        )
        .unwrap();
    // Then
    assert_eq!(by_file.len(), 1);
    assert_eq!(by_file[0].id, resolved_other.id);

    let by_state = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                state: Some(State::Resolved),
                ..Default::default()
            }),
            viewer.clone(),
        )
        .unwrap();
    assert_eq!(by_state.len(), 1);
    assert_eq!(by_state[0].id, resolved_other.id);

    let mine_ids: Vec<_> = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                author: Some(AuthorScope::Mine),
                ..Default::default()
            }),
            viewer.clone(),
        )
        .unwrap()
        .into_iter()
        .map(|thread| thread.id)
        .collect();
    assert!(mine_ids.contains(&mine.id));
    assert!(mine_ids.contains(&unread.id));
    assert!(!mine_ids.contains(&resolved_other.id));

    let unread_threads = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                unread: Some(true),
                ..Default::default()
            }),
            viewer.clone(),
        )
        .unwrap();
    assert_eq!(unread_threads.len(), 1);
    assert_eq!(unread_threads[0].id, unread.id);

    let mut by_ids: Vec<_> = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                thread_id: vec![mine.id.clone(), resolved_other.id.clone()],
                ..Default::default()
            }),
            viewer.clone(),
        )
        .unwrap()
        .into_iter()
        .map(|thread| thread.id)
        .collect();
    by_ids.sort();
    let mut expected = vec![mine.id.clone(), resolved_other.id.clone()];
    expected.sort();
    assert_eq!(by_ids, expected);

    let combined = usecase
        .list_threads(
            dir,
            "wt",
            Some(ReviewThreadFilter {
                file: Some("src/b.rs".to_string()),
                state: Some(State::Resolved),
                author: Some(AuthorScope::Other),
                unread: Some(false),
                thread_id: vec![resolved_other.id.clone()],
                metadata: Default::default(),
            }),
            viewer,
        )
        .unwrap();
    assert_eq!(combined.len(), 1);
    assert_eq!(combined[0].id, resolved_other.id);
}
