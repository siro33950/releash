use super::*;

#[test]
fn test_ターミナル画面_所有者変換_全所有者種別をドメイン型へ変換する() {
    let workspace = TerminalSurfaceOwner::try_from(TerminalSurfaceOwnerV1::Workspace {
        workspace_path: "/repo/".to_string(),
    })
    .unwrap();
    let session = TerminalSurfaceOwner::try_from(TerminalSurfaceOwnerV1::Session {
        workspace_path: "/repo".to_string(),
        session_id: "session-1".to_string(),
    })
    .unwrap();
    assert_eq!(workspace.workspace_identity().as_str(), "/repo");
    assert_ne!(workspace.stable_key(), session.stable_key());
}

#[test]
fn test_ターミナル画面_所有者変換_空の識別子要素を拒否する() {
    assert!(
        TerminalSurfaceOwner::try_from(TerminalSurfaceOwnerV1::Workspace {
            workspace_path: " ".to_string(),
        })
        .is_err()
    );
    assert!(
        TerminalSurfaceOwner::try_from(TerminalSurfaceOwnerV1::Session {
            workspace_path: "/repo".to_string(),
            session_id: String::new(),
        })
        .is_err()
    );
}

#[test]
fn test_ターミナル画面_所有者変換_コマンド実行_所有者を拒否する() {
    let owner = serde_json::from_value::<TerminalSurfaceOwnerV1>(serde_json::json!({
        "kind": "command",
        "workspacePath": "/repo",
        "nodeExecutionId": "node-execution-1"
    }));

    assert!(owner.is_err());
}

#[test]
fn test_端末の起動内容_同名の環境変数を変換できない理由を返す() {
    // Given
    let input = TerminalProcessLaunchV1 {
        executable: "provider".into(),
        arguments: vec![],
        environment: vec![("X".into(), "1".into()), ("X".into(), "2".into())],
    };
    // When
    let result = TerminalProcessLaunch::try_from(input);
    // Then
    assert_eq!(
        result.unwrap_err(),
        "invalid Terminal process launch: NameDuplicate"
    );
}
