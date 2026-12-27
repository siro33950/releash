use super::*;
use crate::domain::workflow::EnvironmentVariableName;

#[test]
fn test_commandの環境変数_名前順の値に検索先と実行idと作業場所を加える() {
    // Given
    use crate::domain::workflow::{CommandLaunch, ExecutionTreeId, NodeExecutionId};
    let input = CommandLaunch {
        execution_tree_id: ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        node_execution_id: NodeExecutionId::new("node-execution-1".into()).unwrap(),
        worktree_path: "/repo/worktree".into(),
        command: "true".into(),
        definition_env: [
            (EnvironmentVariableName::new("Z").unwrap(), "last".into()),
            (
                EnvironmentVariableName::new("PATH").unwrap(),
                "/ignored".into(),
            ),
            (
                EnvironmentVariableName::new("DOC").unwrap(),
                "document".into(),
            ),
        ]
        .into(),
    };
    let path = CliSearchPath::new("/data/bin".as_ref(), Some("/usr/bin"));

    // When
    let env = ChildProcessEnvironment::for_command(&path, &input, Some("main"));
    let unresolved = ChildProcessEnvironment::for_command(&path, &input, None);

    // Then
    assert!(unresolved
        .variables()
        .iter()
        .all(|(name, _)| name != "RELEASH_BASE_BRANCH"));
    assert!(EnvironmentVariableName::new("RELEASH_WORKTREE_PATH").is_err());
    assert_eq!(
        env.variables(),
        &[
            ("DOC".into(), "document".into()),
            ("Z".into(), "last".into()),
            ("PATH".into(), "/data/bin:/usr/bin".into()),
            ("RELEASH_WORKTREE_PATH".into(), "/repo/worktree".into()),
            ("RELEASH_BASE_BRANCH".into(), "main".into()),
            (
                "RELEASH_WORKFLOW_EXECUTION_ID".into(),
                "00000000-0000-4000-8000-000000000001".into(),
            ),
            (
                "RELEASH_NODE_EXECUTION_ID".into(),
                "node-execution-1".into()
            ),
        ]
    );
}

#[test]
fn test_子プロセスの環境変数_空の名前と重複を拒否する() {
    for (name, error) in [
        ("", ChildProcessEnvironmentError::NameMissing),
        ("  ", ChildProcessEnvironmentError::NameMissing),
        ("X", ChildProcessEnvironmentError::NameDuplicate),
    ] {
        // Given
        let variables = vec![("X".into(), "1".into()), (name.into(), "2".into())];
        // When
        let result = ChildProcessEnvironment::new(variables);
        // Then
        assert_eq!(result.unwrap_err(), error);
    }
}

#[test]
fn test_端末のシェル_検索先と作業場所と端末の世代だけを渡す() {
    for (server_path, expected) in [
        (None, "/data/bin"),
        (Some(""), "/data/bin"),
        (Some("/usr/bin:/bin"), "/data/bin:/usr/bin:/bin"),
    ] {
        // Given
        let path = CliSearchPath::new("/data/bin".as_ref(), server_path);
        // When
        let env = ChildProcessEnvironment::for_terminal_shell(&path, "/repo", 42);
        // Then
        assert_eq!(
            env.variables(),
            &[
                ("PATH".into(), expected.into()),
                ("RELEASH_WORKTREE_PATH".into(), "/repo".into()),
                ("RELEASH_PTY_ID".into(), "42".into())
            ]
        );
    }
}

#[test]
fn test_端末のプロセス_起動内容の順を保ち端末の世代を置き換える() {
    // Given
    let launch = ChildProcessEnvironment::new(vec![
        ("RELEASH_PTY_ID".into(), "1".into()),
        ("Z".into(), "v".into()),
        ("A".into(), "".into()),
    ])
    .unwrap();
    // When
    let env = ChildProcessEnvironment::for_terminal_process(&launch, 2);
    // Then
    assert_eq!(
        env.variables(),
        &[
            ("Z".into(), "v".into()),
            ("A".into(), "".into()),
            ("RELEASH_PTY_ID".into(), "2".into())
        ]
    );
}

#[test]
fn test_sessionの起動_hookの同名変数を除き解決したbaseだけを渡す() {
    // Given
    let hooks = ChildProcessEnvironment::new(
        [
            "Z",
            "PATH",
            "RELEASH_SESSION_ID",
            "RELEASH_WORKTREE_PATH",
            "RELEASH_WORKFLOW_EXECUTION_ID",
            "RELEASH_NODE_EXECUTION_ID",
            "RELEASH_BASE_BRANCH",
            "A",
        ]
        .into_iter()
        .map(|name| (name.into(), "hook".into()))
        .collect(),
    )
    .unwrap();
    let path = CliSearchPath::new("/data/bin".as_ref(), None);
    for (branch, workflow) in [
        (Some("main"), Some("tree")),
        (None, None),
        (None, Some("tree")),
        (Some("main"), None),
    ] {
        // When
        let env = ChildProcessEnvironment::for_session(
            &path, "session", "/repo", branch, workflow, &hooks,
        );
        // Then
        let mut expected = vec![
            ("Z".into(), "hook".into()),
            ("A".into(), "hook".into()),
            ("PATH".into(), "/data/bin".into()),
            ("RELEASH_WORKTREE_PATH".into(), "/repo".into()),
        ];
        if let Some(branch) = branch {
            expected.push(("RELEASH_BASE_BRANCH".into(), branch.into()));
        }
        if let Some(id) = workflow {
            expected.push(("RELEASH_WORKFLOW_EXECUTION_ID".into(), id.into()));
        }
        expected.push(("RELEASH_SESSION_ID".into(), "session".into()));
        assert_eq!(env.variables(), expected);
    }
}
