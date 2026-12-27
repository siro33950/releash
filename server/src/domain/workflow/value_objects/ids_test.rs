mod ids_tests {
    use super::super::*;

    #[test]
    fn test_実行木id_workflowと単独sessionの既存形式だけを受理する() {
        assert!(ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").is_ok());
        let session_id =
            crate::domain::agent_session::launch_resource_id("agent-session", "archive-test")
                .unwrap();
        assert!(ExecutionTreeId::new(session_id).is_ok());
        for invalid in [
            "agent-session-",
            "agent-session-123",
            "agent-session-0000000000000000000000000000000/",
            "agent-session-0000000000000000000000000000000g",
            "provider-slot-00000000000000000000000000000000",
        ] {
            assert!(ExecutionTreeId::new(invalid).is_err());
        }
        assert!(ExecutionTreeId::new("../bad").is_err());
        assert!(ExecutionTreeId::new("not-a-uuid").is_err());
    }

    #[test]
    fn test_workflow_definition_name_path要素を拒否する() {
        assert!(WorkflowDefinitionName::new("review").is_ok());
        assert!(WorkflowDefinitionName::new("../review").is_err());
        assert!(WorkflowDefinitionName::new("foo/bar").is_err());
        assert!(WorkflowDefinitionName::new("bad name!").is_err());
        assert!(WorkflowDefinitionName::new("_bad").is_err());
    }

    #[test]
    fn test_workspace_worktree_path末尾スラッシュを正規化する() {
        let path = WorkspaceWorktreePath::new("/tmp/repo/").unwrap();
        assert_eq!(path.to_string(), "/tmp/repo");
    }
}

#[test]
fn test_実行識別子_空文字と空白だけの値を拒む() {
    // Given
    let inputs = ["", "  ", "node"];
    // When
    let accepted = inputs.map(|id| super::NodeExecutionId::new(id.into()).is_ok());
    // Then
    assert_eq!(accepted, [false, false, true]);
}

#[test]
fn test_実行木id_uuidの桁数と文字種と前後の空白を検査する() {
    // Given
    // 受理: 正規 UUID（生成値）と既知サンプル
    let generated = uuid::Uuid::new_v4().to_string();
    let accepted = [
        generated.as_str(),
        "550e8400-e29b-41d4-a716-446655440000",
        "00000000-0000-0000-0000-000000000000",
    ];
    for input in accepted {
        // When / Then
        assert!(
            super::ExecutionTreeId::new(input).is_ok(),
            "valid UUID must be accepted: {input}"
        );
    }

    // 拒否: 空文字 / 非 UUID / path traversal / 不正文字 / 余分なスペース / 長さ違い
    let rejected = [
        "",
        "not-a-uuid",
        "../etc/passwd",
        "../../workflow_executions/secret",
        "execution-1",
        "550e8400-e29b-41d4-a716-44665544000",   // 1 文字不足
        "550e8400-e29b-41d4-a716-4466554400000", // 1 文字過剰
        "550e8400-e29b-41d4-a716-44665544000g",  // 非 hex
        "550e8400-e29b-41d4-a716-446655440000\n",
        " 550e8400-e29b-41d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000 ",
    ];
    for input in rejected {
        assert!(
            super::ExecutionTreeId::new(input).is_err(),
            "invalid execution_id must be rejected: {input:?}"
        );
    }
}
