use super::test_helpers::{Clock, Ids, Store};
use super::*;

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
