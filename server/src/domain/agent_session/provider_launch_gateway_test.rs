use super::*;
use crate::domain::agent_session::test_helpers::{
    armed_for_session, session_location, workflow_location,
};
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workspace_tree::WorkspaceIdentity;

#[test]
fn test_sessionの起動_別のsessionに登録したlifecycleを拒否する() {
    // Given
    let session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        session_location("agent"),
    )
    .unwrap();
    let other = armed_for_session("other", session.provider());
    // When
    let result = ProviderLaunchTarget::new(&other, &session);
    // Then
    assert_eq!(
        result.unwrap_err(),
        ProviderLaunchTargetError::LifecycleOfAnotherSession
    );
}

#[test]
fn test_sessionの起動_空白の実行ファイルを拒否する() {
    // Given
    let session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        Default::default(),
        session_location("agent"),
    )
    .unwrap();
    let armed = armed_for_session("agent", session.provider());
    let target = ProviderLaunchTarget::new(&armed, &session).unwrap();
    // When
    let result = PreparedProviderLaunch::new(
        " ",
        vec![],
        &ChildProcessEnvironment::new(vec![]).unwrap(),
        &CliSearchPath::new(Path::new("/bin"), None),
        &target,
        None,
        None,
        None,
    );
    // Then
    assert_eq!(result, Err(TerminalProcessLaunchError::ExecutableMissing));
}

#[test]
fn test_sessionの起動_作業場所と所属するworkflowだけを環境に反映する() {
    for (location, worktree, tree) in [
        (session_location("agent"), "/repo", None),
        (workflow_location("tree", "node"), "/isolated", Some("tree")),
    ] {
        // Given
        let session = AgentSession::create(
            "agent",
            WorkspaceIdentity::new("/repo"),
            worktree,
            ProviderKind::Claude,
            Default::default(),
            location,
        )
        .unwrap();
        // When
        let prepared = PreparedProviderLaunch::new(
            "provider",
            vec![],
            &ChildProcessEnvironment::new(vec![]).unwrap(),
            &CliSearchPath::new(Path::new("/bin"), None),
            &ProviderLaunchTarget::new(&armed_for_session("agent", session.provider()), &session)
                .unwrap(),
            Some("main"),
            None,
            None,
        )
        .unwrap();
        // Then
        let env = prepared.process().environment().variables();
        let value = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("RELEASH_WORKTREE_PATH"), Some(worktree));
        assert_eq!(value("RELEASH_WORKFLOW_EXECUTION_ID"), tree);
        assert_eq!(value("RELEASH_NODE_EXECUTION_ID"), None);
        assert_eq!(value("RELEASH_SESSION_ID"), Some("agent"));
        assert_eq!(value("RELEASH_BASE_BRANCH"), Some("main"));
    }
}
