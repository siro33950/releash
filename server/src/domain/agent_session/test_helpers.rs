use super::{InitialSessionLaunch, ProviderLaunchOptions, ProviderSessionLaunch};
use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;

#[cfg(test)]
pub(crate) fn armed_for_session(
    id: &str,
    provider: crate::domain::provider_lifecycle::ProviderKind,
) -> crate::domain::provider_lifecycle::ArmedProviderLifecycle {
    use crate::domain::provider_lifecycle::{
        ArmedProviderLifecycle, ProviderLifecycleScope, ProviderLifecycleSlotId,
    };
    ArmedProviderLifecycle::new(
        ProviderLifecycleSlotId::new("slot-1").unwrap(),
        "binding-1".into(),
        "capability-1".into(),
        provider,
        ProviderLifecycleScope::new(id).unwrap(),
    )
}

pub fn session_location(id: &str) -> AgentSessionTreeLocation {
    AgentSessionTreeLocation::session_tree_root(id).unwrap()
}

pub fn workflow_location(tree_id: &str, node_execution_id: &str) -> AgentSessionTreeLocation {
    AgentSessionTreeLocation::workflow_node(tree_id, node_execution_id).unwrap()
}

/// 事実ログから Archived を導出した状態にする（本番は実行木の Archive の事実から導出する）。
#[cfg(test)]
pub(crate) fn archive_derived(
    session: &mut crate::domain::agent_session::aggregates::AgentSession,
) {
    use super::services::{SessionExecutionContext, TreeSessionFacts};
    use crate::domain::workflow::*;
    let location = session.tree_location();
    let definition_id = NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap();
    let meta = NodeFactMeta {
        tree_id: location.tree_id().into(),
        node_execution_id: NodeExecutionId::new(location.node_execution_id().into()).unwrap(),
        parent_id: None,
        node_name: "session".into(),
        kind: NodeKindName::Session,
        attempt: 1,
    };
    let mut tree = TreeSessionFacts::new(location.tree_id());
    let facts = [
        NodeFact::Started(StartedFact {
            definition_id: definition_id.clone(),
            inheritance: Default::default(),
            parent: None,
            root: None,
        }),
        NodeFact::SessionAttached(SessionAttachedFact {
            session_id: session.id().into(),
            provider_session_id: session.provider_session_id().map(str::to_owned),
            transcript_ref: session.transcript_ref().map(str::to_owned),
            initial_instruction_admitted: session.initial_instruction_admitted(),
        }),
        NodeFact::ArchiveRequested(ArchiveRequestedFact { archived_at: 1.0 }),
    ];
    for (index, fact) in facts.into_iter().enumerate() {
        tree.push(&NodeFactRecord {
            meta: meta.clone(),
            seq: index as i64 + 1,
            timestamp_ms: 1000,
            fact,
        })
        .unwrap();
    }
    let context = SessionExecutionContext::new(
        location.tree_id().into(),
        definition_id,
        session.workspace().as_str().into(),
        session.worktree_path().into(),
        location.launched_as(),
        session.provider(),
        Default::default(),
    );
    *session = super::aggregates::AgentSession::restore(
        tree.session_fields(session.id(), &context).unwrap(),
    )
    .unwrap();
}

pub fn resume_launch(
    id: &str,
) -> Result<super::ProviderSessionLaunch, super::provider_launch::ProviderSessionLaunchError> {
    super::ProviderSessionLaunch::resume(id)
}

pub fn launch_with_options(
    launch: InitialSessionLaunch,
    options: ProviderLaunchOptions,
) -> ProviderSessionLaunch {
    let session = crate::domain::agent_session::aggregates::AgentSession::create(
        "launch",
        crate::domain::workspace_tree::WorkspaceIdentity::new("/repo"),
        "/repo",
        crate::domain::provider_lifecycle::ProviderKind::Codex,
        options,
        workflow_location("tree", "launch"),
    )
    .unwrap();
    session.initial_launch(launch)
}

#[cfg(test)]
pub fn resume_with_options(id: &str, options: ProviderLaunchOptions) -> ProviderSessionLaunch {
    resume_launch(id).unwrap().with_options(options)
}

#[cfg(test)]
pub(crate) fn abnormal_exit(
    tree_id: &str,
    session_id: &str,
) -> super::aggregates::AbnormalExitBeforeConversation {
    use super::aggregates::{AgentSession, AgentSessionProcessExitOutcome};
    use crate::domain::provider_lifecycle::ProviderKind;
    use crate::domain::workspace_tree::WorkspaceIdentity;
    let mut session = AgentSession::create(
        session_id,
        WorkspaceIdentity::new("/repo"),
        "/repo",
        ProviderKind::Codex,
        Default::default(),
        workflow_location(tree_id, "node"),
    )
    .unwrap();
    let AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(exit) =
        session.observe_provider_process_exit(Some(1))
    else {
        panic!()
    };
    exit
}
