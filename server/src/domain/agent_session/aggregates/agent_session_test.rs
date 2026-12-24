use super::{
    AgentSession, AgentSessionAvailability, AgentSessionInitialInstructionOutcome,
    AgentSessionInstructionError, AgentSessionLifecycle, AgentSessionLifecycleEvent,
    AgentSessionMutationOutcome, AgentSessionOpenAction, AgentSessionOperations,
    AgentSessionProcessExitOutcome, AgentSessionRecoveryResult, AgentSessionTreeLocation,
    ManagedPtyPresence,
};
use super::{
    AgentSessionAssociationError, AgentSessionCreationError,
    AgentSessionExecutionTreeNodeStopError, AgentSessionInitialInstructionError,
    AgentSessionRecoveryError, AgentSessionRemovalAuthorization, AgentSessionRemovalError,
    AgentSessionTreeLocationError,
};
use crate::domain::agent_session::test_helpers::workflow_location;
use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::agent_session::AgentSessionDisplayNameError;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workflow::entities::workflow_execution::test_helpers::continuation;
use crate::domain::workflow::ExecutionTreeLaunch;
use crate::domain::workspace_tree::WorkspaceIdentity;

fn standalone_location(id: &str) -> AgentSessionTreeLocation {
    AgentSessionTreeLocation::session_tree_root(id).unwrap()
}

#[test]
fn test_agent_session表示名_renameとproviderタイトルを独立に保持して同値を積まない() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    assert_eq!(
        session.rename("  release review  ").unwrap(),
        AgentSessionMutationOutcome::Applied
    );
    assert_eq!(session.manual_name(), Some("release review"));
    assert_eq!(session.provider_session_title(), None);
    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::SessionNodeRenamed {
            name: crate::domain::agent_session::AgentSessionDisplayName::new("release review")
                .unwrap(),
        }]
    );

    session.take_uncommitted_events();
    assert_eq!(
        session.rename("release review").unwrap(),
        AgentSessionMutationOutcome::AlreadyApplied
    );
    assert!(session.uncommitted_events().is_empty());

    assert_eq!(
        session
            .observe_provider_session_title("  Fix the flaky test  ")
            .unwrap(),
        AgentSessionMutationOutcome::Applied
    );
    assert_eq!(session.manual_name(), Some("release review"));
    assert_eq!(session.provider_session_title(), Some("Fix the flaky test"));
    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ProviderSessionTitleObserved {
            title:
                crate::domain::agent_session::AgentSessionDisplayName::new("Fix the flaky test",)
                    .unwrap(),
        }]
    );

    session.take_uncommitted_events();
    assert_eq!(
        session
            .observe_provider_session_title("Fix the flaky test")
            .unwrap(),
        AgentSessionMutationOutcome::AlreadyApplied
    );
    assert!(session.uncommitted_events().is_empty());
    assert_eq!(session.manual_name(), Some("release review"));
}

#[test]
fn test_agent_session表示名_空文字でrename取り消しを作らない() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    assert_eq!(
        session.rename("  "),
        Err(AgentSessionDisplayNameError::Empty)
    );
    assert_eq!(session.manual_name(), None);
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session生成_identityとproviderとtree_locationを固定してopenになる() {
    let workspace = WorkspaceIdentity::new("/repo");

    let session = AgentSession::create(
        "agent-session-1",
        workspace.clone(),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    assert_eq!(session.id(), "agent-session-1");
    assert_eq!(session.workspace(), &workspace);
    assert_eq!(session.worktree_path(), "/repo/.worktrees/feature");
    assert_eq!(session.provider(), ProviderKind::Claude);
    assert_eq!(
        session.tree_location(),
        &standalone_location("agent-session-1")
    );
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
    assert_eq!(
        session.terminal_surface_owner(),
        TerminalSurfaceOwner::session(workspace, "agent-session-1").unwrap()
    );
}

#[test]
fn test_agent_session生成_永続化するcreated_eventを発生させる() {
    let workspace = WorkspaceIdentity::new("/repo");
    let session = AgentSession::create(
        "agent-session-1",
        workspace.clone(),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::Created {
            id: "agent-session-1".to_string(),
            workspace,
            worktree_path: "/repo/.worktrees/feature".to_string(),
            provider: ProviderKind::Claude,
            tree_location: standalone_location("agent-session-1"),
        }]
    );
}

#[test]
fn test_agent_session_event_永続化へ渡したeventを未commit一覧から除く() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let events = session.take_uncommitted_events();

    assert_eq!(events.len(), 1);
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session生成_空のidentityを拒否する() {
    let error = AgentSession::create(
        " ",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap_err();

    assert_eq!(error, AgentSessionCreationError::Identity);
}

#[test]
fn test_agent_session生成_空のworkspaceを拒否する() {
    let error = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new(" "),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap_err();

    assert_eq!(error, AgentSessionCreationError::Workspace);
}

#[test]
fn test_agent_session生成_nullを含むidentityを拒否する() {
    // Given / When
    let error = AgentSession::create(
        "bad\0id",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap_err();

    // Then
    assert_eq!(error, AgentSessionCreationError::Identity);
}

#[test]
fn test_agent_session生成_nullを含むworkspaceを拒否する() {
    // Given / When
    let error = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo\0/path"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap_err();

    // Then
    assert_eq!(error, AgentSessionCreationError::Workspace);
}

#[test]
fn test_agent_session生成_空のworktreeを拒否する() {
    let error = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        " ",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap_err();

    assert_eq!(error, AgentSessionCreationError::Worktree);
}

#[test]
fn test_agent_session_restore_archived以外では拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.authorize_restore().unwrap_err();

    assert_eq!(error, AgentSessionRecoveryError::NotArchived);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
}

#[test]
fn test_agent_session_resume_失敗時はpausedを維持する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session.observe_provider_process_exit(Some(0));

    let outcome = session
        .complete_resume(
            &session.resume_launch(true).unwrap(),
            AgentSessionRecoveryResult::Failed,
        )
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::AlreadyApplied);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_agent_session_resume_成功時はopenへ遷移する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session.observe_provider_process_exit(Some(0));

    let outcome = session
        .complete_resume(
            &session.resume_launch(true).unwrap(),
            AgentSessionRecoveryResult::Succeeded,
        )
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::Applied);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
}

#[test]
fn test_agent_session_resume_成功時にopen_eventを発生させる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session.observe_provider_process_exit(Some(0));
    session.take_uncommitted_events();

    session
        .complete_resume(
            &session.resume_launch(true).unwrap(),
            AgentSessionRecoveryResult::Succeeded,
        )
        .unwrap();

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::Resumed]
    );
}

#[test]
fn test_agent_session_resume_会話が記録されていなければ拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.resume_launch(true).unwrap_err();

    assert_eq!(error, AgentSessionRecoveryError::ProviderSessionUnknown);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
}

#[test]
fn test_agent_session削除_archivedのsession起動由来だけを許可する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    crate::domain::agent_session::test_helpers::archive_derived(&mut session);

    let authorization = session.authorize_delete().unwrap();

    assert_eq!(
        authorization,
        AgentSessionRemovalAuthorization::ExplicitDelete
    );
}

#[test]
fn test_agent_session削除_openでは拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.authorize_delete().unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::NotArchived);
}

#[test]
fn test_agent_session削除_workflow起動由来では拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-execution-1", "node-execution-1"),
    )
    .unwrap();

    let error = session.authorize_delete().unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::WorkflowOwned);
}

#[test]
fn test_agent_session_workflow添付前rollback_workflow起動由来だけを許可する() {
    let workflow_session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-execution-1", "node-execution-1"),
    )
    .unwrap();
    let standalone_session = AgentSession::create(
        "agent-session-2",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-2"),
    )
    .unwrap();

    assert_eq!(
        workflow_session
            .authorize_workflow_launch_rollback("node-execution-1")
            .unwrap(),
        AgentSessionRemovalAuthorization::WorkflowLaunchRollback
    );
    assert_eq!(
        standalone_session
            .authorize_workflow_launch_rollback("node-execution-1")
            .unwrap_err(),
        AgentSessionRemovalError::NotWorkflowOwned
    );
}

#[test]
fn test_agent_session_gc_openでprovider_idなしpty不在確定なら許可する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let authorization = session
        .authorize_gc(ManagedPtyPresence::ConfirmedAbsent)
        .unwrap();

    assert_eq!(
        authorization,
        AgentSessionRemovalAuthorization::GarbageCollection
    );
}

#[test]
fn test_agent_session_gc_pty生死不明では拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session
        .authorize_gc(ManagedPtyPresence::Unknown)
        .unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::PtyNotConfirmedAbsent);
}

#[test]
fn test_agent_session_gc_live_ptyがあれば拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.authorize_gc(ManagedPtyPresence::Live).unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::PtyNotConfirmedAbsent);
}

#[test]
fn test_agent_session_gc_provider_session_id既知なら拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();

    let error = session
        .authorize_gc(ManagedPtyPresence::ConfirmedAbsent)
        .unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::ProviderSessionKnown);
}

#[test]
fn test_agent_session_gc_workflow所有ならprovider_session_id未確定でも拒否する() {
    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("workflow-1", "node-1"),
    )
    .unwrap();

    let error = session
        .authorize_gc(ManagedPtyPresence::ConfirmedAbsent)
        .unwrap_err();

    assert_eq!(error, AgentSessionRemovalError::WorkflowOwned);
    assert_eq!(
        session.open_action(ManagedPtyPresence::ConfirmedAbsent),
        AgentSessionOpenAction::Process(super::AgentSessionProcessAction::Resume)
    );
}

#[test]
fn test_workflow起動由来のroot_sessionも利用者操作とgcを拒否して状態を維持する() {
    let mut session = AgentSession::create(
        "agent-session-root",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("workflow-1", "root-node-execution"),
    )
    .unwrap();
    session.take_uncommitted_events();

    assert_eq!(
        session.operations(),
        AgentSessionOperations {
            can_archive: false,
            can_restore: false,
            can_delete: false,
        }
    );
    assert_eq!(
        session.authorize_restore().unwrap_err(),
        AgentSessionRecoveryError::WorkflowOwned
    );
    assert_eq!(
        session.authorize_delete().unwrap_err(),
        AgentSessionRemovalError::WorkflowOwned
    );
    assert_eq!(
        session
            .authorize_gc(ManagedPtyPresence::ConfirmedAbsent)
            .unwrap_err(),
        AgentSessionRemovalError::WorkflowOwned
    );
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
    assert!(session.uncommitted_events().is_empty());

    crate::domain::agent_session::test_helpers::archive_derived(&mut session);

    assert_eq!(
        session.authorize_restore().unwrap_err(),
        AgentSessionRecoveryError::WorkflowOwned
    );
    assert_eq!(
        session.authorize_restore().unwrap_err(),
        AgentSessionRecoveryError::WorkflowOwned
    );
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Archived);
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session実行木node終端停止_node_execution一致だけを許可する() {
    let mut workflow_session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-1", "node-1"),
    )
    .unwrap();
    let mut standalone_session = AgentSession::create(
        "agent-session-2",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-2"),
    )
    .unwrap();

    assert_eq!(
        workflow_session
            .authorize_execution_tree_node_stop("different-node")
            .unwrap_err(),
        AgentSessionExecutionTreeNodeStopError::NodeExecutionMismatch
    );
    assert_eq!(
        standalone_session
            .authorize_execution_tree_node_stop("different-node")
            .unwrap_err(),
        AgentSessionExecutionTreeNodeStopError::NodeExecutionMismatch
    );
    assert_eq!(
        workflow_session
            .stop_for_terminal_execution_tree_node("node-1")
            .unwrap(),
        AgentSessionMutationOutcome::Applied
    );
    assert_eq!(workflow_session.lifecycle(), AgentSessionLifecycle::Paused);
    assert!(matches!(
        workflow_session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false
        })
    ));
    assert_eq!(
        standalone_session
            .stop_for_terminal_execution_tree_node("agent-session-2")
            .unwrap(),
        AgentSessionMutationOutcome::Applied
    );
    assert_eq!(
        standalone_session.lifecycle(),
        AgentSessionLifecycle::Paused
    );
    assert!(matches!(
        standalone_session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false
        })
    ));
}

#[test]
fn test_agent_session生成_実行木上の所在を固定する() {
    let tree_location = workflow_location("workflow-execution-1", "node-execution-1");

    let session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        tree_location.clone(),
    )
    .unwrap();

    assert_eq!(session.tree_location(), &tree_location);
    assert_eq!(session.tree_location().tree_id(), "workflow-execution-1");
    assert_eq!(
        session.tree_location().node_execution_id(),
        "node-execution-1"
    );
}

#[test]
fn test_agent_session生成_tree_locationをtrimして保持する() {
    let location = AgentSessionTreeLocation::workflow_node(" workflow-1 ", " node-1 ").unwrap();

    assert_eq!(location.tree_id(), "workflow-1");
    assert_eq!(location.node_execution_id(), "node-1");
}

#[test]
fn test_agent_session生成_session起動木rootの3つのidを一致させる() {
    let session_id = "agent-session-1";

    let location = AgentSessionTreeLocation::session_tree_root(session_id).unwrap();

    assert_eq!(location.tree_id(), session_id);
    assert_eq!(location.node_execution_id(), session_id);
    assert_eq!(location.launched_as(), ExecutionTreeLaunch::Session);
}

#[test]
fn test_agent_session生成_session起動木rootとsessionのid不一致を拒否する() {
    // Given
    let location = AgentSessionTreeLocation::session_tree_root("agent-session-2").unwrap();

    // When
    let error = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        location,
    )
    .unwrap_err();

    // Then
    assert_eq!(
        error,
        AgentSessionCreationError::SessionTreeRootIdentityMismatch
    );
}

fn restored_standalone(session: &AgentSession, activity: AgentSessionActivity) -> AgentSession {
    use crate::domain::agent_session::services::{SessionExecutionContext, TreeSessionFacts};
    use crate::domain::workflow::*;
    let id = NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap();
    let mut root = SessionExecutionTreeRootFacts::new(
        session.id(),
        id.clone(),
        session.workspace().as_str(),
        session.worktree_path(),
        session.provider(),
        None,
    )
    .unwrap();
    if let NodeFact::SessionAttached(attachment) = &mut root.attached {
        attachment.provider_session_id = session.provider_session_id().map(str::to_owned);
    }
    let mut tree = TreeSessionFacts::new(session.id());
    let facts = [
        root.started,
        root.attached,
        root.node_completed,
        NodeFact::AgentActivityObserved(AgentActivityObservedFact { activity }),
        NodeFact::ArchiveRequested(ArchiveRequestedFact { archived_at: 1.0 }),
        NodeFact::RestoreRequested,
    ];
    for (index, fact) in facts.into_iter().enumerate() {
        tree.push(&NodeFactRecord {
            meta: root.meta.clone(),
            seq: index as i64 + 1,
            timestamp_ms: 1000,
            fact,
        })
        .unwrap();
    }
    let context = SessionExecutionContext::new(
        session.id().into(),
        id,
        session.workspace().as_str().into(),
        session.worktree_path().into(),
        ExecutionTreeLaunch::Session,
        session.provider(),
        Default::default(),
    );
    let fields = tree.session_fields(session.id(), &context).unwrap();
    assert_eq!(fields.session_facts().activity().current(), activity);
    AgentSession::restore(fields).unwrap()
}

#[test]
fn test_agent_session導出復元_lifecycleと活動状態を未commit事実なしで設定する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    session = restored_standalone(&session, AgentSessionActivity::AwaitingAnswer);

    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);

    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session生成_空のtree_idを拒否する() {
    let error = AgentSessionTreeLocation::workflow_node(" ", "node-execution-1").unwrap_err();

    assert_eq!(error, AgentSessionTreeLocationError::EmptyTreeId);
}

#[test]
fn test_agent_session生成_空のnode_execution_idを拒否する() {
    let error = AgentSessionTreeLocation::workflow_node("workflow-execution-1", " ").unwrap_err();

    assert_eq!(error, AgentSessionTreeLocationError::EmptyNodeExecutionId);
}

#[test]
fn test_agent_session_initial_instruction_workflow起動由来で最初のdispatchを受理する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("00000000-0000-4000-8000-000000000001", "node-execution-1"),
    )
    .unwrap();

    assert!(session.prepared_node_session().is_some());
    let outcome = session.admit_initial_instruction().unwrap();
    assert!(session.prepared_node_session().is_none());

    assert_eq!(outcome, AgentSessionInitialInstructionOutcome::Admitted);
}

#[test]
fn test_agent_session_initial_instruction_永続化するadmitted_eventを発生させる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-execution-1", "node-execution-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    session.admit_initial_instruction().unwrap();

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::InitialInstructionAdmitted]
    );
}

#[test]
fn test_agent_session_initial_instruction_同じsessionへの再要求を冪等にする() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-execution-1", "node-execution-1"),
    )
    .unwrap();
    session.admit_initial_instruction().unwrap();
    session.take_uncommitted_events();

    let outcome = session.admit_initial_instruction().unwrap();

    assert_eq!(
        outcome,
        AgentSessionInitialInstructionOutcome::AlreadyAdmitted
    );
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session_続行指示_識別子ごとに一度だけ受理しeventを発生させる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        workflow_location("workflow-execution-1", "node-execution-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    assert_eq!(
        session
            .admit_continuation(&continuation(
                "agent-session-1",
                "node-execution-1",
                "continue"
            ))
            .unwrap(),
        AgentSessionInitialInstructionOutcome::Admitted
    );
    assert_eq!(
        session
            .admit_continuation(&continuation(
                "agent-session-1",
                "node-execution-1",
                "continue"
            ))
            .unwrap(),
        AgentSessionInitialInstructionOutcome::AlreadyAdmitted
    );
    assert_eq!(
        session
            .admit_continuation(&continuation("agent-session-1", "node-execution-1", " "))
            .unwrap_err(),
        AgentSessionInitialInstructionError::EmptyInstruction
    );

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ContinuationAdmitted {
            request_id: "workflow-call-continuation-agent-session-1-node-execution-1".into()
        },]
    );
}

#[test]
fn test_agent_session_続行指示_session起動由来では拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    assert_eq!(
        session
            .admit_continuation(&continuation(
                "agent-session-1",
                "node-execution-1",
                "continue"
            ))
            .unwrap_err(),
        AgentSessionInitialInstructionError::NotWorkflowOwned
    );
}

#[test]
fn test_agent_session_initial_instruction_session起動由来では拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.admit_initial_instruction().unwrap_err();

    assert_eq!(error, AgentSessionInitialInstructionError::NotWorkflowOwned);
}

#[test]
fn test_agent_session_process終了_provider_session_id既知ならpausedへ遷移する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();

    let outcome = session.observe_provider_process_exit(Some(0));

    assert_eq!(outcome, AgentSessionProcessExitOutcome::Paused);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_agent_session_process終了_永続化するpaused_eventを発生させる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session.take_uncommitted_events();

    session.observe_provider_process_exit(Some(0));

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false,
        }]
    );
}

#[test]
fn test_agent_session_process終了_pausedへの重複通知は冪等になる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session.observe_provider_process_exit(Some(0));

    let outcome = session.observe_provider_process_exit(Some(0));

    assert_eq!(outcome, AgentSessionProcessExitOutcome::AlreadyPaused);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_agent_session_process終了_archivedへの遅延通知は状態を変えない() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    crate::domain::agent_session::test_helpers::archive_derived(&mut session);
    session.take_uncommitted_events();

    let outcome = session.observe_provider_process_exit(Some(0));

    assert_eq!(outcome, AgentSessionProcessExitOutcome::AlreadyArchived);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Archived);
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session_process終了_provider_session_id不明ならgcを要求する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let outcome = session.observe_provider_process_exit(Some(0));

    assert_eq!(outcome, AgentSessionProcessExitOutcome::GcRequired);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
}

#[test]
fn test_agent_session_workflow停止_provider未確定でも異常終了にせずpausedへ遷移する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("workflow-1", "node-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    let outcome = session
        .stop_for_terminal_execution_tree_node("node-1")
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::Applied);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
    assert_eq!(session.provider_session_id(), None);
    assert_eq!(session.transcript_ref(), None);
    assert!(matches!(
        session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false
        })
    ));
    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false,
        }]
    );
}

#[test]
fn test_agent_session関連付け_異なるprovider_session_idへの差し替えを拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", Some("provider://transcript/1"))
        .unwrap();

    let error = session
        .associate_provider_session("provider-session-2", Some("provider://transcript/2"))
        .unwrap_err();

    assert_eq!(error, AgentSessionAssociationError::ProviderSessionMismatch);
    assert_eq!(session.provider_session_id(), Some("provider-session-1"));
    assert_eq!(session.transcript_ref(), Some("provider://transcript/1"));
}

#[test]
fn test_agent_session関連付け_同じprovider_sessionとtranscriptの再送は冪等になる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", Some("provider://transcript/1"))
        .unwrap();
    session.take_uncommitted_events();

    let outcome = session
        .associate_provider_session("provider-session-1", Some("provider://transcript/1"))
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::AlreadyApplied);
    assert!(session.uncommitted_events().is_empty());
}

#[test]
fn test_agent_session関連付け_確定済みtranscript_refの差し替えを拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Claude,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", Some("provider://transcript/1"))
        .unwrap();

    let error = session
        .associate_provider_session("provider-session-1", Some("provider://transcript/2"))
        .unwrap_err();

    assert_eq!(error, AgentSessionAssociationError::TranscriptMismatch);
    assert_eq!(session.transcript_ref(), Some("provider://transcript/1"));
}

#[test]
fn test_agent_session関連付け_provider_session_idとopaque_transcriptだけを保持する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let outcome = session
        .associate_provider_session(
            "provider-session-1",
            Some("provider://opaque/transcript-reference"),
        )
        .unwrap();

    assert_eq!(outcome, AgentSessionMutationOutcome::Applied);
    assert_eq!(session.provider_session_id(), Some("provider-session-1"));
    assert_eq!(
        session.transcript_ref(),
        Some("provider://opaque/transcript-reference")
    );
}

#[test]
fn test_agent_session関連付け_永続化するassociated_eventを発生させる() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session.take_uncommitted_events();

    session
        .associate_provider_session(
            "provider-session-1",
            Some("provider://opaque/transcript-reference"),
        )
        .unwrap();

    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ProviderSessionAssociated {
            provider_session_id: "provider-session-1".to_string(),
            transcript_ref: Some("provider://opaque/transcript-reference".to_string()),
        }]
    );
}

#[test]
fn test_agent_session関連付け_空のprovider_session_idを拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session.associate_provider_session("  ", None).unwrap_err();

    assert_eq!(error, AgentSessionAssociationError::EmptyProviderSessionId);
    assert_eq!(session.provider_session_id(), None);
}

#[test]
fn test_agent_session関連付け_空のtranscript_refを拒否する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();

    let error = session
        .associate_provider_session("provider-session-1", Some(" "))
        .unwrap_err();

    assert_eq!(
        error,
        AgentSessionAssociationError::EmptyTranscriptReference
    );
    assert_eq!(session.provider_session_id(), None);
    assert_eq!(session.transcript_ref(), None);
}

#[test]
fn test_agent_session_open判断_pty状態とlifecycleから唯一の操作を返す() {
    let mut open = AgentSession::create(
        "agent-session-open",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-open"),
    )
    .unwrap();
    assert_eq!(
        open.open_action(ManagedPtyPresence::Live),
        AgentSessionOpenAction::Process(super::AgentSessionProcessAction::Attach)
    );
    assert_eq!(
        open.open_action(ManagedPtyPresence::Unknown),
        AgentSessionOpenAction::Indeterminate
    );
    assert_eq!(
        open.open_action(ManagedPtyPresence::ConfirmedAbsent),
        AgentSessionOpenAction::GarbageCollect
    );

    open.associate_provider_session("provider-session-1", None)
        .unwrap();
    assert_eq!(
        open.open_action(ManagedPtyPresence::ConfirmedAbsent),
        AgentSessionOpenAction::Process(super::AgentSessionProcessAction::Resume)
    );

    open.observe_provider_process_exit(Some(0));
    assert_eq!(
        open.open_action(ManagedPtyPresence::ConfirmedAbsent),
        AgentSessionOpenAction::Process(super::AgentSessionProcessAction::Resume)
    );

    open.complete_resume(
        &open.resume_launch(true).unwrap(),
        AgentSessionRecoveryResult::Succeeded,
    )
    .unwrap();
    crate::domain::agent_session::test_helpers::archive_derived(&mut open);
    for presence in [
        ManagedPtyPresence::ConfirmedAbsent,
        ManagedPtyPresence::Live,
        ManagedPtyPresence::Unknown,
    ] {
        assert_eq!(
            open.open_action(presence),
            AgentSessionOpenAction::RemainArchived
        );
    }
}

#[test]
fn test_agent_session操作表示_archiveとrestoreとdeleteの可否をdomainだけが決める() {
    let mut standalone = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    assert_eq!(
        standalone.operations(),
        AgentSessionOperations {
            can_archive: true,
            can_restore: false,
            can_delete: false,
        }
    );

    standalone
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    standalone.observe_provider_process_exit(Some(0));
    assert_eq!(
        standalone.operations(),
        AgentSessionOperations {
            can_archive: true,
            can_restore: false,
            can_delete: false,
        }
    );

    crate::domain::agent_session::test_helpers::archive_derived(&mut standalone);
    assert_eq!(
        standalone.operations(),
        AgentSessionOperations {
            can_archive: false,
            can_restore: true,
            can_delete: true,
        }
    );

    let mut workflow_session = AgentSession::create(
        "workflow-session",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("workflow-1", "node-1"),
    )
    .unwrap();
    workflow_session
        .stop_for_terminal_execution_tree_node("node-1")
        .unwrap();
    assert_eq!(
        workflow_session.operations(),
        AgentSessionOperations {
            can_archive: false,
            can_restore: false,
            can_delete: false,
        }
    );
}

#[test]
fn test_agent_session復帰開始_resumeとrestoreの受理状態をdomainが判定する() {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();

    assert!(session.authorize_resume(true).is_ok());
    assert_eq!(
        session.authorize_restore().unwrap_err(),
        AgentSessionRecoveryError::NotArchived
    );

    session.observe_provider_process_exit(Some(0));
    assert!(session.authorize_resume(true).is_ok());

    let mut unknown_provider = AgentSession::create(
        "workflow-session",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        workflow_location("workflow-1", "node-1"),
    )
    .unwrap();
    unknown_provider
        .stop_for_terminal_execution_tree_node("node-1")
        .unwrap();
    assert_eq!(
        unknown_provider.authorize_resume(true).unwrap_err(),
        AgentSessionRecoveryError::ProviderSessionUnknown
    );

    session
        .complete_resume(
            &session.resume_launch(true).unwrap(),
            AgentSessionRecoveryResult::Succeeded,
        )
        .unwrap();
    crate::domain::agent_session::test_helpers::archive_derived(&mut session);
    assert!(session.authorize_restore().is_ok());
}

fn paused_candidate() -> AgentSession {
    let mut session = AgentSession::create(
        "agent-session-1",
        WorkspaceIdentity::new("/repo"),
        "/repo/.worktrees/feature",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("agent-session-1"),
    )
    .unwrap();
    session
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    session
}

#[test]
fn test_agent_session_process終了_非0のexit_codeをlast_exit_abnormalとして記録する() {
    let mut session = paused_candidate();
    session.take_uncommitted_events();

    session.observe_provider_process_exit(Some(1));

    assert!(matches!(
        session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: true
        })
    ));
    assert_eq!(
        session.uncommitted_events(),
        &[AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: true,
        }]
    );
}

#[test]
fn test_agent_session_process終了_exit_code_0は正常終了として記録する() {
    let mut session = paused_candidate();

    session.observe_provider_process_exit(Some(0));

    assert!(matches!(
        session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: false
        })
    ));
}

#[test]
fn test_agent_session_process終了_exit_code不明は異常終了として記録する() {
    let mut session = paused_candidate();

    session.observe_provider_process_exit(None);

    assert!(matches!(
        session.uncommitted_events().last(),
        Some(AgentSessionLifecycleEvent::ProcessExited {
            last_exit_abnormal: true
        })
    ));
}

#[test]
fn test_セッションの復元_復元後に再開と終了を記録すると再び一時停止する() {
    // Given
    let mut session = paused_candidate();
    crate::domain::agent_session::test_helpers::archive_derived(&mut session);
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Archived);
    session.take_uncommitted_events();
    let mut session = restored_standalone(&session, AgentSessionActivity::AwaitingInstruction);
    // When
    session
        .complete_resume(
            &session.resume_launch(true).unwrap(),
            AgentSessionRecoveryResult::Succeeded,
        )
        .unwrap();
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Open);
    session.observe_provider_process_exit(Some(0));
    // Then
    assert_eq!(session.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_続行指示_追加入力は開いているworkflow_sessionだけが受け取れる() {
    // Given
    for workflow in [false, true] {
        let location = if workflow {
            workflow_location("tree", "node")
        } else {
            standalone_location("agent")
        };
        let mut session = AgentSession::create(
            "agent",
            WorkspaceIdentity::new("/repo"),
            "/repo",
            ProviderKind::Codex,
            Default::default(),
            location,
        )
        .unwrap();
        // When / Then
        let request = continuation("agent", "node", "next");
        if workflow {
            assert!(matches!(
                session.continuation_delivery(&request),
                Ok(super::ContinuationDelivery::Required)
            ));
        }
        assert_eq!(session.admit_continuation(&request).is_ok(), workflow);
        if workflow {
            assert!(matches!(
                session.continuation_delivery(&request),
                Ok(super::ContinuationDelivery::AlreadyAdmitted)
            ));
            session.observe_provider_process_exit(Some(0));
            assert_eq!(
                session.admit_continuation(&request),
                Ok(AgentSessionInitialInstructionOutcome::AlreadyAdmitted)
            );
        }
    }
}

#[test]
fn test_agent_session_gc_archiveとrestore後の未知provider記録を削除しない() {
    let mut session = AgentSession::create(
        "retained",
        WorkspaceIdentity::new("/repo"),
        "/repo/worktree",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("retained"),
    )
    .unwrap();
    session.take_uncommitted_events();
    for lifecycle in [
        AgentSessionLifecycle::Archived,
        AgentSessionLifecycle::Paused,
    ] {
        if lifecycle == AgentSessionLifecycle::Archived {
            crate::domain::agent_session::test_helpers::archive_derived(&mut session);
        } else {
            session = restored_standalone(&session, AgentSessionActivity::AwaitingInstruction);
        }
        assert_eq!(
            session.authorize_gc(ManagedPtyPresence::ConfirmedAbsent),
            Err(AgentSessionRemovalError::NotOpen)
        );
        assert!(matches!(
            session.observe_provider_process_exit(Some(0)),
            AgentSessionProcessExitOutcome::AlreadyArchived
                | AgentSessionProcessExitOutcome::AlreadyPaused
        ));
        assert_eq!(session.lifecycle(), lifecycle);
        assert!(session.uncommitted_events().is_empty());
    }
}

#[test]
fn test_session表示状態_archiveを優先し端末の在否を判定する() {
    // Given / When / Then
    for (lifecycle, presence, expected) in [
        (
            AgentSessionLifecycle::Open,
            ManagedPtyPresence::Live,
            AgentSessionAvailability::Open,
        ),
        (
            AgentSessionLifecycle::Paused,
            ManagedPtyPresence::ConfirmedAbsent,
            AgentSessionAvailability::Paused,
        ),
        (
            AgentSessionLifecycle::Open,
            ManagedPtyPresence::Unknown,
            AgentSessionAvailability::Indeterminate,
        ),
        (
            AgentSessionLifecycle::Archived,
            ManagedPtyPresence::Live,
            AgentSessionAvailability::Archived,
        ),
        (
            AgentSessionLifecycle::Archived,
            ManagedPtyPresence::Unknown,
            AgentSessionAvailability::Archived,
        ),
    ] {
        let mut session = AgentSession::create(
            "availability",
            WorkspaceIdentity::new("/repo"),
            "/repo",
            ProviderKind::Claude,
            Default::default(),
            standalone_location("availability"),
        )
        .unwrap();
        session.lifecycle = lifecycle;
        assert_eq!(session.availability(presence), expected);
    }
}

#[test]
fn test_session指示受付_端末が生きていてarchiveされていなければ許可する() {
    // Given
    for lifecycle in [
        AgentSessionLifecycle::Open,
        AgentSessionLifecycle::Paused,
        AgentSessionLifecycle::Archived,
    ] {
        for (presence, live) in [
            (ManagedPtyPresence::Live, true),
            (ManagedPtyPresence::Unknown, false),
            (ManagedPtyPresence::ConfirmedAbsent, false),
        ] {
            let mut session = AgentSession::create(
                "instruction",
                WorkspaceIdentity::new("/repo"),
                "/repo",
                ProviderKind::Claude,
                Default::default(),
                standalone_location("instruction"),
            )
            .unwrap();
            session.lifecycle = lifecycle;
            // When
            let result = session.authorize_instruction(presence);
            // Then
            let expected = if live && lifecycle != AgentSessionLifecycle::Archived {
                Ok(())
            } else {
                Err(AgentSessionInstructionError::NotOpen)
            };
            assert_eq!(result, expected, "{lifecycle:?}, {presence:?}");
        }
    }
}

#[test]
fn test_agent_session再開_同じproviderの会話でも別のsessionの認可を拒む() {
    // Given
    let owner = paused_candidate();
    let resume = owner.resume_launch(true).unwrap();
    let mut other = AgentSession::create(
        "other",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        standalone_location("other"),
    )
    .unwrap();
    other
        .associate_provider_session("provider-session-1", None)
        .unwrap();
    other.observe_provider_process_exit(Some(0));
    // When / Then
    assert_eq!(
        other.complete_resume(&resume, AgentSessionRecoveryResult::Succeeded),
        Err(AgentSessionRecoveryError::ProviderSessionUnknown)
    );
    assert_eq!(other.lifecycle(), AgentSessionLifecycle::Paused);
}

#[test]
fn test_会話再開_定義のモデルと権限を起動に渡す() {
    // Given
    let options = crate::domain::agent_session::ProviderLaunchOptions::new(
        Some("model-a".into()),
        Some(crate::domain::workflow::SessionPermission::Bypass),
    );
    let mut session = AgentSession::create(
        "agent",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Claude,
        options.clone(),
        workflow_location("tree", "next"),
    )
    .unwrap();
    session
        .associate_provider_session("provider", None)
        .unwrap();
    session.observe_provider_process_exit(Some(0));
    // When
    let resume = session.resume_launch(true).unwrap();
    // Then
    assert_eq!(resume.launch().options(), &options);
}

#[test]
fn test_続行指示_以前の宛先か別のセッションなら受理しない() {
    // Given
    use crate::domain::agent_session::services::{SessionExecutionContext, TreeSessionFacts};
    use crate::domain::workflow::{
        value_objects::{ConversationInheritance, InheritedWorktree},
        *,
    };
    let definition = NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap();
    let source = NodeExecutionId::new("previous".into()).unwrap();
    let mut tree = TreeSessionFacts::new("tree");
    let start = |inheritance| {
        NodeFact::Started(StartedFact {
            definition_id: definition.clone(),
            inheritance,
            parent: None,
            root: None,
        })
    };
    let facts = [
        (
            "previous",
            start(ConversationInheritance::Fresh { worktree: None }),
        ),
        (
            "previous",
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: "agent".into(),
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: true,
            }),
        ),
        (
            "next",
            start(ConversationInheritance::Successor {
                source: source.clone(),
                worktree: InheritedWorktree::Root,
            }),
        ),
        (
            "next",
            NodeFact::SessionInherited(SessionInheritedFact {
                session_id: "agent".into(),
                source,
            }),
        ),
    ];
    for (index, (node, fact)) in facts.into_iter().enumerate() {
        tree.push(&NodeFactRecord {
            meta: NodeFactMeta {
                tree_id: "tree".into(),
                node_execution_id: NodeExecutionId::new(node.into()).unwrap(),
                parent_id: None,
                node_name: "agent".into(),
                kind: NodeKindName::Session,
                attempt: 1,
            },
            seq: index as i64 + 1,
            timestamp_ms: 1000,
            fact,
        })
        .unwrap();
    }
    let context = SessionExecutionContext::new(
        "tree".into(),
        definition,
        "/repo".into(),
        "/repo".into(),
        ExecutionTreeLaunch::Workflow,
        ProviderKind::Claude,
        Default::default(),
    );
    let mut session =
        AgentSession::restore(tree.session_fields("agent", &context).unwrap()).unwrap();
    assert_eq!(session.tree_location(), &workflow_location("tree", "next"));
    for (id, target) in [("agent", "previous"), ("other", "next")] {
        let request = continuation(id, target, "continue");
        // When
        let delivery = session.continuation_delivery(&request);
        let admission = session.admit_continuation(&request);
        // Then
        assert_eq!(
            delivery,
            Err(AgentSessionInitialInstructionError::NodeExecutionMismatch)
        );
        assert_eq!(
            admission,
            Err(AgentSessionInitialInstructionError::NodeExecutionMismatch)
        );
        assert!(session.uncommitted_events().is_empty());
    }
}

#[test]
fn test_異常終了_会話のない実行木のsessionだけが非零の終了コードで再起動の対象になる() {
    for (code, associated, restart) in [
        (Some(2), false, true),
        (None, false, false),
        (Some(0), false, false),
        (Some(1), true, false),
    ] {
        // Given
        let mut session = AgentSession::create(
            "agent",
            WorkspaceIdentity::new("/repo"),
            "/repo",
            ProviderKind::Claude,
            Default::default(),
            workflow_location("tree", "node"),
        )
        .unwrap();
        if associated {
            session
                .associate_provider_session("conversation", None)
                .unwrap();
        }
        // When
        let outcome = session.observe_provider_process_exit(code);
        let lifecycle = session.lifecycle();
        let repeated = session.observe_provider_process_exit(Some(1));
        // Then
        assert_eq!(lifecycle, AgentSessionLifecycle::Paused);
        if restart {
            let AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(exit) = outcome
            else {
                panic!("{outcome:?}")
            };
            assert_eq!(exit.agent_session_id(), "agent");
        } else {
            assert_eq!(outcome, AgentSessionProcessExitOutcome::Paused);
        }
        assert_eq!(repeated, AgentSessionProcessExitOutcome::AlreadyPaused);
    }
}
