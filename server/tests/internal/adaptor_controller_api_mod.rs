pub(crate) mod test_support {

    use std::path::Path;
    use std::sync::Arc;
    use std::sync::Mutex;

    use axum::Router;
    use releashd::test_support::integration::transport::{build_router, ClientApiDeps};
    use releashd::test_support::integration::workflow::{
        recording_runtime, workflow_execution_ExecutionTree as ExecutionTree,
        ExecutionTreeArchiveRepository, ExecutionTreeId, ExecutionTreeRepository,
        ExecutionTreeRevision, NodeExecutionId, NodeFact, PendingNodeFact, StartExecutionCommand,
        WorkflowError, WorkflowRuntimeUsecase,
    };

    #[derive(Default)]
    pub(crate) struct RecordingRuntimeGateway {
        pub(crate) starts: Mutex<Vec<StartExecutionCommand>>,
        pub(crate) start_error: Mutex<Option<WorkflowError>>,
    }

    pub(crate) fn runtime(
        gateway: Arc<RecordingRuntimeGateway>,
        archives: Arc<dyn ExecutionTreeArchiveRepository>,
    ) -> WorkflowRuntimeUsecase {
        recording_runtime(
            gateway,
            archives,
            Arc::new(crate::workflow_execution_test_services::TestWorktrees::default()),
        )
    }

    #[async_trait::async_trait]
    impl ExecutionTreeRepository for RecordingRuntimeGateway {
        fn next_id(&self) -> ExecutionTreeId {
            ExecutionTreeId::new("00000000-0000-4000-8000-000000000001").unwrap()
        }
        async fn find_started_prompts<'a>(
            &self,
            _: &'a ExecutionTree,
        ) -> Result<releashd::test_support::integration::workflow::StartedPrompts<'a>, WorkflowError>
        {
            unreachable!()
        }
        async fn append_start(
            &self,
            start: &releashd::test_support::integration::workflow::ExecutionTreeStart<'_>,
        ) -> Result<(), WorkflowError> {
            let facts = start.facts();
            if let Some(error) = self.start_error.lock().unwrap().clone() {
                return Err(error);
            }
            let root = facts
                .iter()
                .find_map(|record| match &record.fact {
                    NodeFact::Started(started) => started.root.as_ref(),
                    _ => None,
                })
                .expect("start must carry the root");
            self.starts.lock().unwrap().push(StartExecutionCommand {
                workflow_name: root.workflow_name.clone(),
                worktree_path: root.worktree_path.clone(),
                request: Some(root.request.clone()),
            });
            Ok(())
        }
        async fn find(
            &self,
            _: &ExecutionTreeId,
        ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
            Ok(None)
        }
        async fn find_tree_id_of_node(
            &self,
            _: &NodeExecutionId,
        ) -> Result<Option<ExecutionTreeId>, WorkflowError> {
            Ok(None)
        }
        async fn append(
            &self,
            _: &ExecutionTreeId,
            _: ExecutionTreeRevision,
            _: &[PendingNodeFact],
        ) -> Result<ExecutionTreeRevision, WorkflowError> {
            unreachable!()
        }
    }

    pub(crate) fn test_router_with_optional_deps(
        _data_dir: &Path,
        terminal_token: &str,
        client: Option<ClientApiDeps>,
    ) -> Router {
        build_router(
            releashd::test_support::integration::transport::ClientTokens {
                operator: Arc::<str>::from(terminal_token).into(),
                hook: Arc::<str>::from("hook").into(),
            },
            client,
            releashd::test_support::integration::daemon::default_timeout(),
        )
    }
}
