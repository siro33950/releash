use super::{TerminalSurfaceOwner, TerminalSurfaceOwnerError};
use crate::domain::workspace_tree::WorkspaceIdentity;

#[test]
fn test_ターミナル画面所有者_ワークスペースパス正規化で同一識別子になる() {
    let first = TerminalSurfaceOwner::workspace(WorkspaceIdentity::new("/repo/worktree/")).unwrap();
    let second =
        TerminalSurfaceOwner::workspace(WorkspaceIdentity::new("/repo//worktree")).unwrap();

    assert_eq!(first, second);
    assert_eq!(first.workspace_identity().as_str(), "/repo/worktree");
    assert_eq!(first.stable_key(), second.stable_key());
}

#[test]
fn test_ターミナル画面所有者_同じ作業木でも所有者の種類とタブごとにキーを分ける() {
    // Given
    let workspace = WorkspaceIdentity::new("/repo");
    let owner = TerminalSurfaceOwner::workspace(workspace.clone()).unwrap();
    let session = TerminalSurfaceOwner::session(workspace.clone(), "shared-id").unwrap();
    let first = TerminalSurfaceOwner::workspace_terminal(workspace.clone(), "first").unwrap();
    let second = TerminalSurfaceOwner::workspace_terminal(workspace.clone(), "second").unwrap();
    let same_id = TerminalSurfaceOwner::session(workspace, "first").unwrap();

    // When / Then
    assert_ne!(owner.stable_key(), session.stable_key());
    assert_ne!(first.stable_key(), second.stable_key());
    assert_ne!(first.stable_key(), owner.stable_key());
    assert_ne!(first.stable_key(), same_id.stable_key());
}

#[test]
fn test_ターミナル画面所有者_長さ接頭辞で構成要素衝突を防ぐ() {
    // Given
    let workspace = WorkspaceIdentity::new("/repo");
    let first = TerminalSurfaceOwner::session(workspace.clone(), "a:b").unwrap();
    let second = TerminalSurfaceOwner::session(workspace, "a").unwrap();
    let shifted = TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo:a"), "b").unwrap();

    // When / Then
    assert_ne!(first.stable_key(), second.stable_key());
    assert_ne!(first.stable_key(), shifted.stable_key());
}

#[test]
fn test_ターミナル画面所有者_空白とnulを含む不正なパスや識別子を区別して拒否する() {
    // Given / When / Then
    for (path, session_id) in [(" ", "session-1"), ("/repo\0/path", "session")] {
        let workspace = WorkspaceIdentity::new(path);
        assert_eq!(
            TerminalSurfaceOwner::workspace(workspace.clone()),
            Err(TerminalSurfaceOwnerError::WorkspacePath)
        );
        assert_eq!(
            TerminalSurfaceOwner::workspace_terminal(workspace.clone(), "terminal"),
            Err(TerminalSurfaceOwnerError::WorkspacePath)
        );
        assert_eq!(
            TerminalSurfaceOwner::session(workspace, session_id),
            Err(TerminalSurfaceOwnerError::WorkspacePath)
        );
    }
    let workspace = WorkspaceIdentity::new("/repo");
    for id in [" ", "bad\0id", "terminal\0id"] {
        assert_eq!(
            TerminalSurfaceOwner::workspace_terminal(workspace.clone(), id),
            Err(TerminalSurfaceOwnerError::TerminalId)
        );
    }
    for id in ["  ", "", "session\0id"] {
        assert_eq!(
            TerminalSurfaceOwner::session(workspace.clone(), id),
            Err(TerminalSurfaceOwnerError::SessionId)
        );
    }
}

#[test]
fn test_ターミナル画面所有者_会話だけが識別子を返し状態通知を受け付ける() {
    // Given
    let workspace = WorkspaceIdentity::new("/repo");
    let owners = [
        TerminalSurfaceOwner::workspace(workspace.clone()).unwrap(),
        TerminalSurfaceOwner::workspace_terminal(workspace.clone(), "id").unwrap(),
        TerminalSurfaceOwner::session(workspace, "id").unwrap(),
    ];
    // When
    let values = owners
        .each_ref()
        .map(|owner| (owner.agent_session_id(), owner.accepts_program_status()));
    // Then
    assert_eq!(values, [(None, false), (None, false), (Some("id"), true)]);
}
