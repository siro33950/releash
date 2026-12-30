use crate::domain::workspace_tree::WorkspaceIdentity;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TerminalSurfaceOwner {
    Workspace {
        workspace: WorkspaceIdentity,
    },
    WorkspaceTerminal {
        workspace: WorkspaceIdentity,
        terminal_id: String,
    },
    Session {
        workspace: WorkspaceIdentity,
        session_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceOwnerError {
    WorkspacePath,
    SessionId,
    TerminalId,
}

impl TerminalSurfaceOwner {
    pub fn workspace(workspace: WorkspaceIdentity) -> Result<Self, TerminalSurfaceOwnerError> {
        Self::validate_workspace(&workspace)?;
        Ok(Self::Workspace { workspace })
    }

    pub fn workspace_terminal(
        workspace: WorkspaceIdentity,
        terminal_id: impl Into<String>,
    ) -> Result<Self, TerminalSurfaceOwnerError> {
        Self::validate_workspace(&workspace)?;
        let terminal_id = terminal_id.into();
        if terminal_id.trim().is_empty() || terminal_id.contains('\0') {
            return Err(TerminalSurfaceOwnerError::TerminalId);
        }
        Ok(Self::WorkspaceTerminal {
            workspace,
            terminal_id,
        })
    }

    pub fn session(
        workspace: WorkspaceIdentity,
        session_id: impl Into<String>,
    ) -> Result<Self, TerminalSurfaceOwnerError> {
        Self::validate_workspace(&workspace)?;
        let session_id = session_id.into();
        if session_id.trim().is_empty() || session_id.contains('\0') {
            return Err(TerminalSurfaceOwnerError::SessionId);
        }
        Ok(Self::Session {
            workspace,
            session_id,
        })
    }

    /// 集約不変条件で非空かつNULを含まないことが保証済みの値からの構築。domain内部専用。
    pub(in crate::domain) fn session_from_validated(
        workspace: WorkspaceIdentity,
        session_id: impl Into<String>,
    ) -> Self {
        Self::Session {
            workspace,
            session_id: session_id.into(),
        }
    }

    fn validate_workspace(workspace: &WorkspaceIdentity) -> Result<(), TerminalSurfaceOwnerError> {
        if workspace.as_str().trim().is_empty() || workspace.as_str().contains('\0') {
            return Err(TerminalSurfaceOwnerError::WorkspacePath);
        }
        Ok(())
    }

    pub fn workspace_identity(&self) -> &WorkspaceIdentity {
        match self {
            Self::Workspace { workspace }
            | Self::WorkspaceTerminal { workspace, .. }
            | Self::Session { workspace, .. } => workspace,
        }
    }

    /// 持ち主が AgentSession なら、その AgentSession の ID を返す。workspace と、workspace の Terminal
    /// では、None を返す。持ち主の種類を見分けるのは、この型の操作だけである。
    pub fn agent_session_id(&self) -> Option<&str> {
        match self {
            Self::Session { session_id, .. } => Some(session_id),
            Self::Workspace { .. } | Self::WorkspaceTerminal { .. } => None,
        }
    }

    /// この持ち主の Terminal で、provider が Terminal に知らせる状態（OSC 7501）を受け付けるか。
    ///
    /// 受け付けるのは、持ち主が AgentSession の Terminal だけである。workspace の Terminal では、
    /// 受け付けない。受け付ける Terminal だけ、provider の状態の問い合わせに応答し、知らせた状態を
    /// AgentSession の活動に反映する。問い合わせに応答するかと、活動に反映するかは、どちらもこれで決める。
    pub fn accepts_program_status(&self) -> bool {
        self.agent_session_id().is_some()
    }

    pub fn stable_key(&self) -> String {
        let workspace = self.workspace_identity().as_str();
        match self {
            Self::Workspace { .. } => format!("workspace:{}:{workspace}", workspace.len()),
            Self::WorkspaceTerminal { terminal_id, .. } => format!(
                "terminal:{}:{workspace}:{}:{terminal_id}",
                workspace.len(),
                terminal_id.len()
            ),
            Self::Session { session_id, .. } => format!(
                "session:{}:{workspace}:{}:{session_id}",
                workspace.len(),
                session_id.len()
            ),
        }
    }
}

#[cfg(test)]
#[path = "terminal_surface_owner_test.rs"]
mod terminal_surface_owner_tests;
