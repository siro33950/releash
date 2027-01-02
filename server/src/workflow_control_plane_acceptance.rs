use crate::adaptor::gateway::workflow::fact_codec;
use std::sync::Arc;

use serde::Deserialize;

use crate::adaptor::controller::agent_session_wiring::{
    compose_agent_sessions, AgentSessionCompositionInput,
};
use crate::adaptor::gateway::local_event_store::{LocalEventStore, LocalEventStoreConfig};
use crate::adaptor::gateway::workflow::WorkflowRuntimeCommandGateway;
use crate::domain::agent_session::aggregates::AgentSessionLifecycle;
use crate::domain::provider_lifecycle::{ProviderKind, ProviderLifecycleScope};
use crate::domain::workflow::{
    ExecutionStatus, FanoutChild, FanoutSpec, Next, NodeCompletionSignalState, NodeDefinition,
    NodeExecutionStatus, NodeKind, NodeKindName, SchemaDef, SequenceChild, SequenceSpec,
    SessionPrompts, SessionSpec, Target, WorkflowDefinitionContent, WorkflowError,
};
use crate::domain::workflow::{
    ManagedWorktreeService, WorkflowDefinition, WorkflowDefinitionName,
    WorkflowDefinitionRepository,
};
use crate::domain::workspace_state::WorkspaceStateRepository;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::domain::workspace_tree::{WorkspaceNodeStatusClassification, WorkspaceTreeRepository};
use crate::infrastructure::local_api::LocalApiServer;
use crate::terminal_subscription_acceptance::TerminalSubscriptionHarness as TerminalSurfaceRuntime;
use crate::usecase::agent_session::{
    AgentSessionLaunchRequest, AgentSessionLaunchUsecase, AgentSessionLifecycleUsecase,
    AgentSessionUsecase,
};
use crate::usecase::workflow::{
    WorkflowRuntimeUsecase, WorkspaceNodeActionResolver, WorkspaceNodeApprovalTarget,
    WorkspaceNodeCommandUsecase, WorkspaceNodeRetryTarget, WorkspaceSessionNodeRenameTarget,
};

pub use crate::agent_session_tui_acceptance::{
    AcceptanceAgentSessionAvailability, AcceptanceProvider, AgentSessionTuiAcceptanceConfig,
};

const AUTO_CLAUDE_WORKFLOW: &str = "acceptance-auto-claude";
const AUTO_CODEX_WORKFLOW: &str = "acceptance-auto-codex";
const AUTO_CHAIN_CLAUDE_WORKFLOW: &str = "acceptance-auto-chain-claude";
const AUTO_CHAIN_CODEX_WORKFLOW: &str = "acceptance-auto-chain-codex";
const APPROVAL_CLAUDE_WORKFLOW: &str = "acceptance-approval-claude";
const APPROVAL_CODEX_WORKFLOW: &str = "acceptance-approval-codex";
const APPROVAL_FANOUT_CLAUDE_WORKFLOW: &str = "acceptance-approval-fanout-claude";
const APPROVAL_FANOUT_CODEX_WORKFLOW: &str = "acceptance-approval-fanout-codex";
const DEFAULT_CAP_FANOUT_CLAUDE_WORKFLOW: &str = "acceptance-default-cap-fanout-claude";
const DEFAULT_CAP_FANOUT_CHILDREN: usize = 33;
const ARTIFACT_CLAUDE_WORKFLOW: &str = "acceptance-artifact-claude";
const ARTIFACT_CODEX_WORKFLOW: &str = "acceptance-artifact-codex";
const APPROVAL_ARTIFACT_CLAUDE_WORKFLOW: &str = "acceptance-approval-artifact-claude";
const APPROVAL_ARTIFACT_CODEX_WORKFLOW: &str = "acceptance-approval-artifact-codex";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptanceWorkflowExecutionStatus {
    Unreadable,
    Running,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptanceNodeExecutionStatus {
    Running,
    WaitingApproval,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptanceNodeKind {
    Command,
    Session,
    Fanout,
    Sequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcceptanceWorkspaceNodeStatus {
    Active,
    Attention,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptanceNodeExecution {
    pub id: String,
    pub node_name: String,
    pub kind: AcceptanceNodeKind,
    pub attempt: u32,
    pub status: AcceptanceNodeExecutionStatus,
    pub agent_session_id: Option<String>,
    pub submit_received: bool,
    pub stop_received: bool,
    pub can_approve: bool,
    pub can_retry: bool,
    pub has_artifact: bool,
    pub artifact: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptanceWorkflowExecution {
    pub id: String,
    pub status: AcceptanceWorkflowExecutionStatus,
    pub node_executions: Vec<AcceptanceNodeExecution>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartWorkflowResponse {
    execution_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionResponse {
    id: String,
    status: ExecutionStatusResponse,
    node_executions: Vec<NodeExecutionResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExecutionStatusResponse {
    Unreadable,
    Running,
    Completed,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum NodeKindResponse {
    Command,
    Session,
    Fanout,
    Sequence,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NodeExecutionResponse {
    id: String,
    node_name: String,
    kind: NodeKindResponse,
    attempt: u32,
    status: NodeExecutionStatusResponse,
    session_id: Option<String>,
    submit_received: bool,
    stop_received: bool,
    can_approve: bool,
    can_retry: bool,
    has_artifact: bool,
    artifact: Option<ArtifactResponse>,
}

#[derive(Deserialize)]
struct ArtifactResponse {
    value: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum NodeExecutionStatusResponse {
    Running,
    WaitingApproval,
    Completed,
}

struct AcceptanceWorkflowDefinitionResolver;
fn acceptance_nodes(agent: NodeDefinition, approval: bool) -> Vec<NodeDefinition> {
    if !approval {
        return vec![agent];
    }
    vec![
        NodeDefinition {
            name: "main".into(),
            kind: NodeKind::Sequence(SequenceSpec {
                children: vec![SequenceChild {
                    name: agent.name.clone(),
                    approval,
                    isolated: false,
                    inputs: vec![],
                    lifetime: None,
                    loop_guard: None,
                    next: Next::To(Target::Exit),
                }],
            }),
            ..Default::default()
        },
        agent,
    ]
}

fn acceptance_session_node(name: &str, provider: ProviderKind) -> NodeDefinition {
    NodeDefinition {
        name: name.to_string(),
        kind: NodeKind::Session {
            spec: SessionSpec {
                provider,
                model: None,
                permission: None,
                prompts: SessionPrompts {
                    user: vec!["prompts/instructions/policy-confirmation.md".to_string()],
                    ..SessionPrompts::default()
                },
            },
            artifact: None,
        },
        input: Vec::new(),
    }
}

#[async_trait::async_trait]
impl WorkflowDefinitionRepository for AcceptanceWorkflowDefinitionResolver {
    async fn catalog(
        &self,
        origins: &crate::domain::workflow::DefinitionOrigins,
    ) -> Result<crate::domain::workflow::WorkflowCatalog, WorkflowError> {
        let dir = &origins.directories()[0];
        Ok(crate::domain::workflow::WorkflowCatalog::new(
            [
                AUTO_CLAUDE_WORKFLOW,
                AUTO_CODEX_WORKFLOW,
                AUTO_CHAIN_CLAUDE_WORKFLOW,
                AUTO_CHAIN_CODEX_WORKFLOW,
                APPROVAL_CLAUDE_WORKFLOW,
                APPROVAL_CODEX_WORKFLOW,
                APPROVAL_FANOUT_CLAUDE_WORKFLOW,
                APPROVAL_FANOUT_CODEX_WORKFLOW,
                DEFAULT_CAP_FANOUT_CLAUDE_WORKFLOW,
                ARTIFACT_CLAUDE_WORKFLOW,
                ARTIFACT_CODEX_WORKFLOW,
                APPROVAL_ARTIFACT_CLAUDE_WORKFLOW,
                APPROVAL_ARTIFACT_CODEX_WORKFLOW,
                "singleton-loop",
                "retry-agent",
                "isolated-retry-agent",
            ]
            .into_iter()
            .map(|name| dir.child(&format!("{name}.yml")).unwrap())
            .collect(),
        ))
    }
    async fn get(
        &self,
        _: &crate::domain::workflow::DefinitionOrigins,
        entry: &crate::domain::workflow::CatalogEntry,
    ) -> Result<WorkflowDefinition, WorkflowError> {
        let content = self
            .get_content_by_name(&WorkflowDefinitionName::new(entry.name())?)
            .await?;
        Ok(WorkflowDefinition::restore(entry.clone(), |_| {
            crate::domain::workflow::ParsedDefinition::Valid {
                content,
                node_spans: Default::default(),
            }
        }))
    }
}
impl AcceptanceWorkflowDefinitionResolver {
    async fn get_content_by_name(
        &self,
        name: &WorkflowDefinitionName,
    ) -> Result<WorkflowDefinitionContent, WorkflowError> {
        let workflow_name = name.as_str();
        if matches!(
            workflow_name,
            "singleton-loop" | "retry-agent" | "isolated-retry-agent"
        ) {
            use crate::domain::workflow::{
                value_objects::{SessionLifetime, ValueRef},
                InputParam, SequenceSpec,
            };
            let mut agent = acceptance_session_node("agent", ProviderKind::Claude);

            agent.input.push(InputParam {
                name: "context".into(),
                contract: None,
            });
            let mut child = SequenceChild {
                approval: false,
                isolated: workflow_name == "isolated-retry-agent",
                name: "agent".into(),
                inputs: vec![],
                lifetime: None,
                loop_guard: None,
                next: Next::To(Target::Exit),
            };
            child
                .inputs
                .push(("context".into(), ValueRef::new("request")));
            if workflow_name == "singleton-loop" {
                child.lifetime = Some(SessionLifetime::Singleton);
                child.next = Next::To(Target::Node("agent".into()));
            }
            let main = NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Sequence(SequenceSpec {
                    children: vec![child],
                }),
                ..Default::default()
            };
            return Ok(WorkflowDefinitionContent {
                name: workflow_name.into(),
                description: "Session acceptance".into(),
                nodes: vec![main, agent],
                entry: "main".into(),
                ..Default::default()
            });
        }
        if workflow_name == DEFAULT_CAP_FANOUT_CLAUDE_WORKFLOW {
            let child_names = (0..DEFAULT_CAP_FANOUT_CHILDREN)
                .map(|index| format!("review-{index:02}"))
                .collect::<Vec<_>>();
            let mut nodes = vec![NodeDefinition {
                name: "fanout".to_string(),
                kind: NodeKind::Fanout(FanoutSpec {
                    children: child_names
                        .iter()
                        .map(|name| FanoutChild {
                            approval: true,
                            ..FanoutChild::reference(name)
                        })
                        .collect(),
                }),
                input: Vec::new(),
            }];
            nodes.extend(
                child_names
                    .iter()
                    .map(|name| acceptance_session_node(name, ProviderKind::Claude)),
            );
            return Ok(WorkflowDefinitionContent {
                name: workflow_name.to_string(),
                description: "Workflow control-plane product acceptance".to_string(),
                schemas: Default::default(),
                nodes,
                entry: "fanout".to_string(),
            });
        }
        let fanout_provider = match workflow_name {
            APPROVAL_FANOUT_CLAUDE_WORKFLOW => Some(ProviderKind::Claude),
            APPROVAL_FANOUT_CODEX_WORKFLOW => Some(ProviderKind::Codex),
            _ => None,
        };
        if let Some(provider) = fanout_provider {
            return Ok(WorkflowDefinitionContent {
                name: workflow_name.to_string(),
                description: "Workflow control-plane product acceptance".to_string(),
                schemas: Default::default(),
                nodes: vec![
                    NodeDefinition {
                        name: "fanout".to_string(),
                        kind: NodeKind::Fanout(FanoutSpec {
                            children: vec![
                                FanoutChild {
                                    approval: true,
                                    ..FanoutChild::reference("review-a")
                                },
                                FanoutChild {
                                    approval: true,
                                    ..FanoutChild::reference("review-b")
                                },
                            ],
                        }),
                        input: Vec::new(),
                    },
                    acceptance_session_node("review-a", provider),
                    acceptance_session_node("review-b", provider),
                ],
                entry: "fanout".to_string(),
            });
        }
        let artifact_provider = match workflow_name {
            ARTIFACT_CLAUDE_WORKFLOW | APPROVAL_ARTIFACT_CLAUDE_WORKFLOW => {
                Some(ProviderKind::Claude)
            }
            ARTIFACT_CODEX_WORKFLOW | APPROVAL_ARTIFACT_CODEX_WORKFLOW => Some(ProviderKind::Codex),
            _ => None,
        };
        if let Some(provider) = artifact_provider {
            let completion = matches!(
                workflow_name,
                APPROVAL_ARTIFACT_CLAUDE_WORKFLOW | APPROVAL_ARTIFACT_CODEX_WORKFLOW
            );
            let mut node = acceptance_session_node("agent", provider);
            let NodeKind::Session { artifact, .. } = &mut node.kind else {
                unreachable!()
            };
            *artifact = Some("acceptance-result".to_string());
            return Ok(WorkflowDefinitionContent {
                name: workflow_name.to_string(),
                description: "Workflow control-plane product acceptance".to_string(),
                schemas: [(
                    "acceptance-result".to_string(),
                    SchemaDef::Object {
                        properties: [("result".to_string(), SchemaDef::String { r#enum: None })]
                            .into_iter()
                            .collect(),
                        required: ["result".to_string()].into_iter().collect(),
                    },
                )]
                .into_iter()
                .collect(),
                nodes: acceptance_nodes(node, completion),
                entry: if completion { "main" } else { "agent" }.into(),
            });
        }
        let (provider, completion, chained) = match workflow_name {
            AUTO_CLAUDE_WORKFLOW => (ProviderKind::Claude, false, false),
            AUTO_CODEX_WORKFLOW => (ProviderKind::Codex, false, false),
            AUTO_CHAIN_CLAUDE_WORKFLOW => (ProviderKind::Claude, false, true),
            AUTO_CHAIN_CODEX_WORKFLOW => (ProviderKind::Codex, false, true),
            APPROVAL_CLAUDE_WORKFLOW => (ProviderKind::Claude, true, false),
            APPROVAL_CODEX_WORKFLOW => (ProviderKind::Codex, true, false),
            _ => {
                return Err(WorkflowError::Validation(format!(
                    "unknown acceptance workflow '{workflow_name}'"
                )));
            }
        };
        // 直列は root sequence の隣接辺（rules 無し = リストの次へ）で表現する。
        let nodes = if chained {
            vec![
                NodeDefinition {
                    name: "main".to_string(),
                    kind: NodeKind::Sequence(SequenceSpec {
                        children: vec![
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "agent-first".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: Next::To(Target::Node("agent-second".into())),
                            },
                            SequenceChild {
                                approval: false,
                                isolated: false,
                                name: "agent-second".into(),
                                inputs: vec![],
                                lifetime: None,
                                loop_guard: None,
                                next: Next::To(Target::Exit),
                            },
                        ],
                    }),
                    input: Vec::new(),
                },
                acceptance_session_node("agent-first", provider),
                acceptance_session_node("agent-second", provider),
            ]
        } else {
            acceptance_nodes(acceptance_session_node("agent", provider), completion)
        };
        let entry = nodes[0].name.clone();
        Ok(WorkflowDefinitionContent {
            name: workflow_name.to_string(),
            description: "Workflow control-plane product acceptance".to_string(),
            schemas: Default::default(),
            nodes,
            entry,
        })
    }
}

pub(crate) struct AcceptanceManagedWorktreeResolver;

struct AcceptanceWorkspaceNodeActionResolver(Arc<LocalEventStore>);

#[async_trait::async_trait]
impl WorkspaceNodeActionResolver for AcceptanceWorkspaceNodeActionResolver {
    async fn resolve_approval_target(
        &self,
        _worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceNodeApprovalTarget, WorkflowError> {
        use crate::adaptor::gateway::workflow::fact_log;
        let backend = fact_log::FactLogReadBackend::Live(self.0.clone());
        let execution_id = backend
            .tree_id_for_node(node_id)
            .await
            .map_err(WorkflowError::from)?
            .ok_or_else(|| WorkflowError::NotFound(node_id.to_string()))?;
        let node_name = fact_log::read_tree_records_from(&backend, &execution_id)
            .await
            .map_err(WorkflowError::from)?
            .into_iter()
            .find(|record| record.meta.node_execution_id == node_id)
            .map(|record| record.meta.node_name)
            .ok_or_else(|| WorkflowError::NotFound(node_id.to_string()))?;
        Ok(WorkspaceNodeApprovalTarget {
            execution_id,
            node_name,
            node_execution_id: node_id.to_string(),
        })
    }

    async fn resolve_retry_target(
        &self,
        _worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceNodeRetryTarget, WorkflowError> {
        Ok(WorkspaceNodeRetryTarget {
            execution_id: crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend::Live(
                self.0.clone(),
            )
            .tree_id_for_node(node_id)
            .await
            .map_err(WorkflowError::from)?
            .ok_or_else(|| WorkflowError::NotFound(node_id.to_string()))?,
            node_execution_id: node_id.to_string(),
        })
    }

    async fn resolve_session_rename_target(
        &self,
        _worktree_path: &str,
        node_id: &str,
    ) -> Result<WorkspaceSessionNodeRenameTarget, WorkflowError> {
        Ok(WorkspaceSessionNodeRenameTarget {
            agent_session_id: node_id.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl ManagedWorktreeService for AcceptanceManagedWorktreeResolver {
    async fn resolve(
        &self,
        path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        Ok(crate::domain::workflow::ManagedWorktree::new(
            path.into(),
            path.into(),
            crate::domain::workflow::RepositoryTrust::Undecided,
        ))
    }
    async fn has_repository_layer(
        &self,
        _: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        Ok(false)
    }
}

pub struct WorkflowControlPlaneAcceptanceHost {
    retrying: Arc<crate::usecase::retry::Retrying>,
    startup: Option<Arc<crate::usecase::workflow::startup::WorkflowStartupUsecase>>,
    store: Arc<LocalEventStore>,
    execution_reads: Arc<crate::adaptor::gateway::workspace_tree::execution_reads::ExecutionReads>,
    workspace_node_commands: Arc<WorkspaceNodeCommandUsecase>,
    writer_lock_path: std::path::PathBuf,
    terminal: TerminalSurfaceRuntime,
    exit_observer: tokio::task::JoinHandle<()>,
    exit_observer_cancellation:
        Arc<dyn crate::domain::terminal_surface::gateway::TerminalSurfaceEventCancellation>,
    provider_sessions: Arc<AgentSessionUsecase>,
    provider_launch: Arc<AgentSessionLaunchUsecase>,
    pub provider_ingress: Arc<crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecase>,
    pub provider_launch_bindings: Arc<crate::usecase::provider_lifecycle::ProviderLifecycleUsecase>,
    provider_lifecycle: Arc<AgentSessionLifecycleUsecase>,
    _runtime: Arc<WorkflowRuntimeUsecase>,
    local_api: Arc<LocalApiServer>,
    local_api_base_url: String,
    local_api_token: String,
    workflow_read: Arc<crate::usecase::workflow::WorkflowUsecase>,
}

impl WorkflowControlPlaneAcceptanceHost {
    pub fn start(config: AgentSessionTuiAcceptanceConfig) -> Result<Self, String> {
        Self::start_with_repositories(
            config,
            Arc::new(AcceptanceWorkflowDefinitionResolver),
            Arc::new(AcceptanceManagedWorktreeResolver),
        )
    }

    pub fn start_codex(
        root: &std::path::Path,
        executable: std::path::PathBuf,
    ) -> Result<Self, String> {
        use crate::adaptor::gateway::{
            app_config::{config_models::ReleashConfig, AppConfig},
            workflow::{
                worktree_gateway::AppConfigManagedWorktreeResolver,
                WorkflowDefinitionFileRepository,
            },
        };
        let data_dir = crate::test_support::agent_tui_fixture::provider_data_dir(root);
        let workflows = data_dir.join("acceptance-workflows");
        std::fs::create_dir_all(&workflows).map_err(|e| e.to_string())?;
        std::fs::write(workflows.join(format!("{AUTO_CODEX_WORKFLOW}.yml")),
            "description: Codex session\nnodes:\n  main:\n    session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}\n"
        ).map_err(|e| e.to_string())?;
        let mut config = ReleashConfig::default();
        config
            .app
            .last_repo_paths
            .push(root.to_string_lossy().into_owned());
        let app = Arc::new(AppConfig::new(config, data_dir.join("releash.toml")));
        Self::start_with_repositories(
            AgentSessionTuiAcceptanceConfig {
                data_dir,
                claude_executable: None,
                codex_executable: Some(executable),
                provider_search_path: None,
                provider_refresh_search_path: None,
                claude_config_dir: root.join("claude-home"),
                codex_home: root.join("codex-home"),
            },
            Arc::new(WorkflowDefinitionFileRepository),
            Arc::new(AppConfigManagedWorktreeResolver::new(
                Arc::new(crate::adaptor::controller::wiring::build_repository_usecase()),
                app,
            )),
        )
    }

    fn start_with_repositories(
        config: AgentSessionTuiAcceptanceConfig,
        definitions: Arc<dyn WorkflowDefinitionRepository>,
        worktrees: Arc<dyn ManagedWorktreeService>,
    ) -> Result<Self, String> {
        let work = crate::terminal_surface::initialize_background_work_for_acceptance();
        std::fs::create_dir_all(&config.data_dir).map_err(|error| error.to_string())?;
        let store = LocalEventStore::open(LocalEventStoreConfig::production(
            config.data_dir.clone(),
            std::sync::Arc::new(crate::common::retry::RetryLimiter::new()),
        ))
        .map_err(|error| error.to_string())?;
        let terminal = TerminalSurfaceRuntime::new(
            work.clone(),
            config.data_dir.clone(),
            crate::test_support::terminal_config(""),
        );
        let execution_reads =
            crate::adaptor::gateway::workspace_tree::execution_reads::ExecutionReads::new(
                store.clone(),
            );
        let workspace_state = Arc::new(
            crate::adaptor::gateway::workspace_state::WorkspaceStateStore::with_store(
                store.clone(),
            ),
        );
        let session_tabs = crate::usecase::workspace_state::session_tabs::SessionTabsUsecase::new(
            workspace_state.clone(),
            crate::adaptor::gateway::workspace_tree::SqliteWorkspaceTreeRepository::with_reads(
                execution_reads.clone(),
                work.failures.clone(),
            ),
            terminal.subscriptions(),
        );
        let launch_git = Arc::new(crate::adaptor::gateway::repository::git::GitGateway::new(
            Arc::new(crate::adaptor::gateway::app_config::AppConfig::new(
                Default::default(),
                std::path::PathBuf::new(),
            )),
        ));
        let composition = compose_agent_sessions(AgentSessionCompositionInput {
            failures: work.failures.clone(),
            session_tabs: session_tabs.clone(),
            git: launch_git.clone(),
            config_mutation: Default::default(),
 hook_token: std::sync::Arc::<str>::from("hook-token"),
launch_retention: crate::adaptor::controller::agent_session_launch_retention::run(crate::infrastructure::timer::delays(crate::adaptor::controller::agent_session_launch_retention::RETENTION)),
            retrying: work.retrying.clone(),
            state_publisher: None,
			execution_reads: execution_reads.clone(),
			data_dir: config.data_dir.clone(),
				provider_executable_config: Arc::new(
					crate::adaptor::gateway::agent_session::InMemoryProviderExecutableConfigRepository::new(
						config.claude_executable.as_ref().map(|path| path.to_string_lossy().into_owned()),
						config.codex_executable.as_ref().map(|path| path.to_string_lossy().into_owned()),
					)
					.map_err(|error| format!("Provider executable Config初期化失敗: {error:?}"))?,
				),
				provider_executable_probe: Arc::new(
					crate::adaptor::gateway::agent_session::LocalProviderExecutableProbeGateway::with_search_path(
						config.provider_search_path,
					),
				),
			claude_config_dir: config.claude_config_dir,
			codex_home: config.codex_home,
			cli_binary: "releash-dev".to_string(),
			terminal: terminal.application(),
			subscriptions: crate::acceptance_test_support::state_subscriptions(),
		})
		.map_err(|error| format!("Provider availability初期化失敗: {error:?}"))?;

        let workflows_dir = config.data_dir.join("acceptance-workflows");
        let node_processes = Arc::new(
            crate::adaptor::gateway::workflow::node_process::WorkflowNodeProcesses::with_git(
                launch_git,
                config.data_dir.clone(),
                Some(terminal.application()),
            ),
        );
        let dependencies =
            crate::adaptor::gateway::workflow::workflow_host::WorkflowRuntimeDependencies {
                store: Some(store.clone()),
                secrets: None,
                state_changes: crate::acceptance_test_support::state_subscriptions(),
            };
        use crate::adaptor::gateway::workflow::{
            prompt_file_repository::WorkflowPromptFileRepository,
            runtime_command_gateway::{
                ExecutionTreeFactRepository, NodeDefinitionIds, NodeExecutionIds,
            },
            startup_repository::StoredWorkflowStartupRepository,
        };
        use crate::usecase::workflow::execution_progress::{
            ExecutionProgressDependencies, ExecutionProgressUsecase,
        };
        let prompts = Arc::new(WorkflowPromptFileRepository);
        let gateway = Arc::new(WorkflowRuntimeCommandGateway::new(
            dependencies.clone(),
            work.retrying.clone(),
        ));
        let isolated =
            Arc::new(crate::adaptor::gateway::workflow::RepositoryIsolatedWorktreeGateway);
        let progress = ExecutionProgressUsecase::new(ExecutionProgressDependencies {
            retrying: work.retrying.clone(),
            trees: Arc::new(ExecutionTreeFactRepository::new(Some(store.clone()))),
            sessions: Arc::new(crate::usecase::agent_session::WorkflowNodeSessions::new(
                composition.launch.clone(),
                composition.initial_instruction.clone(),
                composition.lifecycle.clone(),
                Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
            )),
            commands: node_processes.clone(),
            processes: node_processes,
            isolated_worktrees: isolated.clone(),
            clock: gateway.clone(),
            secrets: gateway.clone(),
            node_execution_ids: Arc::new(NodeExecutionIds),
            definition_ids: Arc::new(NodeDefinitionIds),
            provider_events: gateway,
            daemon: crate::adaptor::gateway::daemon::serving(),
            state_changes: dependencies.state_changes,
        });
        let startup = Some(Arc::new(
            crate::usecase::workflow::startup::WorkflowStartupUsecase::new(
                Arc::new(StoredWorkflowStartupRepository(store.clone())),
                progress.clone(),
            ),
        ));
        let runtime = Arc::new(WorkflowRuntimeUsecase::new_with_worktree_operations(
            work.retrying.clone(), progress,
            Arc::new(crate::adaptor::gateway::app_config::AppConfig::new(Default::default(), config.data_dir.clone())),
            Arc::new(crate::adaptor::gateway::workflow::ExecutionTreeArchiveFactRepository::new(store.clone())),
            Arc::new(crate::usecase::worktree_operation::WorktreeOperations::new(Arc::new(crate::adaptor::gateway::repository::worktree_operation::FileWorktreeOperationLocks::new(&config.data_dir)))),
            session_tabs, composition.availability_reader.clone(), prompts, crate::domain::workflow::DefinitionOrigins::new(
                crate::domain::workflow::WorkflowDirectory::new(workflows_dir.clone()),
                crate::test_support::integration::workflow::builtin_directory(),
            ),
            definitions, worktrees
        ));
        let workspace_node_commands = Arc::new(WorkspaceNodeCommandUsecase::new(
            Arc::new(AcceptanceWorkspaceNodeActionResolver(store.clone())),
            runtime.clone(),
            composition.rename.clone(),
        ));
        composition.execution_tree_stops.bind(runtime.clone());
        composition
            .execution_tree_registrations
            .bind(runtime.clone());

        std::fs::create_dir_all(&workflows_dir).map_err(|error| error.to_string())?;
        let workflow_read = Arc::new(crate::acceptance_test_support::workflow_read(
            execution_reads.clone(),
            Some(workflows_dir),
        ));
        let (binding, daemon) =
            crate::acceptance_test_support::client_binding(config.data_dir.clone())
                .map_err(|error| error.to_string())?;
        let port = binding.port();
        let token = binding.client_bearer_token();
        let mut dependencies =
            crate::acceptance_test_support::build_client_dependencies(config.data_dir.clone());
        dependencies.daemon = daemon;
        dependencies.workspace_state_store = Some(workspace_state.clone());
        dependencies.workflow_runtime_usecase = Some(runtime.clone());
        dependencies.agent_session_lifecycle_usecase = Some(composition.lifecycle.clone());
        dependencies.workspace_node_command_usecase = Some(workspace_node_commands.clone());
        let mut dispatch = crate::adaptor::controller::client::ClientCommandDispatch::new(
            dependencies.daemon.clone(),
        )
        .with_state_publisher(terminal.subscriptions());
        dispatch.register_dependencies(&dependencies);
        let presenter = terminal.presenter();
        let subscriptions = terminal.subscriptions();
        let openings = Arc::new(
            crate::usecase::agent_session::AgentSessionOpeningUsecase::new(
                Arc::new(crate::adaptor::gateway::identity::RandomIdentityIssuer),
                composition.sessions.clone(),
                composition.lifecycle.clone(),
                subscriptions.clone(),
            ),
        );
        let state = subscriptions
            .with_session_openings(openings.clone())
            .with_reads(
                Arc::new(AcceptanceWorkflowStateReads(
                    workflow_read.clone(),
                    composition.read.clone(),
                    openings,
                    workspace_state,
                )),
                None,
                vec![],
                String::new(),
            );
        let subscriptions = terminal.terminal_subscriptions();
        let client = crate::adaptor::controller::api::ClientApiDeps::new(
            Arc::new(dispatch),
            crate::adaptor::controller::daemon::client_priority_interceptor(),
        )
        .with_provider_lifecycle(composition.lifecycle_ingress.clone())
        .with_state_subscriptions(
            crate::adaptor::controller::api::StateSubscriptionDeps::new(
                state,
                presenter,
                subscriptions,
            ),
        );
        let router = crate::adaptor::controller::api::build_router(
            crate::adaptor::controller::api::auth::ClientTokens {
                operator: token.clone(),
                hook: binding.hook_bearer_token(),
            },
            Some(client),
            crate::adaptor::controller::daemon::default_timeout(),
        );
        let local_api = binding
            .start(router, &tokio::runtime::Handle::current())
            .inspect(|server| {
                server.publish_discovery().unwrap();
            })
            .unwrap();

        let terminal_events = terminal.application().subscribe_events();
        let exit_observer_cancellation = terminal_events.cancellation.clone();
        let exit_observer = tokio::spawn(
			crate::adaptor::controller::agent_session_terminal_observer::run_agent_session_terminal_observer(
				terminal_events,
				composition.exit.clone(),
            composition.program_status.clone(),
			),
		);

        Ok(Self {
            retrying: work.retrying.clone(),
            startup,
            store,
            execution_reads,
            workspace_node_commands,
            writer_lock_path: config.data_dir.join("local-event-store.lock"),
            terminal,
            exit_observer,
            exit_observer_cancellation,
            provider_sessions: composition.sessions,
            provider_launch: composition.launch,
            provider_ingress: composition.lifecycle_ingress,
            provider_launch_bindings: composition.provider_lifecycle,
            provider_lifecycle: composition.lifecycle,
            _runtime: runtime,
            local_api,
            local_api_base_url: format!("http://127.0.0.1:{port}"),
            local_api_token: token.token().to_string(),
            workflow_read,
        })
    }

    pub fn terminal(&self) -> &TerminalSurfaceRuntime {
        &self.terminal
    }

    pub async fn start_auto_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => AUTO_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => AUTO_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    pub async fn start_auto_chain_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => AUTO_CHAIN_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => AUTO_CHAIN_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    pub async fn start_approval_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => APPROVAL_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => APPROVAL_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    pub async fn start_approval_fanout_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => APPROVAL_FANOUT_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => APPROVAL_FANOUT_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    #[doc(hidden)]
    pub async fn start_default_capacity_fanout_workflow(
        &self,
        worktree_path: &str,
    ) -> Result<String, String> {
        self.start_named_workflow(worktree_path, DEFAULT_CAP_FANOUT_CLAUDE_WORKFLOW)
            .await
    }

    pub async fn start_artifact_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => ARTIFACT_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => ARTIFACT_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    pub async fn start_approval_artifact_workflow(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
    ) -> Result<String, String> {
        let workflow_name = match provider {
            AcceptanceProvider::Claude => APPROVAL_ARTIFACT_CLAUDE_WORKFLOW,
            AcceptanceProvider::Codex => APPROVAL_ARTIFACT_CODEX_WORKFLOW,
        };
        self.start_named_workflow(worktree_path, workflow_name)
            .await
    }

    pub async fn start_session_workflow(
        &self,
        path: &str,
        singleton: bool,
    ) -> Result<String, String> {
        self.start_named_workflow(
            path,
            if singleton {
                "singleton-loop"
            } else {
                "retry-agent"
            },
        )
        .await
    }

    pub async fn start_isolated_session_workflow(&self, path: &str) -> Result<String, String> {
        self.start_named_workflow(path, "isolated-retry-agent")
            .await
    }

    async fn start_named_workflow(
        &self,
        worktree_path: &str,
        workflow_name: &str,
    ) -> Result<String, String> {
        let value = self.call("start_workflow", serde_json::json!({"workflowName":workflow_name,"worktreePath":worktree_path,"request":"acceptance initial instruction"})).await?;
        serde_json::from_value::<StartWorkflowResponse>(value)
            .map(|response| response.execution_id)
            .map_err(|error| error.to_string())
    }

    pub async fn execution(
        &self,
        execution_id: &str,
    ) -> Result<Option<AcceptanceWorkflowExecution>, String> {
        let target = crate::usecase::state_subscription::SubscriptionTarget::WorkflowExecution(
            execution_id.to_string(),
        );
        let value = crate::client_api_acceptance::read_state(&self.client(), &target.to_string())
            .await
            .map_err(|error| error.to_string())?;
        let value = value["value"].clone();
        if value.is_null() {
            return Ok(None);
        }
        serde_json::from_value::<ExecutionResponse>(value)
            .map(|response| Some(response.into()))
            .map_err(|error| error.to_string())
    }

    pub async fn recover_startup(&self) -> Result<(), String> {
        let Some(startup) = &self.startup else {
            return Ok(());
        };
        crate::adaptor::controller::workflow_startup::recover(&self.retrying, startup)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn workflow_log(&self, execution_id: &str) -> Result<Vec<serde_json::Value>, String> {
        use crate::adaptor::gateway::local_event_store::{node_events, reader};
        use crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend;
        let id = crate::domain::workflow::ExecutionTreeId::new(execution_id)
            .map_err(|error| error.to_string())?;
        let rows = FactLogReadBackend::Live(self.store.clone())
            .run_indexed(move |connection| {
                node_events::read_tree(connection, id.as_str())
                    .map_err(|error| reader::storage_unavailable(&error))
            })
            .await
            .map_err(|error| error.to_string())?;
        rows.into_iter()
            .map(|row| {
                let mut payload: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_str(&row.detail).map_err(|error| error.to_string())?;
                payload.insert("nodeExecutionId".into(), row.node_execution_id.into());
                payload.insert("nodeName".into(), row.node_name.into());
                payload.insert("kind".into(), row.kind.into());
                payload.insert("attempt".into(), row.attempt.into());
                payload.insert("event".into(), row.event_type.into());
                Ok(serde_json::Value::Object(payload))
            })
            .collect()
    }

    pub async fn execution_direct(
        &self,
        execution_id: &str,
    ) -> Result<Option<AcceptanceWorkflowExecution>, String> {
        use crate::adaptor::gateway::workflow::runtime_command_gateway::ExecutionTreeFactRepository;
        use crate::domain::workflow::{ExecutionTreeId, ExecutionTreeRepository};
        let id =
            ExecutionTreeId::new(execution_id.to_owned()).map_err(|error| error.to_string())?;
        let repository = ExecutionTreeFactRepository::new(Some(self.store.clone()));
        let tree = repository
            .find(&id)
            .await
            .map_err(|error| error.to_string())?;
        Ok(tree
            .filter(|(tree, _)| tree.is_active())
            .map(|(tree, _)| acceptance_execution_from_runtime(tree.read_model())))
    }

    pub async fn submit(&self, node_execution_id: &str) -> Result<(), String> {
        self.call(
            "workflow_submit_output",
            serde_json::json!({"nodeExecutionId":node_execution_id,"artifact":null}),
        )
        .await
        .map(|_| ())
    }

    pub async fn submit_artifact(
        &self,
        node_execution_id: &str,
        contract: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        self.call("workflow_submit_output",serde_json::json!({"nodeExecutionId":node_execution_id,"artifact":{"contract":contract,"value":value}})).await.map(|_| ())
    }

    pub async fn approve(&self, execution_id: &str, node_execution_id: &str) -> Result<(), String> {
        let execution = self
            .workflow_read
            .get_execution_state(execution_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "execution not found".to_string())?;
        self.call(
            "approve_workspace_node",
            serde_json::json!({"worktreePath":execution.worktree_path,"nodeId":node_execution_id}),
        )
        .await
        .map(|_| ())
    }

    pub async fn retry(&self, execution_id: &str, node_execution_id: &str) -> Result<(), String> {
        let execution = self
            .workflow_read
            .get_execution_state(execution_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "execution not found".to_string())?;
        self.call(
            "retry_workspace_node",
            serde_json::json!({"worktreePath":execution.worktree_path,"nodeId":node_execution_id}),
        )
        .await
        .map(|_| ())
    }

    pub async fn retry_workspace_node_from_tauri(
        &self,
        worktree_path: &str,
        node_id: &str,
    ) -> Result<(), String> {
        crate::adaptor::controller::client::workspace_tree::retry_workspace_node_shared(
            &self.workspace_node_commands,
            worktree_path.to_string(),
            node_id.to_string(),
        )
        .await
        .map_err(|error| error.to_string())
    }

    pub async fn launch_manual_agent_session(
        &self,
        worktree_path: &str,
        provider: AcceptanceProvider,
        caller_request_id: &str,
    ) -> Result<String, String> {
        self.provider_launch
            .launch_standalone(AgentSessionLaunchRequest {
                workspace: WorkspaceIdentity::new(worktree_path),
                worktree_path: worktree_path.to_string(),
                provider: match provider {
                    AcceptanceProvider::Claude => ProviderKind::Claude,
                    AcceptanceProvider::Codex => ProviderKind::Codex,
                },
                rows: 24,
                cols: 80,
                caller_request_id: caller_request_id.to_string(),
                pane: None,
            })
            .await
            .map(|session| session.session().id().to_string())
            .map_err(|error| format!("{error:?}"))
    }

    pub async fn place_session_tab(&self, path: &str, session: &str) {
        use crate::adaptor::presenter::client as wire;
        let mut state = self.workspace_state(path).await;
        state.pane_layout = Some(wire::PaneLayout {
            node: Some(wire::pane_layout::Node::Pane(wire::Pane {
                id: "work".into(),
                tabs: vec![
                    wire::PaneTab {
                        id: "selected".into(),
                        kind: wire::PaneTabKind::Session as i32,
                        agent_session_id: Some(session.into()),
                        ..Default::default()
                    },
                    wire::PaneTab {
                        id: "terminal".into(),
                        kind: wire::PaneTabKind::Terminal as i32,
                        ..Default::default()
                    },
                ],
                active_tab: Some("selected".into()),
            })),
        });
        crate::adaptor::presenter::client_calls::call(
            &self.client(),
            wire::command_request::Command::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
                worktree_name: Some(path.into()),
                state: Some(state),
            }),
        )
        .await
        .unwrap();
    }

    async fn workspace_state(
        &self,
        path: &str,
    ) -> crate::adaptor::presenter::client::WorkspaceStateDto {
        use crate::adaptor::presenter::client as wire;
        let snapshot = crate::client_api_acceptance::read_snapshot(
            &self.client(),
            "workspace-state",
            vec![path.into(), path.into()],
        )
        .await
        .unwrap();
        let Some(wire::state_payload::Value::WorkspaceState(state)) = snapshot.value else {
            panic!("expected workspace state")
        };
        state.value.unwrap()
    }

    pub async fn subscribe_workspace_pane(
        &self,
        path: &str,
    ) -> crate::client_api_acceptance::WorkspacePaneSubscription {
        crate::client_api_acceptance::WorkspacePaneSubscription::start(&self.client(), path).await
    }

    pub async fn subscribe_session_node(
        &self,
        node_execution_id: &str,
    ) -> Result<crate::client_api_acceptance::SessionTabSubscription, String> {
        let execution_id = crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend::Live(
            self.store.clone(),
        )
        .tree_id_for_node(node_execution_id)
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "node execution not found".to_string())?;
        let execution = self
            .workflow_read
            .get_execution_state(&execution_id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "execution not found".to_string())?;
        let session_id = execution
            .node_executions
            .iter()
            .find(|node| node.id.as_str() == node_execution_id)
            .and_then(|node| node.session_id.as_deref())
            .ok_or("session missing")?;
        crate::client_api_acceptance::SessionTabSubscription::start(&self.client(), session_id)
            .await
    }
    pub async fn resume_session_node(&self, node_execution_id: &str) -> Result<(), String> {
        self.subscribe_session_node(node_execution_id)
            .await?
            .wait_ready()
            .await
    }

    pub async fn archive_agent_session(&self, agent_session_id: &str) -> Result<(), String> {
        let session = self
            .provider_sessions
            .find(agent_session_id)
            .await
            .map_err(|error| format!("{error:?}"))?
            .ok_or_else(|| "agent session not found".to_string())?;
        self._runtime
            .archive_execution_tree(session.session().tree_location().tree_id())
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn restore_agent_session(&self, agent_session_id: &str) -> Result<(), String> {
        self.provider_lifecycle
            .restore(
                agent_session_id,
                24,
                80,
                &format!("acceptance-restore-{agent_session_id}"),
            )
            .await
            .map(|_| ())
            .map_err(|error| format!("{error:?}"))
    }

    pub async fn workspace_node_status(
        &self,
        node_execution_id: &str,
    ) -> Result<Option<AcceptanceWorkspaceNodeStatus>, String> {
        let repository =
            crate::adaptor::gateway::workspace_tree::SqliteWorkspaceTreeRepository::with_reads(
                self.execution_reads.clone(),
                std::sync::Arc::new(
                    crate::adaptor::gateway::failure_records::FailureRecordStore::default(),
                ),
            );
        let backend = crate::adaptor::gateway::workflow::fact_log::FactLogReadBackend::Live(
            self.store.clone(),
        );
        let Some(tree_id) = backend
            .tree_id_for_node(node_execution_id)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let Some(tree) =
            crate::adaptor::gateway::workflow::fact_log::fold_tree_from(&backend, &tree_id)
                .await
                .map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let workspace =
            crate::domain::workspace_tree::WorkspaceIdentity::new(&tree.root.workspace_identity);
        let tree = repository
            .load_trees(&[workspace])
            .await
            .remove(0)
            .map_err(|error| error.to_string())?;
        Ok(tree
            .nodes()
            .iter()
            .find(|node| node.node_execution_id.as_deref() == Some(node_execution_id))
            .map(|node| match node.status_classification {
                WorkspaceNodeStatusClassification::Active => AcceptanceWorkspaceNodeStatus::Active,
                WorkspaceNodeStatusClassification::Attention => {
                    AcceptanceWorkspaceNodeStatus::Attention
                }
                WorkspaceNodeStatusClassification::Idle => AcceptanceWorkspaceNodeStatus::Idle,
            }))
    }

    pub async fn execution_fact_event_types(&self, tree_id: &str) -> Result<Vec<String>, String> {
        crate::adaptor::gateway::workflow::fact_log::read_tree_records(&self.store, tree_id)
            .await
            .map(|records| {
                records
                    .into_iter()
                    .map(|record| fact_codec::event_type(&record.fact).to_string())
                    .collect()
            })
            .map_err(|error| error.to_string())
    }

    pub async fn provider_session_id(&self, agent_session_id: &str) -> Option<String> {
        self.provider_sessions
            .find(agent_session_id)
            .await
            .unwrap()
            .unwrap()
            .session()
            .provider_session_id()
            .map(str::to_owned)
    }

    pub async fn agent_session_lifecycle(
        &self,
        agent_session_id: &str,
    ) -> Result<Option<AcceptanceAgentSessionAvailability>, String> {
        let session = self
            .provider_sessions
            .find(agent_session_id)
            .await
            .map_err(|error| format!("{error:?}"))?;
        Ok(session.map(|session| match session.session().lifecycle() {
            AgentSessionLifecycle::Open => AcceptanceAgentSessionAvailability::Open,
            AgentSessionLifecycle::Paused => AcceptanceAgentSessionAvailability::Paused,
            AgentSessionLifecycle::Archived => AcceptanceAgentSessionAvailability::Archived,
        }))
    }

    pub async fn agent_session_has_active_launch_binding(
        &self,
        agent_session_id: &str,
    ) -> Result<bool, String> {
        let session = self
            .provider_sessions
            .find(agent_session_id)
            .await
            .map_err(|error| format!("{error:?}"))?
            .ok_or_else(|| format!("AgentSession '{agent_session_id}' not found"))?;
        let scope =
            ProviderLifecycleScope::new(agent_session_id).map_err(|error| error.to_string())?;
        self.provider_launch_bindings
            .active_launch_id(session.session().provider(), &scope)
            .await
            .map(|slot| slot.is_some())
            .map_err(|error| format!("{error:?}"))
    }

    pub fn active_provider_process_count(&self) -> usize {
        self.terminal
            .application()
            .summaries()
            .into_iter()
            .filter(|surface| {
                matches!(
                    surface.owner,
                    crate::domain::terminal_surface::TerminalSurfaceOwner::Session { .. }
                ) && !surface.process_state.is_exited()
            })
            .count()
    }

    fn client(&self) -> crate::client_api_acceptance::NativeClient {
        crate::client_api_acceptance::connect_client(
            &crate::client_api_acceptance::ClientEndpoint {
                url: self.local_api_base_url.clone(),
                token: self.local_api_token.clone(),
            },
        )
    }

    async fn call(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
        crate::client_api_acceptance::request_client(&self.client(), name, args)
            .await
            .map_err(|error| error.to_string())
    }

    #[allow(deprecated)]
    pub async fn shutdown(self) -> Result<(), String> {
        let Self {
            retrying,
            startup,
            store,
            execution_reads,
            workspace_node_commands,
            writer_lock_path,
            terminal,
            exit_observer,
            exit_observer_cancellation,
            provider_sessions,
            provider_launch,
            provider_ingress,
            provider_launch_bindings,
            provider_lifecycle,
            _runtime,
            local_api,
            local_api_base_url: _,
            local_api_token: _,
            workflow_read,
        } = self;
        _runtime.shutdown_active_commands().await;
        exit_observer_cancellation.cancel();
        exit_observer
            .await
            .map_err(|error| format!("join AgentSession exit observer: {error}"))?;
        terminal.shutdown()?;
        local_api
            .shutdown_and_wait()
            .await
            .map_err(|error| format!("join local API server: {error}"))?;
        drop((
            local_api,
            _runtime,
            startup,
            retrying,
            provider_sessions,
            provider_launch,
            provider_ingress,
            provider_launch_bindings,
            provider_lifecycle,
            terminal,
            store,
            execution_reads,
            workspace_node_commands,
            workflow_read,
        ));
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let writer_lock = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&writer_lock_path)
                    .map_err(|error| error.to_string())?;
                if fs2::FileExt::try_lock_exclusive(&writer_lock).is_ok() {
                    fs2::FileExt::unlock(&writer_lock).map_err(|error| error.to_string())?;
                    return Ok::<(), String>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "timed out waiting for Local Event Store shutdown".to_string())??;
        Ok(())
    }
}

fn acceptance_execution_from_runtime(
    snapshot: crate::domain::workflow::ExecutionTree,
) -> AcceptanceWorkflowExecution {
    AcceptanceWorkflowExecution {
        id: snapshot.id,
        status: match snapshot.status {
            ExecutionStatus::Running => AcceptanceWorkflowExecutionStatus::Running,
            ExecutionStatus::Completed => AcceptanceWorkflowExecutionStatus::Completed,
            ExecutionStatus::Unreadable => AcceptanceWorkflowExecutionStatus::Unreadable,
        },
        node_executions: snapshot
            .node_executions
            .into_iter()
            .map(|node| {
                let can_retry = node.can_retry();
                AcceptanceNodeExecution {
                    id: node.id.to_string(),
                    node_name: node.node_name,
                    kind: match node.kind {
                        NodeKindName::Command => AcceptanceNodeKind::Command,
                        NodeKindName::Session => AcceptanceNodeKind::Session,
                        NodeKindName::Fanout => AcceptanceNodeKind::Fanout,
                        NodeKindName::Sequence => AcceptanceNodeKind::Sequence,
                    },
                    attempt: node.attempt,
                    status: match node.status {
                        NodeExecutionStatus::Running => AcceptanceNodeExecutionStatus::Running,
                        NodeExecutionStatus::WaitingApproval => {
                            AcceptanceNodeExecutionStatus::WaitingApproval
                        }
                        NodeExecutionStatus::Completed => AcceptanceNodeExecutionStatus::Completed,
                    },
                    agent_session_id: node.session_id,
                    submit_received: matches!(
                        node.completion_signals,
                        NodeCompletionSignalState::SubmitReceived
                            | NodeCompletionSignalState::Ready
                    ),
                    stop_received: matches!(
                        node.completion_signals,
                        NodeCompletionSignalState::StopReceived | NodeCompletionSignalState::Ready
                    ),
                    can_approve: node.status == NodeExecutionStatus::WaitingApproval,
                    can_retry,
                    has_artifact: node.artifact.is_some(),
                    artifact: node
                        .artifact
                        .map(|artifact| fact_codec::workflow_value_to_json(&artifact.value)),
                }
            })
            .collect(),
    }
}

impl From<ExecutionResponse> for AcceptanceWorkflowExecution {
    fn from(value: ExecutionResponse) -> Self {
        Self {
            id: value.id,
            status: match value.status {
                ExecutionStatusResponse::Unreadable => {
                    AcceptanceWorkflowExecutionStatus::Unreadable
                }
                ExecutionStatusResponse::Running => AcceptanceWorkflowExecutionStatus::Running,
                ExecutionStatusResponse::Completed => AcceptanceWorkflowExecutionStatus::Completed,
            },
            node_executions: value
                .node_executions
                .into_iter()
                .map(AcceptanceNodeExecution::from)
                .collect(),
        }
    }
}

impl From<NodeExecutionResponse> for AcceptanceNodeExecution {
    fn from(value: NodeExecutionResponse) -> Self {
        Self {
            id: value.id,
            node_name: value.node_name,
            kind: match value.kind {
                NodeKindResponse::Command => AcceptanceNodeKind::Command,
                NodeKindResponse::Session => AcceptanceNodeKind::Session,
                NodeKindResponse::Fanout => AcceptanceNodeKind::Fanout,
                NodeKindResponse::Sequence => AcceptanceNodeKind::Sequence,
            },
            attempt: value.attempt,
            status: match value.status {
                NodeExecutionStatusResponse::Running => AcceptanceNodeExecutionStatus::Running,
                NodeExecutionStatusResponse::WaitingApproval => {
                    AcceptanceNodeExecutionStatus::WaitingApproval
                }
                NodeExecutionStatusResponse::Completed => AcceptanceNodeExecutionStatus::Completed,
            },
            agent_session_id: value.session_id,
            submit_received: value.submit_received,
            stop_received: value.stop_received,
            can_approve: value.can_approve,
            can_retry: value.can_retry,
            has_artifact: value.has_artifact,
            artifact: value.artifact.map(|artifact| artifact.value),
        }
    }
}

#[cfg(test)]
#[path = "workflow_control_plane_acceptance_test.rs"]
mod workflow_control_plane_acceptance_tests;

struct AcceptanceWorkflowStateReads(
    Arc<crate::usecase::workflow::WorkflowUsecase>,
    Arc<crate::usecase::agent_session::AgentSessionReadUsecase>,
    Arc<crate::usecase::agent_session::AgentSessionOpeningUsecase>,
    Arc<dyn WorkspaceStateRepository>,
);
#[async_trait::async_trait]
impl crate::usecase::state_subscription::StateSubscriptionRead for AcceptanceWorkflowStateReads {
    async fn read(
        &self,
        target: &crate::usecase::state_subscription::SubscriptionTarget,
    ) -> Result<
        crate::usecase::state_subscription::StateValue,
        crate::usecase::state_subscription::StateReadError,
    > {
        use crate::usecase::state_subscription::{StateReadError, StateValue, SubscriptionTarget};
        let result = match target {
            SubscriptionTarget::WorkspaceState(name, path) => {
                return crate::usecase::state_subscription::WorkspaceStateReads::read_workspace_state(&self.0,self.3.as_ref(),name,path).await;
            }
            SubscriptionTarget::SessionTab(id) => {
                return crate::agent_session_tui_acceptance::read_session_tab(&self.1, &self.2, id)
                    .await
            }
            SubscriptionTarget::WorkflowExecution(id) => self
                .0
                .get_execution_state(id)
                .await
                .map(StateValue::WorkflowExecution),
            _ => Err(WorkflowError::NotFound("unknown target".into())),
        };
        result.map_err(|error| StateReadError {
            message: error.to_string(),
            source: error.into(),
        })
    }
    fn repositories(&self) -> Vec<String> {
        vec![]
    }
}
