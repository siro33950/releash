use super::StartedWorkplace;

#[test]
fn test_開始の事実_祖先の専用worktreeと木のrootと不明を区別する() {
    use crate::domain::workflow::value_objects::{ConversationInheritance, IsolatedWorktree};
    // Given
    let plain = ConversationInheritance::Never { worktree: None };
    let isolated = IsolatedWorktree {
        branch: "topic".into(),
        path: "/repo-topic".into(),
    };
    let parent = ConversationInheritance::Never {
        worktree: Some(isolated.clone()),
    };
    // When / Then
    assert_eq!(
        StartedWorkplace::of_chain([Ok::<_, ()>(&plain)]),
        StartedWorkplace::Root
    );
    assert_eq!(
        StartedWorkplace::of_chain([Ok::<_, ()>(&plain), Ok(&parent)]),
        StartedWorkplace::Isolated(&isolated)
    );
    assert_eq!(
        StartedWorkplace::of_chain([Ok(&plain), Err(())]),
        StartedWorkplace::Unknown
    );
}

#[test]
fn test_セッション接続_使用中の二重接続と不正な引き継ぎを拒む() {
    use super::*;
    // Given
    let source = NodeExecutionId::new("source".into()).unwrap();
    let target = NodeExecutionId::new("target".into()).unwrap();
    let id = NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap();
    let other = NodeDefinitionId::new("00000000-0000-4000-8000-000000000002").unwrap();
    let first = StartedSession {
        definition_id: &id,
        inheritance_source: None,
        workplace: StartedWorkplace::Root,
    };
    let next = StartedSession {
        inheritance_source: Some(&source),
        ..first
    };
    let mut connections = SessionConnections::default();
    assert!(connections.attach(&source, "agent"));
    // When
    let duplicate = connections.attach(&target, "agent");
    // Then
    assert!(!duplicate);
    for (origin, child, expected) in [
        (
            Some(first),
            first,
            Err(SessionConnectionError::SourceNotRecorded {
                node_execution_id: target.clone(),
                source: source.clone(),
            }),
        ),
        (
            Some(first),
            StartedSession {
                definition_id: &other,
                ..next
            },
            Err(SessionConnectionError::AnotherDefinition {
                node_execution_id: target.clone(),
                source: source.clone(),
            }),
        ),
        (
            Some(first),
            StartedSession {
                workplace: StartedWorkplace::Unknown,
                ..next
            },
            Err(SessionConnectionError::AnotherWorkplace {
                node_execution_id: target.clone(),
                source: source.clone(),
            }),
        ),
        (None, next, Ok(false)),
    ] {
        // When
        let result = connections.inherit(&target, "agent", &source, |node| {
            if node == &source {
                origin
            } else {
                Some(child)
            }
        });
        // Then
        assert_eq!(result, expected);
        assert_eq!(connections.current_node("agent"), Some(&source));
        assert_eq!(connections.session_of(&target), None);
    }
    assert_eq!(
        connections.inherit(&target, "different", &source, |node| Some(
            if node == &source { first } else { next }
        )),
        Ok(false)
    );
    assert_eq!(connections.session_of(&target), None);
}

#[test]
fn test_会話の引き継ぎ_接続した会話を別の実行が引き継いだ場合だけ真を返す() {
    use super::NodeSessionUse;
    // Given
    for (usage, expected) in [
        (NodeSessionUse::NotConnected, false),
        (NodeSessionUse::Current("agent".into()), false),
        (NodeSessionUse::HandedOver, true),
    ] {
        // When
        let handed_over = usage.handed_over();
        // Then
        assert_eq!(handed_over, expected);
    }
}
