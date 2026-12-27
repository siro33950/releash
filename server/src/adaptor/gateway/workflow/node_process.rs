use crate::domain::workflow::NodeExecutionId;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::oneshot;

use crate::domain::agent_session::aggregates::ManagedPtyPresence;
use crate::domain::agent_session::ProviderAgentTerminalGateway;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workflow::{
    CommandExit, CommandLaunch, CommandOutput, CommandProcessService, NodeKindName,
    NodeProcessPresence, NodeProcessReader, SpawnedCommand, WorkflowError,
    WorkflowTechnicalFailure,
};
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::infrastructure::process::command_runner::{
    self, ActiveCommandHandle, CommandRunOutput, CommandRunnerError, RunningCommand,
};

pub struct WorkflowNodeProcesses {
    git: Arc<dyn crate::domain::git::GitService>,
    data_dir: std::path::PathBuf,
    pub(super) active_commands: Arc<Mutex<HashMap<NodeExecutionId, ActiveCommandHandle>>>,
    command_exits: Mutex<HashMap<NodeExecutionId, PendingCommandExit>>,
    terminal: Option<Arc<dyn ProviderAgentTerminalGateway>>,
}

/// Command の process の出力を、domain の出力にする。stdout は JSON として読めれば値も持たせる。
pub(crate) fn command_output(output: CommandRunOutput) -> CommandOutput {
    let stdout_value = serde_json::from_str::<serde_json::Value>(&output.stdout)
        .ok()
        .map(super::fact_codec::workflow_value_from_json);
    CommandOutput {
        exit_code: output.exit_code,
        stdout: output.stdout,
        stderr: output.stderr,
        duration_ms: output.duration_ms,
        stdout_value,
    }
}

/// 起動した Command の、まだ受け取っていない終わり方と、終わりを待つ task。
struct PendingCommandExit {
    exit: oneshot::Receiver<CommandExit>,
    waiting: tokio::task::AbortHandle,
}

/// Command が終わったときに、Command を動いている Command の表から外す。
struct ActiveCommandRegistration {
    commands: Arc<Mutex<HashMap<NodeExecutionId, ActiveCommandHandle>>>,
    node_execution_id: NodeExecutionId,
}

impl Drop for ActiveCommandRegistration {
    fn drop(&mut self) {
        self.commands
            .lock()
            .expect("command process registry poisoned")
            .remove(&self.node_execution_id);
    }
}

/// Command の終わりを待ち、動いている Command の表から外してから、終わり方を `sender` に送る。
///
/// 終わり方を受け取る側が待ちを手放しても、Command は止めない。
async fn wait_running_command(
    running: RunningCommand,
    registration: ActiveCommandRegistration,
    sender: oneshot::Sender<CommandExit>,
) {
    let exit = match running.wait().await {
        Ok(output) => CommandExit::Exited(command_output(output)),
        Err(CommandRunnerError::Cancelled) => CommandExit::Cancelled,
        Err(error) => CommandExit::Failed(WorkflowTechnicalFailure::other(error.to_string())),
    };
    drop(registration);
    let _ = sender.send(exit);
}

#[async_trait::async_trait]
impl CommandProcessService for WorkflowNodeProcesses {
    fn start(&self, launch: &CommandLaunch) -> Result<SpawnedCommand, WorkflowError> {
        let environment =
            super::workflow_host::command_env(&self.data_dir, launch, self.git.as_ref()).map_err(
                |failure| {
                    WorkflowError::Technical(
                        WorkflowTechnicalFailure::from(failure)
                            .with_context("failed to prepare command"),
                    )
                },
            )?;
        let running = command_runner::spawn_shell_command(
            &launch.worktree_path,
            &launch.command,
            environment
                .variables()
                .iter()
                .map(|(name, value)| (name, value)),
            "workflow command",
            command_runner::OutputLimit {
                max_bytes: super::workflow_host::output_limit::MAX_OUTPUT_SIZE,
                truncation_marker: super::workflow_host::output_limit::TRUNCATION_MARKER,
            },
        )
        .map_err(|error| match error {
            CommandRunnerError::Spawn(error) => {
                WorkflowError::technical(format!("failed to spawn command: {error}"))
            }
            error => WorkflowError::technical(format!("failed to prepare command: {error}")),
        })?;
        self.active_commands
            .lock()
            .expect("command process registry poisoned")
            .insert(launch.node_execution_id.clone(), running.handle());
        let registration = ActiveCommandRegistration {
            commands: Arc::clone(&self.active_commands),
            node_execution_id: launch.node_execution_id.clone(),
        };
        let (sender, exit) = oneshot::channel();
        let waiting = tokio::spawn(wait_running_command(running, registration, sender));
        self.command_exits
            .lock()
            .expect("command process registry poisoned")
            .insert(
                launch.node_execution_id.clone(),
                PendingCommandExit {
                    exit,
                    waiting: waiting.abort_handle(),
                },
            );
        Ok(SpawnedCommand {
            shell: command_runner::COMMAND_SHELL.to_string(),
        })
    }

    async fn wait_exit(&self, node_execution_id: &NodeExecutionId) -> CommandExit {
        let exit = self
            .command_exits
            .lock()
            .expect("command process registry poisoned")
            .remove(node_execution_id);
        let Some(PendingCommandExit { exit, .. }) = exit else {
            return CommandExit::Failed(WorkflowTechnicalFailure::other(format!(
                "command NodeExecution '{node_execution_id}' has no process to wait for"
            )));
        };
        exit.await.unwrap_or_else(|error| {
            CommandExit::Failed(WorkflowTechnicalFailure::other(error.to_string()))
        })
    }

    fn stop(&self, node_execution_id: &NodeExecutionId) {
        let handle = self
            .active_commands
            .lock()
            .expect("command process registry poisoned")
            .remove(node_execution_id);
        if let Some(handle) = handle {
            handle.request_shutdown();
        }
    }

    fn abort(&self, node_execution_id: &NodeExecutionId) {
        self.active_commands
            .lock()
            .expect("command process registry poisoned")
            .remove(node_execution_id);
        let pending = self
            .command_exits
            .lock()
            .expect("command process registry poisoned")
            .remove(node_execution_id);
        if let Some(pending) = pending {
            pending.waiting.abort();
        }
    }
}

impl WorkflowNodeProcesses {
    #[cfg(feature = "test-support")]
    pub fn test_active_commands(&self) -> &Mutex<HashMap<NodeExecutionId, ActiveCommandHandle>> {
        &self.active_commands
    }

    pub fn with_git(
        git: Arc<dyn crate::domain::git::GitService>,
        data_dir: std::path::PathBuf,
        terminal: Option<Arc<dyn ProviderAgentTerminalGateway>>,
    ) -> Self {
        Self {
            git,
            data_dir,
            terminal,
            active_commands: Default::default(),
            command_exits: Default::default(),
        }
    }
}

impl NodeProcessReader for WorkflowNodeProcesses {
    fn presence(
        &self,
        workspace: &str,
        node_execution_id: &NodeExecutionId,
        kind: NodeKindName,
        session_id: Option<&str>,
    ) -> Result<NodeProcessPresence, WorkflowError> {
        match kind {
            NodeKindName::Command => Ok(
                if self
                    .active_commands
                    .lock()
                    .map_err(|_| {
                        WorkflowError::technical("command process registry is unavailable")
                    })?
                    .contains_key(node_execution_id)
                {
                    NodeProcessPresence::Live
                } else {
                    NodeProcessPresence::ConfirmedAbsent
                },
            ),
            NodeKindName::Session => {
                let Some(session_id) = session_id else {
                    return Ok(NodeProcessPresence::ConfirmedAbsent);
                };
                let Some(terminal) = &self.terminal else {
                    return Ok(NodeProcessPresence::Unknown);
                };
                let owner =
                    TerminalSurfaceOwner::session(WorkspaceIdentity::new(workspace), session_id)
                        .map_err(|_| {
                            WorkflowError::invalid_state("invalid Session terminal owner")
                        })?;
                Ok(
                    match terminal.presence(&owner).map_err(|_| {
                        WorkflowError::technical("Session process presence is unavailable")
                    })? {
                        ManagedPtyPresence::Live => NodeProcessPresence::Live,
                        ManagedPtyPresence::ConfirmedAbsent => NodeProcessPresence::ConfirmedAbsent,
                        ManagedPtyPresence::Unknown => NodeProcessPresence::Unknown,
                    },
                )
            }
            NodeKindName::Sequence | NodeKindName::Fanout => Ok(NodeProcessPresence::Unknown),
        }
    }
}
