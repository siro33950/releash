use super::*;
#[test]
fn test_子の記録_応答の境界だけを読み壊れた記録の本文を返さない() {
    // Given
    for (kind, expected) in [
        ("task_started", Some(SubagentTurn::Running)),
        ("task_complete", Some(SubagentTurn::Ended)),
        ("error", Some(SubagentTurn::Ended)),
        ("turn_aborted", Some(SubagentTurn::Ended)),
        ("agent_message", None),
    ] {
        let line =
            serde_json::json!({"type":"event_msg","payload":{"type":kind,"message":"secret"}});
        // When
        let result = turn_event(&serde_json::to_vec(&line).unwrap());
        // Then
        assert_eq!(result, expected);
    }
    assert_eq!(
        turn_event(br#"{"type":"response_item","payload":{"type":"error"}}"#),
        None
    );
    assert_eq!(turn_event(b"secret"), None);
}

#[test]
fn test_読み取り位置_上限で既存の位置を更新し新規の位置だけ古い枠と入れ替える() {
    // Given
    let mut cache = CursorCache::default();
    let cursor = Cursor {
        identity: (1, 1),
        length: 1,
        modified: (0, 0),
        offset: 0,
        turn: None,
    };
    for index in 0..1024 {
        cache.remember(Path::new(&index.to_string()), cursor);
    }
    // When
    cache.remember(
        Path::new("1"),
        Cursor {
            offset: 1,
            ..cursor
        },
    );
    let before = cache.0.len();
    cache.remember(Path::new("new"), cursor);
    // Then
    assert_eq!(before, 1024);
    assert_eq!(cache.0.len(), 1024);
    assert_eq!(cache.0[Path::new("1")].offset, 1);
    assert!(cache.0.contains_key(Path::new("new")));
}

#[test]
fn test_読み取り位置_長い未完の行は記録が変わるまで読み直さない() {
    // Given
    let mut file = std::io::Cursor::new(vec![b'x'; 4 * 1024 * 1024 + 1]);
    let length = file.get_ref().len() as u64;
    let mut cursor = Cursor {
        identity: (1, 1),
        length: 0,
        modified: (0, 0),
        offset: 0,
        turn: Some(SubagentTurn::Running),
    };
    cursor.read_changes(&mut file, length).unwrap();
    let path = Path::new("child");
    let mut cache = CursorCache::default();
    cache.remember(path, cursor);
    file.set_position(0);
    // When
    let mut cursor = cache.resume(path, (1, 1), (0, 0), length);
    cursor.read_changes(&mut file, length).unwrap();
    // Then
    assert_eq!(file.position(), 0);
    assert_eq!(cursor.offset, 0);
    assert_eq!(cursor.turn, Some(SubagentTurn::Running));
}

#[test]
fn test_読み取り位置_読み取り中に末尾が短くなると失敗を返す() {
    // Given
    let mut file = std::io::Cursor::new(b"short");
    let mut cursor = Cursor {
        identity: (1, 1),
        length: 0,
        modified: (0, 0),
        offset: 0,
        turn: None,
    };
    // When
    let error = cursor.read_changes(&mut file, 6).unwrap_err();
    // Then
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
    assert_eq!(
        io_failure(error).message,
        "incomplete subagent transcript read"
    );
}

#[test]
fn test_子の会話記録_有効な応答開始でも長すぎる行は読み飛ばす() {
    use std::io::Write;
    // Given
    let mut file = Vec::new();
    writeln!(
        file,
        r#"{{"type":"event_msg","payload":{{"type":"turn_complete"}}}}"#
    )
    .unwrap();
    writeln!(
        file,
        r#"{{"type":"event_msg","payload":{{"type":"turn_started","text":"{}"}}}}"#,
        "x".repeat(4 * 1024 * 1024)
    )
    .unwrap();
    let mut cursor = Cursor {
        identity: (1, 1),
        length: 0,
        modified: (0, 0),
        offset: 0,
        turn: None,
    };
    // When
    scan_turns(&mut std::io::Cursor::new(file), &mut cursor).unwrap();
    // Then
    assert_eq!(cursor.turn, Some(SubagentTurn::Ended));
}
