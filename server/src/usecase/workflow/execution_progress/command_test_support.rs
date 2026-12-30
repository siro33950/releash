use super::*;
use crate::domain::workflow::entities::workflow_execution::RuntimeNodeExecution;
use crate::domain::workflow::ExecutionTreeId;

#[derive(Clone)]
pub struct TestCommand {
    attempt: CommandAttempt,
    pub launch: CommandLaunch,
}

impl TestCommand {
    pub fn new(node: &RuntimeNodeExecution, path: &str, command: &str) -> Self {
        let attempt = CommandAttempt {
            execution_id: node.execution_id.clone(),
            node_execution_id: node.id.clone(),
            node_name: node.node_name.clone(),
            attempt: node.attempt,
            worktree_path: path.into(),
            contract: None,
        };
        let launch = CommandLaunch {
            execution_tree_id: ExecutionTreeId::new(node.execution_id.clone()).unwrap(),
            node_execution_id: node.id.clone(),
            worktree_path: path.into(),
            command: command.into(),
            definition_env: Default::default(),
        };
        Self { attempt, launch }
    }

    pub fn set_contract(&mut self, contract: String) {
        self.attempt.contract = Some(contract);
    }

    pub fn next_attempt(&mut self) {
        self.attempt.attempt += 1;
    }

    pub fn set_tree_id(&mut self, id: String) {
        self.attempt.execution_id = id;
    }

    pub async fn record_spawn(
        &self,
        progress: &ExecutionProgressUsecase,
        display: String,
    ) -> Result<bool, WorkflowError> {
        progress
            .commit_command_spawned(&self.attempt, display, "/bin/sh".into())
            .await
    }

    pub async fn start(self, progress: &ExecutionProgressUsecase) -> Result<(), WorkflowError> {
        progress
            .spawn_command_execution(self.attempt, self.launch)
            .await
    }

    pub async fn finish(self, progress: &ExecutionProgressUsecase, exit: CommandExit) {
        progress.finish_command_execution(self.attempt, exit).await;
    }

    pub async fn commit_output(
        self,
        progress: &ExecutionProgressUsecase,
        output: CommandOutput,
    ) -> Result<(), WorkflowError> {
        progress.commit_command_output(self.attempt, output).await
    }

    pub async fn fail(
        &self,
        progress: &ExecutionProgressUsecase,
        reason: String,
    ) -> Result<(), WorkflowError> {
        progress
            .fail_current_command_node(&self.attempt, reason)
            .await
    }
}

impl ExecutionProgressUsecase {
    pub async fn test_is_current_command(&self, input: &TestCommand) -> bool {
        self.command_execution_still_current(&input.attempt).await
    }
}
