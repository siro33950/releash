use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::workflow::workflow_execution_ExecutionTree as ExecutionTree;
use releashd::test_support::integration::workflow::ManagedWorktreeService;
use releashd::test_support::integration::workflow::NodeExecutionStatus;
use releashd::test_support::integration::workflow::NodeKindName;
use releashd::test_support::integration::workflow::WorkflowError;
use releashd::test_support::integration::workflow::WorkflowRuntimeDependencies;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

pub(crate) use crate::workflow_execution_test_services::{TestSessions, TestWorktrees};

pub(crate) struct Fixture {
    pub(crate) _directory: tempfile::TempDir,
    pub(crate) app: WorkflowRuntimeDependencies,
    pub(crate) store: Arc<LocalEventStore>,
    pub(crate) host: ProgressFixture,
    pub(crate) worktrees: Arc<TestWorktrees>,
    pub(crate) sessions: Arc<TestSessions>,
}

impl Fixture {
    pub(crate) async fn archive_tree(
        &self,
        id: &str,
    ) -> Result<(), releashd::test_support::integration::workflow::WorkflowError> {
        self.host.runtime.archive_execution_tree(id).await
    }

    pub(crate) fn daemon_repository(
        &self,
    ) -> Arc<releashd::test_support::integration::daemon::InMemoryDaemonRepository> {
        self.host.daemon.clone()
    }
    pub(crate) fn new(failures: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            directory.path().into(),
            std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
        ))
        .unwrap();
        let app = crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(
            store.clone(),
        ));
        let worktrees = Arc::new(TestWorktrees {
            failures: AtomicUsize::new(failures),
            ..Default::default()
        });
        let sessions = Arc::new(TestSessions::default());
        let host = ProgressFixture::new(
            directory.path(),
            app.clone(),
            sessions.clone(),
            worktrees.clone(),
            Arc::new(AcceptingWorktreeResolver),
            Arc::new(workflow::WorkflowNodeProcesses::new(
                directory.path().into(),
                Some(sessions.clone()),
            )),
        );
        Self {
            _directory: directory,
            app,
            store,
            host,
            worktrees,
            sessions,
        }
    }

    pub(crate) async fn start(&self, nodes: &str) -> String {
        self.start_at(nodes, "/repo-worktrees/development").await
    }

    pub(crate) async fn start_empty_isolated_fanout(&self, root: &str, follow: bool) -> String {
        use releashd::test_support::integration::providers::{
            ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
        };
        let (target, child, node) = if follow {
            (
                "after",
                "        - after: {next: exit}",
                "  after: {session: {provider: codex}}",
            )
        } else {
            ("exit", "", "")
        };
        let source = format!(
            r#"description: test
nodes:
  main:
    sequence:
      children:
        - produce: {{next: empty}}
        - empty: {{isolated: true, inputs: {{files: produce.files}}, next: {target}}}
{child}
  produce: {{session: {{provider: codex}}, artifact: result}}
  empty: {{input: [files], fanout: {{children: [{{work: {{each: files}}}}]}}}}
  work: {{session: {{provider: codex}}}}
{node}
schemas:
  result: {{type: object, properties: {{files: {{type: array, items: file}}}}, required: [files]}}
  file: {{type: string}}"#
        );
        let result = workflow::diagnose_workflow_source(&source, Some("isolated"));
        assert!(!result.has_errors(), "{:?}", result.diagnostics);
        let id = self
            .host
            .start(result.workflow.unwrap(), root, None)
            .await
            .unwrap();
        let execution = self.host.progress.test_load_execution(&id).await.unwrap();
        let producer = execution
            .node_executions
            .iter()
            .find(|node| node.node_name == "produce")
            .unwrap();
        self.host
            .runtime
            .submit_output(workflow::SubmitOutputCommand {
                node_execution_id: producer.id.to_string(),
                artifact: Some(workflow::SubmitOutputArtifact {
                    contract: "result".into(),
                    value: workflow::workflow_value_from_json(serde_json::json!({"files":[]})),
                }),
            })
            .await
            .unwrap();
        let recorded = self
            .host
            .runtime
            .commit_provider_stop(
                ProviderExecutionTreeStopCommand {
                    conversation_after_stop:
                        releashd::test_support::integration::sessions::conversation_after_stop(
                            execution.connected_session(&producer.id).unwrap(),
                        ),
                    tree_id: id.clone(),
                    node_execution_id: producer.id.to_string(),
                    binding_id: "binding".into(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        recorded.follow_up.await.unwrap();
        id
    }

    pub(crate) async fn wait_startup_retries(&self) {
        wait_startup_retries(&self.host).await;
    }

    pub(crate) async fn start_at(&self, nodes: &str, root: &str) -> String {
        let definition = workflow::parse_workflow_yaml(&format!(
            "name: isolated\ndescription: test\nnodes:\n{nodes}"
        ))
        .unwrap();
        self.host.start(definition, root, None).await.unwrap()
    }

    pub(crate) fn with_repository() -> (Self, String) {
        let mut fixture = Self::new(0);
        let root = fixture._directory.path().join("repository");
        let repo = git2::Repository::init(&root).unwrap();
        crate::test_support_git::create_initial_commit(&repo);
        fixture.host = ProgressFixture::new(
            fixture._directory.path(),
            fixture.app.clone(),
            fixture.sessions.clone(),
            Arc::new(workflow::RepositoryIsolatedWorktreeGateway),
            Arc::new(AcceptingWorktreeResolver),
            fixture.host.node_processes.clone(),
        );
        (
            fixture,
            root.canonicalize().unwrap().to_string_lossy().into_owned(),
        )
    }

    pub(crate) async fn persist_started(&self, nodes: &str, root: &str) -> ExecutionTree {
        let workflow = releashd::test_support::integration::workflow::parse_workflow_yaml(
            &format!("name: isolated\ndescription: test\nnodes:\n{nodes}"),
        )
        .unwrap();
        let repository_root = self.host.isolated.repository_root(root).await.unwrap();
        releashd::test_support::integration::workflow::persist_started_workflow(
            &self.store,
            workflow,
            root,
            repository_root,
        )
        .await
    }

    pub(crate) fn restarted_host(&self) -> ProgressFixture {
        ProgressFixture::new(
            self._directory.path(),
            self.app.clone(),
            self.sessions.clone(),
            self.host.isolated.clone(),
            Arc::new(AcceptingWorktreeResolver),
            self.host.node_processes.clone(),
        )
    }

    pub(crate) async fn command_artifact(&self, execution_id: &str) -> serde_json::Value {
        let node = releashd::test_support::wait_until(
            std::time::Duration::from_secs(10),
            &format!("command completes in {execution_id}"),
            async || {
                let folded = releashd::test_support::integration::workflow::fold_tree_from(
                    &releashd::test_support::integration::workflow::FactLogReadBackend::Live(
                        self.store.clone(),
                    ),
                    execution_id,
                )
                .await
                .unwrap()
                .unwrap();
                folded
                    .aggregate
                    .node_executions
                    .iter()
                    .filter(|node| node.kind == NodeKindName::Command)
                    .min_by_key(|node| node.status.is_active())
                    .cloned()
            },
            |node| node.as_ref().is_some_and(|node| !node.status.is_active()),
        )
        .await
        .unwrap();
        assert_eq!(node.status, NodeExecutionStatus::Completed, "{node:?}");
        workflow::workflow_value_to_json(node.artifact.as_ref().unwrap())
    }
}

pub(crate) async fn wait_startup_retries(host: &ProgressFixture) {
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        host.progress.test_wait_startup_retries(),
    )
    .await
    .expect("waiting for startup retries to finish, last state: retry completion pending");
}

pub(crate) fn record_workflow_execution_broadcasts(
    app: &WorkflowRuntimeDependencies,
) -> tokio::sync::broadcast::Receiver<
    releashd::test_support::integration::subscriptions::StateChangeSource,
> {
    releashd::test_support::integration::subscriptions::changes(&app.state_changes)
}

pub(crate) fn take_workflow_execution_broadcasts(
    receiver: &mut tokio::sync::broadcast::Receiver<
        releashd::test_support::integration::subscriptions::StateChangeSource,
    >,
) -> Vec<releashd::test_support::integration::subscriptions::StateChangeSource> {
    releashd::test_support::integration::subscriptions::take_changes(receiver)
}

pub(crate) async fn tree_status(
    store: &Arc<LocalEventStore>,
    id: &str,
) -> releashd::test_support::integration::workflow::ExecutionStatus {
    use releashd::test_support::integration::workflow::{fold_tree_from, FactLogReadBackend};
    let tree = fold_tree_from(&FactLogReadBackend::Live(store.clone()), id)
        .await
        .unwrap()
        .unwrap();
    tree.aggregate.read_model().status
}

pub(crate) fn dependencies(store: Option<Arc<LocalEventStore>>) -> WorkflowRuntimeDependencies {
    WorkflowRuntimeDependencies {
        store,
        secrets: None,
        state_changes: releashd::test_support::integration::subscriptions::test_subscriptions(),
    }
}

use crate::workflow_execution_progress_fixture::ProgressFixture;
use crate::workflow_execution_test_services::AcceptingWorktreeResolver;
use releashd::test_support::integration::workflow;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveFactRepository;
use releashd::test_support::integration::workspace::SqliteWorkspaceTreeRepository;
pub(crate) struct ArchiveFixture {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) store: Arc<LocalEventStore>,
    pub(crate) repository: Arc<ExecutionTreeArchiveFactRepository>,
    pub(crate) host: Arc<ProgressFixture>,
    pub(crate) runtime: releashd::test_support::integration::workflow::WorkflowRuntimeUsecase,
    pub(crate) app: WorkflowRuntimeDependencies,
    pub(crate) sessions: Arc<TestSessions>,
    pub(crate) trees: Arc<SqliteWorkspaceTreeRepository>,
    pub(crate) workspace_states:
        Arc<releashd::test_support::integration::workspace::MemoryWorkspaceStateRepository>,
}

impl ArchiveFixture {
    /// worktree の画面に出る実行木の根の数。
    pub(crate) async fn visible_root_count(&self, worktree_path: &str) -> usize {
        use releashd::test_support::integration::workspace::WorkspaceIdentity;
        use releashd::test_support::integration::workspace::WorkspaceTreeRepository;
        self.trees
            .load_trees(&[WorkspaceIdentity::new(worktree_path)])
            .await
            .pop()
            .unwrap()
            .unwrap()
            .visible()
            .roots()
            .len()
    }
}

pub(crate) fn archive_fixture() -> ArchiveFixture {
    archive_fixture_with_resolver(Arc::new(AcceptingWorktreeResolver))
}

pub(crate) fn archive_fixture_with_resolver(
    resolver: Arc<dyn ManagedWorktreeService>,
) -> ArchiveFixture {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(ExecutionTreeArchiveFactRepository::new(store.clone()));
    let app =
        crate::usecase_workflow_execution_progress_test_helpers::dependencies(Some(store.clone()));
    let sessions = Arc::new(TestSessions::default());
    let host = Arc::new(ProgressFixture::new(
        directory.path(),
        app.clone(),
        sessions.clone(),
        Arc::new(TestWorktrees::default()),
        resolver,
        Arc::new(workflow::WorkflowNodeProcesses::new(
            directory.path().into(),
            Some(sessions.clone()),
        )),
    ));
    let trees = host.trees.clone();
    let workspace_states = host.workspace_states.clone();
    let runtime = host.runtime.clone();
    ArchiveFixture {
        directory,
        store,
        repository,
        host,
        runtime,
        app,
        sessions,
        trees,
        workspace_states,
    }
}

pub(crate) async fn archive_workflow(fixture: &ArchiveFixture) -> String {
    let workflow = workflow::parse_workflow_yaml("name: archive\ndescription: test\nnodes:\n  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}").unwrap();
    Box::pin(
        fixture
            .host
            .start(workflow, "/missing/worktree".into(), None),
    )
    .await
    .unwrap()
}
pub(crate) async fn reconcile_startup(
    host: &ProgressFixture,
    app: &WorkflowRuntimeDependencies,
) -> Result<(), WorkflowError> {
    let Some(store) = &app.store else {
        return Ok(());
    };
    workflow::WorkflowStartupUsecase::new(
        Arc::new(workflow::StoredWorkflowStartupRepository(store.clone())),
        host.progress.clone(),
    )
    .recover(&releashd::test_support::integration::platform::test_retrying())
    .await
}

pub(crate) async fn poll_until_pending<F: std::future::Future>(
    mut operation: std::pin::Pin<&mut F>,
    ready: impl Fn() -> bool,
) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        std::future::poll_fn(|cx| {
            assert!(operation.as_mut().poll(cx).is_pending());
            if ready() {
                std::task::Poll::Ready(())
            } else {
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            }
        }),
    )
    .await
    .expect("waiting for operation checkpoint, last state: operation pending, ready=false");
}

pub(crate) async fn append_recorded_fact(
    store: &Arc<LocalEventStore>,
    tree: &str,
    node: &workflow::NodeExecutionId,
    fact: workflow::NodeFact,
) -> Result<(), String> {
    let meta = workflow::read_tree_records(store, tree)
        .await
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|record| &record.meta.node_execution_id == node)
        .expect("started node")
        .meta;
    workflow::append_canonical_events(
        store,
        &[workflow::PendingNodeFact {
            meta,
            fact,
            timestamp: workflow::current_timestamp(),
        }],
    )
    .await
}

pub(crate) fn command_gate(directory: &std::path::Path) -> std::fs::File {
    let path = directory.join("release");
    let fifo = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap()
}
