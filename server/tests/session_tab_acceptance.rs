#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::Value;

use releashd::test_support::integration::client_protocol::{rpc, wire};
fn to_wire<T: prost::Message + Default>(
    value: &impl buffa::Message,
) -> Result<T, connectrpc::ConnectError> {
    T::decode(buffa::Message::encode_to_vec(value).as_slice())
        .map_err(|e| connectrpc::ConnectError::internal(e.to_string()))
}
fn to_rpc<T: buffa::Message>(value: &impl prost::Message) -> Result<T, connectrpc::ConnectError> {
    T::decode_from_slice(&prost::Message::encode_to_vec(value))
        .map_err(|e| connectrpc::ConnectError::internal(e.to_string()))
}
include!(concat!(env!("OUT_DIR"), "/client_calls.rs"));
struct Socket {
    client: rpc::ClientServiceClient<connectrpc::client::HttpClient>,
}
type StateStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = wire::state_payload::Value> + Send>>;
type WorkspaceStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = wire::WorkspaceListSnapshot> + Send>>;
async fn subscribe_state(socket: &Socket, target: &str, args: Vec<String>) -> StateStream {
    let client_id = uuid::Uuid::new_v4().to_string();
    let mut stream = socket
        .client
        .open_state_stream(rpc::OpenStateStreamRequest {
            client_id: client_id.clone(),
            ..Default::default()
        })
        .await
        .unwrap();
    stream
        .message::<rpc::StateSubscriptionEvent>()
        .await
        .unwrap();
    socket
        .client
        .start_state_subscription(rpc::StartStateSubscriptionRequest {
            client_id,
            subscription_id: uuid::Uuid::new_v4().to_string(),
            target: target.into(),
            args,
            ..Default::default()
        })
        .await
        .unwrap();
    Box::pin(futures_util::stream::unfold(
        stream,
        |mut stream| async move {
            loop {
                let item = stream
                    .message::<rpc::StateSubscriptionEvent>()
                    .await
                    .unwrap()?
                    .to_owned_message();
                let event: wire::StateSubscriptionEvent = to_wire(&item).unwrap();
                let payload = match event.event {
                    Some(wire::state_subscription_event::Event::Snapshot(value)) => Some(value),
                    Some(wire::state_subscription_event::Event::Change(value)) => value.payload,
                    _ => None,
                };
                if let Some(wire::StatePayload { value: Some(value) }) = payload {
                    return Some((value, stream));
                }
            }
        },
    ))
}
async fn subscribe_workspaces(socket: &Socket) -> WorkspaceStream {
    Box::pin(
        subscribe_state(socket, "workspaces", vec![])
            .await
            .filter_map(|value| async move {
                match value {
                    wire::state_payload::Value::Workspaces(value) => Some(value),
                    _ => None,
                }
            }),
    )
}
async fn expect_state(
    stream: &mut StateStream,
    phase: &str,
    predicate: impl Fn(&wire::state_payload::Value) -> bool,
) -> wire::state_payload::Value {
    let mut last = None;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let value = stream.next().await.unwrap();
            if predicate(&value) {
                return value;
            }
            last = Some(value);
        }
    })
    .await
    .unwrap_or_else(|_| panic!("state subscription did not reflect {phase}: {last:?}"))
}
async fn expect_workspace(
    stream: &mut WorkspaceStream,
    phase: &str,
    predicate: impl Fn(&wire::WorkspaceListSnapshot) -> bool,
) -> wire::WorkspaceListSnapshot {
    let mut last = None;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let value = stream.next().await.unwrap();
            if predicate(&value) {
                return value;
            }
            last = Some(value);
        }
    })
    .await
    .unwrap_or_else(|_| panic!("workspace subscription did not reflect {phase}: {last:?}"))
}
fn find_worktree<'a>(
    value: &'a wire::WorkspaceListSnapshot,
    path: &str,
) -> Option<&'a wire::WorkspaceWorktreeList> {
    value
        .repositories
        .as_ref()
        .unwrap()
        .items
        .iter()
        .flat_map(|repo| &repo.worktrees.as_ref().unwrap().items)
        .find(|tree| tree.path.as_deref() == Some(path))
}
fn sequence_node<'a>(
    snapshot: &'a wire::WorkspaceListSnapshot,
    worktree: &str,
    node_execution_id: &str,
) -> Option<&'a wire::WorkspaceNode> {
    let tree = find_worktree(snapshot, worktree)?;
    tree.snapshot
        .as_ref()?
        .nodes
        .as_ref()?
        .items
        .iter()
        .filter_map(|item| match item.variant.as_ref()? {
            wire::workspace_tree_item::Variant::Sequence(sequence) => sequence.children.as_ref(),
            _ => None,
        })
        .flat_map(|children| &children.items)
        .find_map(|item| match item.variant.as_ref()? {
            wire::workspace_tree_item::Variant::Node(node)
                if node.node_execution_id.as_deref() == Some(node_execution_id) =>
            {
                Some(node)
            }
            _ => None,
        })
}
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(directory: &Path) -> (Daemon, Value) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_releashd"));
    command
        .arg("--data-dir")
        .arg(directory)
        .env_remove("RELEASH_DATA_DIR")
        .env("SHELL", "/bin/sh")
        .env("XDG_CONFIG_HOME", directory.join("config"))
        .env("HOME", directory)
        .env("CLAUDE_CONFIG_DIR", directory.join(".claude"))
        .env("CODEX_HOME", directory.join(".codex"))
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    wait_for_discovery(Daemon(command.spawn().unwrap()), directory)
}

fn wait_for_discovery(mut child: Daemon, directory: &Path) -> (Daemon, Value) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(
            child.0.try_wait().unwrap().is_none(),
            "daemon exited before discovery"
        );
        if let Ok(bytes) = std::fs::read(directory.join("client-api.json")) {
            if let Ok(discovery) = serde_json::from_slice::<Value>(&bytes) {
                if discovery["pid"].as_u64() == Some(child.0.id() as u64) {
                    return (child, discovery);
                }
            }
        }
        assert!(Instant::now() < deadline, "daemon discovery timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

async fn connect(discovery: &Value) -> Socket {
    use connectrpc::client::{ClientConfig, HttpClient};
    let config = ClientConfig::new(
        format!("http://127.0.0.1:{}", discovery["port"])
            .parse()
            .unwrap(),
    )
    .with_default_header(
        "authorization",
        format!("Bearer {}", discovery["token"].as_str().unwrap()),
    );
    let client = rpc::ClientServiceClient::new(HttpClient::plaintext(), config);
    client.get_server_info(rpc::Unit::default()).await.unwrap();
    Socket { client }
}

async fn quit(daemon: &mut Daemon, socket: &mut Socket) {
    let _ = call(
        &socket.client,
        wire::command_request::Command::StopDaemon(wire::StopDaemonRequest {}),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not finish coordinated shutdown"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

use std::os::unix::fs::PermissionsExt;
use wire::command_request::Command as C;

struct Host {
    daemon: Daemon,
    socket: Socket,
    discovery: Value,
    root: tempfile::TempDir,
    worktree: String,
}

impl Host {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let repository = git2::Repository::init(path.join("repository")).unwrap();
        let signature = git2::Signature::now("acceptance", "test@example.test").unwrap();
        let tree = repository.index().unwrap().write_tree().unwrap();
        repository
            .commit(
                Some("HEAD"),
                &signature,
                &signature,
                "initial",
                &repository.find_tree(tree).unwrap(),
                &[],
            )
            .unwrap();
        let worktree = path.join("repository").to_str().unwrap().to_owned();
        let cli = Path::new(env!("CARGO_BIN_EXE_releash-agent-tui-fixture"));
        let fixture = path.join("provider");
        let quote = |path: &Path| format!("'{}'", path.to_str().unwrap().replace('\'', "'\"'\"'"));
        std::fs::write(&fixture, format!(r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'claude 1.0.0'; exit; fi
control={root}/"$RELEASH_SESSION_ID"
hook() {{
  printf '{{"session_id":"provider-%s","transcript_path":"provider://fixture/%s","hook_event_name":"%s"}}' "$RELEASH_SESSION_ID" "$RELEASH_SESSION_ID" "$1" | {cli} hook receive --provider claude
}}
if [ ! -f {root}/without-conversation ]; then hook SessionStart || exit 90; fi
echo $$ > "$control.ready"
while :; do
  if [ -f "$control.command" ]; then
    command=$(cat "$control.command")
    rm "$control.command"
    case "$command" in
      stop) hook Stop ;;
      exit) exit 0 ;;
      crash) exit 23 ;;
    esac
  fi
  sleep 0.02
done
"#, root = quote(&path), cli = quote(cli))).unwrap();
        std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (daemon, discovery) = start(&path);
        let socket = connect(&discovery).await;
        let host = Self {
            daemon,
            socket,
            discovery,
            root,
            worktree,
        };
        host.command(C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(host.worktree.clone()),
        }))
        .await;
        host.command(C::UpdateProviderExecutable(
            wire::UpdateProviderExecutableRequest {
                provider: Some("claude".into()),
                executable: Some(fixture.to_str().unwrap().into()),
            },
        ))
        .await;
        host
    }

    async fn command(&self, command: C) -> wire::command_result::Command {
        call(&self.socket.client, command).await.unwrap()
    }

    async fn standalone(&self) -> String {
        self.standalone_in(None).await
    }

    async fn standalone_in(&self, pane: Option<&str>) -> String {
        let result = self
            .command(C::CreateAgentSession(wire::CreateAgentSessionRequest {
                pane_id: pane.map(str::to_owned),
                workspace_identity: Some(self.worktree.clone()),
                worktree_path: Some(self.worktree.clone()),
                provider: Some("claude".into()),
                rows: Some(24),
                cols: Some(80),
                caller_request_id: Some(uuid::Uuid::new_v4().to_string()),
            }))
            .await;
        let wire::command_result::Command::CreateAgentSession(selected) = result else {
            panic!("session selection")
        };
        let id = selected.agent_session_id.unwrap();
        self.ready(&id, None).await;
        id
    }

    async fn ready(&self, session: &str, previous: Option<&str>) -> String {
        tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                if let Ok(pid) =
                    std::fs::read_to_string(self.root.path().join(format!("{session}.ready")))
                {
                    if previous != Some(pid.as_str()) {
                        return pid;
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("provider process ready")
    }

    fn provider(&self, session: &str, command: &str) {
        let path = self.root.path().join(format!("{session}.command"));
        let pending = path.with_extension("pending");
        std::fs::write(&pending, command).unwrap();
        std::fs::rename(pending, path).unwrap();
    }

    async fn layout(&self) -> wire::WorkspaceStateDto {
        let mut stream = subscribe_state(
            &self.socket,
            "workspace-state",
            vec![self.worktree.clone(), self.worktree.clone()],
        )
        .await;
        let value = expect_state(
            &mut stream,
            "workspace layout",
            |v| matches!(v, wire::state_payload::Value::WorkspaceState(s) if s.value.is_some()),
        )
        .await;
        let wire::state_payload::Value::WorkspaceState(state) = value else {
            unreachable!()
        };
        state.value.unwrap()
    }

    async fn tabs(&self, session: &str, count: usize) {
        let mut stream = subscribe_state(
            &self.socket,
            "workspace-state",
            vec![self.worktree.clone(), self.worktree.clone()],
        )
        .await;
        expect_state(&mut stream, &format!("{session}: {count} tabs"), |value| {
            matches!(value, wire::state_payload::Value::WorkspaceState(state) if state.value.as_ref().is_some_and(|state| tab_count(state.pane_layout.as_ref(), session) == count))
        }).await;
    }

    async fn assert_single_tab_remains(&self, session: &str) {
        let mut states = subscribe_state(
            &self.socket,
            "workspace-state",
            vec![self.worktree.clone(), self.worktree.clone()],
        )
        .await;
        let observation = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let value = states
                    .next()
                    .await
                    .expect("workspace subscription remains open");
                let wire::state_payload::Value::WorkspaceState(state) = value else {
                    panic!("workspace state")
                };
                assert_eq!(
                    tab_count(
                        state.value.as_ref().and_then(|s| s.pane_layout.as_ref()),
                        session
                    ),
                    1
                );
            }
        })
        .await;
        assert!(
            observation.is_err(),
            "observe the reopened tab for the full interval"
        );
    }

    async fn running_session(&self, session: &str) -> StateStream {
        let mut stream = subscribe_state(&self.socket, "session-tab", vec![session.into()]).await;
        expect_state(&mut stream, "running session", |value| {
            let wire::state_payload::Value::SessionTab(tab) = value else {
                return false;
            };
            tab.session.as_ref().is_some_and(|s| {
                matches!(s.access, Some(wire::session_tab_session::Access::Ready(_)))
                    && s.item.as_ref().and_then(|item| item.availability)
                        == Some(wire::AgentSessionAvailability::Open as i32)
            })
        })
        .await;
        stream
    }

    async fn expect_exit(mut stream: StateStream, removed: bool) {
        expect_state(&mut stream, "session exit", |value| {
            let wire::state_payload::Value::SessionTab(tab) = value else {
                return false;
            };
            if removed {
                tab.session.is_none()
            } else {
                tab.session
                    .as_ref()
                    .and_then(|s| s.item.as_ref()?.availability)
                    == Some(wire::AgentSessionAvailability::Paused as i32)
            }
        })
        .await;
    }

    async fn reopen(&self, session: &str, mut previous: wire::WorkspaceStateDto) -> StateStream {
        previous.etag = self.layout().await.etag;
        self.command(C::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
            worktree_name: Some(self.worktree.clone()),
            state: Some(previous),
        }))
        .await;
        self.running_session(session).await
    }

    async fn open_session(&self, session: &str) {
        let mut stream = subscribe_state(&self.socket, "session-tab", vec![session.into()]).await;
        expect_state(&mut stream, "session opening", |value| {
            let wire::state_payload::Value::SessionTab(tab) = value else {
                return false;
            };
            tab.session.as_ref().is_some_and(|s| {
                s.item.is_some()
                    && matches!(
                        s.access,
                        Some(
                            wire::session_tab_session::Access::Pending(_)
                                | wire::session_tab_session::Access::Ready(_)
                        )
                    )
            })
        })
        .await;
    }

    async fn archive(&self, execution: &str) {
        self.command(C::ArchiveWorkspaceWorkflowExecution(
            wire::ArchiveWorkspaceWorkflowExecutionRequest {
                worktree_path: Some(self.worktree.clone()),
                execution_id: Some(execution.into()),
            },
        ))
        .await;
    }

    async fn workflow(&self, nodes: &str) -> String {
        self.named_workflow("tabs", nodes).await
    }

    async fn named_workflow(&self, name: &str, nodes: &str) -> String {
        let workflows = if cfg!(target_os = "macos") {
            self.root
                .path()
                .join("Library/Application Support/releash/workflows")
        } else {
            self.root.path().join("config/releash/workflows")
        };
        std::fs::create_dir_all(workflows.join("facets/instructions")).unwrap();
        std::fs::write(
            workflows.join("facets/instructions/tabs.md"),
            "Exercise session tabs.",
        )
        .unwrap();
        std::fs::write(workflows.join(format!("{name}.yml")), format!("\ndescription: Session tab acceptance\nschemas:\n  result: {{type: object, properties: {{passed: {{type: boolean}}}}, required: [passed]}}\nnodes:\n{nodes}")).unwrap();
        let result = self
            .command(C::StartWorkflow(wire::StartWorkflowRequest {
                workflow_name: Some(name.into()),
                worktree_path: Some(self.worktree.clone()),
                ..Default::default()
            }))
            .await;
        let wire::command_result::Command::StartWorkflow(id) = result else {
            panic!("workflow")
        };
        id.value.unwrap()
    }

    async fn node(&self, execution: &str, name: &str) -> (String, String) {
        let mut stream =
            subscribe_state(&self.socket, "workflow-execution", vec![execution.into()]).await;
        let find = |value: &wire::state_payload::Value| {
            let wire::state_payload::Value::WorkflowExecution(state) = value else {
                return None;
            };
            state
                .value
                .as_ref()?
                .node_executions
                .as_ref()?
                .items
                .iter()
                .find(|n| n.node_name.as_deref() == Some(name) && n.session_id.is_some())
                .map(|n| (n.id.clone().unwrap(), n.session_id.clone().unwrap()))
        };
        let state = expect_state(&mut stream, "workflow session", |value| {
            find(value).is_some()
        })
        .await;
        let result = find(&state).unwrap();
        self.ready(&result.1, None).await;
        result
    }

    fn submission(node: &str, passed: bool) -> C {
        C::WorkflowSubmitOutput(wire::WorkflowSubmitOutputRequest {
            node_execution_id: Some(node.into()),
            artifact: Some(wire::WorkflowSubmitArtifactInput {
                contract: Some("result".into()),
                value: Some(wire::WorkflowValue {
                    variant: Some(wire::workflow_value::Variant::ObjectValue(
                        wire::WorkflowValueObject {
                            entries: [(
                                "passed".into(),
                                wire::WorkflowValue {
                                    variant: Some(wire::workflow_value::Variant::BooleanValue(
                                        wire::ResultBool {
                                            value: Some(passed),
                                        },
                                    )),
                                },
                            )]
                            .into_iter()
                            .collect(),
                        },
                    )),
                }),
            }),
        })
    }

    async fn submit(&self, node: &str, passed: bool) {
        self.command(Self::submission(node, passed)).await;
    }

    async fn finish(mut self) {
        quit(&mut self.daemon, &mut self.socket).await;
    }
}

fn tab_count(layout: Option<&wire::PaneLayout>, session: &str) -> usize {
    match layout.and_then(|layout| layout.node.as_ref()) {
        Some(wire::pane_layout::Node::Pane(pane)) => pane
            .tabs
            .iter()
            .filter(|tab| tab.agent_session_id.as_deref() == Some(session))
            .count(),
        Some(wire::pane_layout::Node::Split(split)) => {
            tab_count(split.first.as_deref(), session) + tab_count(split.second.as_deref(), session)
        }
        None => 0,
    }
}

// issues-2119 B-003, B-004, B-011
#[tokio::test]
async fn test_会話タブ_provider終了と消失で閉じ再接続でも開かない() {
    for exit in ["exit", "crash", "without-conversation"] {
        // Given
        let mut host = Host::new().await;
        if exit == "without-conversation" {
            std::fs::write(host.root.path().join(exit), "").unwrap();
        }
        let session = host.standalone().await;
        host.tabs(&session, 1).await;
        let stream = host.running_session(&session).await;
        // When
        host.provider(
            &session,
            if exit == "without-conversation" {
                "exit"
            } else {
                exit
            },
        );
        // Then
        Host::expect_exit(stream, exit == "without-conversation").await;
        host.tabs(&session, 0).await;
        if exit == "without-conversation" {
            let mut workspaces = subscribe_workspaces(&host.socket).await;
            expect_workspace(&mut workspaces, "session removed from Node pane", |snapshot| {
                find_worktree(snapshot, &host.worktree)
                    .and_then(|tree| tree.snapshot.as_ref())
                    .and_then(|tree| tree.nodes.as_ref())
                    .is_some_and(|nodes| !nodes.items.iter().any(|item| {
                        matches!(&item.variant, Some(wire::workspace_tree_item::Variant::Node(node)) if node.session_id.as_deref() == Some(&session))
                    }))
            }).await;
        }
        // When: Swift.app の再接続と同じく、新しい client で配置を購読する。
        host.socket = connect(&host.discovery).await;
        // Then
        host.tabs(&session, 0).await;
        host.finish().await;
    }
}

// issues-2119 B-007, B-008, B-010
#[tokio::test]
async fn test_会話タブ_停止中の明示表示を保ちresumeで一つ開く() {
    for reopen in [false, true] {
        // Given
        let host = Host::new().await;
        let session = host.standalone().await;
        host.tabs(&session, 1).await;
        let layout = host.layout().await;
        let pid = host.ready(&session, None).await;
        let stream = host.running_session(&session).await;
        host.provider(&session, "exit");
        Host::expect_exit(stream, false).await;
        host.tabs(&session, 0).await;
        if reopen {
            // When
            let _stream = host.reopen(&session, layout).await;
            // Then
            host.tabs(&session, 1).await;
            host.assert_single_tab_remains(&session).await;
        }
        // When
        host.open_session(&session).await;
        host.ready(&session, Some(&pid)).await;
        // Then
        drop(host.running_session(&session).await);
        host.tabs(&session, 1).await;
        if reopen {
            host.assert_single_tab_remains(&session).await;
        }
        host.finish().await;
    }
}

// issues-2119 B-001, B-002, B-005, B-006, B-011
#[tokio::test]
async fn test_会話タブ_workflow完了とarchiveで閉じる() {
    for action in ["complete", "archive", "reopen-archive"] {
        // Given
        let mut host = Host::new().await;
        let archive = action.ends_with("archive");
        let nodes = if archive {
            "  main: {fanout: {children: [first, second]}}\n  first:\n    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}\n    artifact: result\n  second:\n    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}\n    artifact: result\n"
        } else {
            "  main:\n    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}\n    artifact: result\n"
        };
        let execution = host.workflow(nodes).await;
        let (node, session) = host
            .node(&execution, if archive { "first" } else { "main" })
            .await;
        let second = if archive {
            let (_, id) = host.node(&execution, "second").await;
            host.tabs(&id, 1).await;
            Some(id)
        } else {
            None
        };
        host.tabs(&session, 1).await;
        let layout = host.layout().await;
        if action == "reopen-archive" {
            let stream = host.running_session(&session).await;
            host.provider(&session, "exit");
            Host::expect_exit(stream, false).await;
            host.tabs(&session, 0).await;
            let _stream = host.reopen(&session, layout).await;
            host.tabs(&session, 1).await;
        }
        // When
        match action {
            "complete" => {
                let stream = host.running_session(&session).await;
                host.submit(&node, true).await;
                host.provider(&session, "stop");
                Host::expect_exit(stream, false).await;
            }
            _ => host.archive(&execution).await,
        }
        // Then
        if !archive {
            let mut execution_state =
                subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
            let expected = wire::execution_status_view::Value::Completed as i32;
            expect_state(&mut execution_state, "execution ended", |state| {
            matches!(state, wire::state_payload::Value::WorkflowExecution(state) if state.value.as_ref().and_then(|view| view.status.as_ref()).and_then(|status| status.value) == Some(expected))
        }).await;
        }
        host.tabs(&session, 0).await;
        if let Some(second) = &second {
            host.tabs(second, 0).await;
        }
        // When
        host.socket = connect(&host.discovery).await;
        // Then
        host.tabs(&session, 0).await;
        if let Some(second) = &second {
            host.tabs(second, 0).await;
        }
        host.finish().await;
    }
}

// issues-2119 B-009
#[tokio::test]
async fn test_会話タブ_sequenceの辺で再起動したsingletonのsessionを開く() {
    // Given
    let host = Host::new().await;
    let execution = host
        .workflow(
            r#"  main:
    sequence:
      children:
        - work:
            rules:
              - loop_guard: {max_iterations: 2, on_exhausted: done}
              - next: check
        - check:
            rules:
              - when: {on: passed, then: done}
                next: work
        - done: {command: "true"}
  work:
    session: {provider: claude, lifetime: singleton, facets: {instruction: facets/instructions/tabs.md}}
    artifact: result
  check:
    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}
    artifact: result
"#,
        )
        .await;
    let (work, session) = host.node(&execution, "work").await;
    host.tabs(&session, 1).await;
    let pid = host.ready(&session, None).await;
    let stream = host.running_session(&session).await;
    host.submit(&work, false).await;
    host.provider(&session, "stop");
    let (check, check_session) = host.node(&execution, "check").await;
    stopped(&pid).await;
    Host::expect_exit(stream, false).await;
    host.tabs(&session, 0).await;
    // When
    host.submit(&check, false).await;
    host.provider(&check_session, "stop");
    host.ready(&session, Some(&pid)).await;
    // Then
    drop(host.running_session(&session).await);
    host.tabs(&session, 1).await;
    host.finish().await;
}

// issues-2114 R-004
#[tokio::test]
async fn test_会話タブ_pane指定の起動で指定したpaneに開く() {
    // Given
    let host = Host::new().await;
    let pane = |id: &str| {
        Some(Box::new(wire::PaneLayout {
            node: Some(wire::pane_layout::Node::Pane(wire::Pane {
                id: id.into(),
                ..Default::default()
            })),
        }))
    };
    host.command(C::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
        worktree_name: Some(host.worktree.clone()),
        state: Some(wire::WorkspaceStateDto {
            version: Some(1),
            etag: Some("0".into()),
            pane_layout: Some(wire::PaneLayout {
                node: Some(wire::pane_layout::Node::Split(Box::new(wire::PaneSplit {
                    id: "split".into(),
                    axis: wire::SplitAxis::Horizontal as i32,
                    ratio: 0.5,
                    first: pane("first"),
                    second: pane("second"),
                }))),
            }),
            ..Default::default()
        }),
    }))
    .await;
    // When
    let session = host.standalone_in(Some("second")).await;
    // Then
    host.tabs(&session, 1).await;
    let Some(wire::pane_layout::Node::Split(split)) = host
        .layout()
        .await
        .pane_layout
        .and_then(|layout| layout.node)
    else {
        panic!("split layout")
    };
    assert_eq!(tab_count(split.first.as_deref(), &session), 0);
    assert_eq!(tab_count(split.second.as_deref(), &session), 1);
    host.finish().await;
}

const SEQUENCE: &str = "  main: {sequence: {children: [first, second]}}\n  first:\n    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}\n    artifact: result\n  second:\n    session: {provider: claude, facets: {instruction: facets/instructions/tabs.md}}\n    artifact: result\n";

async fn expect_rows(host: &Host, ids: &[&str], visible: bool) {
    let mut stream = subscribe_workspaces(&host.socket).await;
    expect_workspace(&mut stream, "execution rows", |snapshot| {
        find_worktree(snapshot, &host.worktree).is_some_and(|tree| {
            tree.snapshot.is_some() && ids.iter().all(|id| {
                let in_table = tree.snapshot.iter().flat_map(|s| &s.nodes).flat_map(|n| &n.items)
                    .any(|row| matches!(&row.variant, Some(wire::workspace_tree_item::Variant::Sequence(n)) if n.id.as_deref() == Some(*id)));
                in_table == visible && tree.executions.iter().any(|row| row.id == *id) == visible
            })
        })
    }).await;
}

async fn stopped(pid: &str) {
    let pid = pid.trim().parse::<i32>().unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while unsafe { libc::kill(pid, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::ESRCH)
        );
    })
    .await
    .expect("provider process stopped");
}

// issues-2173 B-001, B-002
#[tokio::test]
async fn test_実行木の並行実行_同じworktreeの二つの実行木がそれぞれの提出で次のnodeへ進む() {
    // Given
    let host = Host::new().await;
    let first = host.workflow(SEQUENCE).await;
    let t = host.node(&first, "first").await;
    // When
    let second = host
        .named_workflow("publish", &SEQUENCE.replace("second", "publish"))
        .await;
    let u = host.node(&second, "first").await;
    // Then
    expect_rows(&host, &[&first, &second], true).await;
    for (tree, (node, session), next) in [(&first, t, "second"), (&second, u, "publish")] {
        let pid = host.ready(&session, None).await;
        host.provider(&session, "stop");
        host.submit(&node, true).await;
        host.node(tree, next).await;
        stopped(&pid).await;
    }
    host.finish().await;
}

// issues-2173 B-003, B-006, B-007, B-008, B-012, B-013, B-016
#[tokio::test]
async fn test_実行木の復元_途中の実行木はarchive中に進まず復元後のresumeと提出で進む() {
    // Given
    let host = Host::new().await;
    let without_conversation = host.root.path().join("without-conversation");
    std::fs::write(&without_conversation, "").unwrap();
    let execution = host.workflow(SEQUENCE).await;
    let (old, session) = host.node(&execution, "first").await;
    let pid = host.ready(&session, None).await;
    // When
    host.archive(&execution).await;
    if let Err(error) = call(&host.socket.client, Host::submission(&old, true)).await {
        assert_eq!(
            error.code,
            connectrpc::ErrorCode::FailedPrecondition,
            "{error}"
        );
    }
    // Then
    let finished = host
        .named_workflow("finished", "  main: {command: 'printf done'}\n")
        .await;
    let mut completed_tree =
        subscribe_state(&host.socket, "workflow-execution", vec![finished.clone()]).await;
    expect_state(
        &mut completed_tree,
        "workflow started after archived submission has finished",
        |value| {
            matches!(value, wire::state_payload::Value::WorkflowExecution(state)
            if state.value.as_ref().and_then(|tree| tree.status).and_then(|status| status.value)
                == Some(wire::execution_status_view::Value::Completed as i32))
        },
    )
    .await;
    let mut archived =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    let Some(wire::state_payload::Value::WorkflowExecution(snapshot)) = archived.next().await
    else {
        panic!("archived workflow snapshot")
    };
    let nodes = snapshot.value.unwrap().node_executions.unwrap().items;
    assert!(nodes
        .iter()
        .all(|node| node.node_name.as_deref() != Some("second")));
    stopped(&pid).await;
    expect_rows(&host, &[&execution], false).await;
    let mut history = subscribe_state(
        &host.socket,
        "archived-history",
        vec![host.worktree.clone()],
    )
    .await;
    expect_state(&mut history,"archived workflow",|v| matches!(v,wire::state_payload::Value::ArchivedHistory(list) if list.items.iter().any(|item| matches!(&item.variant,Some(wire::archived_history_item::Variant::Workflow(w)) if w.execution_id.as_ref()==Some(&execution) && w.status.and_then(|s|s.value)==Some(wire::workspace_history_status::Value::Running as i32))))).await;
    // When
    host.command(C::RestoreWorkspaceWorkflowExecution(
        wire::RestoreWorkspaceWorkflowExecutionRequest {
            worktree_path: Some(host.worktree.clone()),
            execution_id: Some(execution.clone()),
        },
    ))
    .await;
    // Then
    expect_rows(&host, &[&execution], true).await;
    let mut stream =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    expect_state(&mut stream, "restored first node", |v| {
        let wire::state_payload::Value::WorkflowExecution(snapshot) = v else {
            return false;
        };
        snapshot.value.as_ref().is_some_and(|tree| {
            tree.status.and_then(|s| s.value)
                == Some(wire::execution_status_view::Value::Running as i32)
                && tree.node_executions.as_ref().is_some_and(|nodes| {
                    nodes
                        .items
                        .iter()
                        .all(|n| n.node_name.as_deref() != Some("second"))
                        && nodes.items.iter().any(|n| {
                            n.id.as_ref() == Some(&old)
                                && n.process_presence.and_then(|p| p.value)
                                    == Some(
                                        wire::node_process_presence::Value::ConfirmedAbsent as i32,
                                    )
                        })
                })
        })
    })
    .await;
    // When
    let mut workspace = subscribe_workspaces(&host.socket).await;
    let snapshot = expect_workspace(&mut workspace, "restored session", |snapshot| {
        sequence_node(snapshot, &host.worktree, &old).is_some()
    })
    .await;
    std::fs::remove_file(without_conversation).unwrap();
    assert!(sequence_node(&snapshot, &host.worktree, &old).is_some());
    host.open_session(&session).await;
    // Then
    let state = expect_state(&mut stream, "replacement attempt", |v| {
        matches!(v,wire::state_payload::Value::WorkflowExecution(s) if s.value.iter().flat_map(|t| &t.node_executions).flat_map(|n| &n.items).any(|n| n.node_name.as_deref()==Some("first") && n.id.as_ref()!=Some(&old) && n.session_id.is_some()))
    }).await;
    let wire::state_payload::Value::WorkflowExecution(s) = state else {
        unreachable!()
    };
    let nodes = s.value.unwrap().node_executions.unwrap().items;
    let new = nodes
        .iter()
        .find(|n| n.node_name.as_deref() == Some("first") && n.id.as_ref() != Some(&old))
        .unwrap();
    let session = new.session_id.as_deref().unwrap();
    host.ready(session, Some(&pid)).await;
    host.provider(session, "stop");
    assert!(call(&host.socket.client, Host::submission(&old, true))
        .await
        .is_err());
    let mut current =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    let wire::state_payload::Value::WorkflowExecution(snapshot) = current.next().await.unwrap()
    else {
        panic!("execution snapshot")
    };
    assert!(snapshot
        .value
        .unwrap()
        .node_executions
        .unwrap()
        .items
        .iter()
        .all(|n| n.node_name.as_deref() != Some("second")));
    host.submit(new.id.as_deref().unwrap(), true).await;
    host.node(&execution, "second").await;
    host.finish().await;
}

// issues-2173 B-009, B-013
#[tokio::test]
async fn test_実行木の復元_完了した実行木は履歴から一覧に戻り完了状態を保つ() {
    // Given
    let host = Host::new().await;
    let execution = host
        .workflow("  main: {sequence: {children: [step]}}\n  step: {command: 'printf done'}\n")
        .await;
    let mut current =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    let completed = |v: &wire::state_payload::Value| matches!(v, wire::state_payload::Value::WorkflowExecution(s) if s.value.as_ref().and_then(|t| t.status).and_then(|s|s.value)==Some(wire::execution_status_view::Value::Completed as i32));
    expect_state(&mut current, "completed workflow", completed).await;
    let mut history = subscribe_state(
        &host.socket,
        "archived-history",
        vec![host.worktree.clone()],
    )
    .await;
    // When
    host.archive(&execution).await;
    expect_state(&mut history, "completed history row", |v| matches!(v, wire::state_payload::Value::ArchivedHistory(list) if list.items.iter().any(|item| matches!(&item.variant,Some(wire::archived_history_item::Variant::Workflow(w)) if w.execution_id.as_ref()==Some(&execution) && w.status.and_then(|s|s.value)==Some(wire::workspace_history_status::Value::Completed as i32))))).await;
    host.command(C::RestoreWorkspaceWorkflowExecution(
        wire::RestoreWorkspaceWorkflowExecutionRequest {
            worktree_path: Some(host.worktree.clone()),
            execution_id: Some(execution.clone()),
        },
    ))
    .await;
    expect_rows(&host, &[&execution], true).await;
    let mut restored =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    expect_state(&mut restored, "restored completed workflow", completed).await;
    host.finish().await;
}

// issues-2173 B-015
#[tokio::test]
async fn test_実行の再開_resumeで置き換えた実行は停止し介入待ちでない過去のattemptになる() {
    // Given
    let host = Host::new().await;
    let without_conversation = host.root.path().join("without-conversation");
    std::fs::write(&without_conversation, "").unwrap();
    let execution = host.workflow(SEQUENCE).await;
    let (old, session) = host.node(&execution, "first").await;
    let pid = host.ready(&session, None).await;
    host.archive(&execution).await;
    host.command(C::RestoreWorkspaceWorkflowExecution(
        wire::RestoreWorkspaceWorkflowExecutionRequest {
            worktree_path: Some(host.worktree.clone()),
            execution_id: Some(execution.clone()),
        },
    ))
    .await;
    let mut workspace = subscribe_workspaces(&host.socket).await;
    let snapshot = expect_workspace(&mut workspace, "restored session", |s| {
        sequence_node(s, &host.worktree, &old).is_some()
    })
    .await;
    std::fs::remove_file(without_conversation).unwrap();
    // When
    assert!(sequence_node(&snapshot, &host.worktree, &old).is_some());
    host.open_session(&session).await;
    // Then
    stopped(&pid).await;
    let mut workspaces = subscribe_workspaces(&host.socket).await;
    let mut stream = subscribe_state(&host.socket, "workflow-execution", vec![execution]).await;
    let state = expect_state(&mut stream, "new attempt", |v| matches!(v, wire::state_payload::Value::WorkflowExecution(s) if s.value.iter().flat_map(|t| &t.node_executions).flat_map(|n| &n.items).any(|n| n.node_name.as_deref()==Some("first") && n.id.as_ref()!=Some(&old) && n.session_id.is_some()))).await;
    let wire::state_payload::Value::WorkflowExecution(s) = state else {
        unreachable!()
    };
    let new = s
        .value
        .unwrap()
        .node_executions
        .unwrap()
        .items
        .into_iter()
        .find(|n| n.node_name.as_deref() == Some("first") && n.id.as_ref() != Some(&old))
        .unwrap()
        .id
        .unwrap();
    expect_workspace(
        &mut workspaces,
        "previous attempt under resumed node",
        |v| {
            let Some(node) = sequence_node(v, &host.worktree, &new) else {
                return false;
            };
            node.past_attempts
                .iter()
                .flat_map(|a| &a.items)
                .any(|attempt| {
                    let Some(wire::workspace_past_attempt::Variant::Node(past)) = &attempt.variant
                    else {
                        return false;
                    };
                    past.node_execution_id.as_ref() == Some(&old)
                        && past.error_reason.is_none()
                        && past.status.and_then(|s| s.value).is_some_and(|status| {
                            status != wire::workspace_status_classification::Value::Attention as i32
                        })
                })
        },
    )
    .await;
    host.finish().await;
}

// issues-2173 B-018, B-019
#[tokio::test]
async fn test_作業ツリーの削除_再作成後に実行木は戻らず一覧からの削除ではプロセスも残らない() {
    for external in [false, true] {
        // Given
        let mut host = Host::new().await;
        let repo = host.worktree.clone();
        let create = || {
            C::CreateWorktrees(wire::CreateWorktreesRequest {
                repo_path: repo.clone(),
                branches: vec!["acceptance".into()],
                ..Default::default()
            })
        };
        let wire::command_result::Command::CreateWorktrees(created) = host.command(create()).await
        else {
            panic!("worktree")
        };
        host.worktree = created.items.into_iter().next().unwrap();
        let execution = host.workflow(SEQUENCE).await;
        let (_, session) = host.node(&execution, "first").await;
        let pid = host.ready(&session, None).await;
        expect_rows(&host, &[&execution], true).await;
        // When
        if external {
            assert!(Command::new("git")
                .args(["-C", &repo, "worktree", "remove", "--force", &host.worktree])
                .status()
                .unwrap()
                .success());
            quit(&mut host.daemon, &mut host.socket).await;
            let cache = host.root.path().join("lsp/typescript");
            std::fs::create_dir_all(&cache).unwrap();
            let entry = cache.join("cache.bin");
            std::fs::write(&entry, b"expired").unwrap();
            let expired = filetime::FileTime::from_unix_time(1, 0);
            filetime::set_file_mtime(&entry, expired).unwrap();
            filetime::set_file_mtime(&cache, expired).unwrap();
            (host.daemon, host.discovery) = start(&host.root.path().canonicalize().unwrap());
            host.socket = connect(&host.discovery).await;
            tokio::time::timeout(Duration::from_secs(15), async {
                while cache.try_exists().unwrap() {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                }
            })
            .await
            .expect("startup GC swept the expired cache");
        } else {
            host.command(C::RemoveWorktree(wire::RemoveWorktreeRequest {
                repo_path: Some(repo.clone()),
                worktree_path: Some(host.worktree.clone()),
                force: Some(true),
            }))
            .await;
        }
        let wire::command_result::Command::CreateWorktrees(created) = host.command(create()).await
        else {
            panic!("recreate worktree")
        };
        assert_eq!(created.items, [host.worktree.clone()]);
        // Then
        if !external {
            stopped(&pid).await;
        }
        expect_rows(&host, &[&execution], false).await;
        host.finish().await;
    }
}

// issues-2173 B-014 の CLI が受け取る Node 状態
#[tokio::test]
async fn test_実行木の購読_進行中の各nodeの状態を返す() {
    // Given
    let host = Host::new().await;
    let execution = host.workflow("  main: {sequence: {children: [build, review]}}\n  build: {command: 'printf built'}\n  review:\n    command: printf reviewed\n    completion: {require: approval}\n").await;
    let mut stream =
        subscribe_state(&host.socket, "workflow-execution", vec![execution.clone()]).await;
    let state = expect_state(&mut stream, "review waiting for approval", |v| {
        let wire::state_payload::Value::WorkflowExecution(snapshot) = v else {
            return false;
        };
        snapshot
            .value
            .iter()
            .flat_map(|t| &t.node_executions)
            .flat_map(|nodes| &nodes.items)
            .any(|n| n.node_name.as_deref() == Some("review") && n.can_approve == Some(true))
    })
    .await;
    // Then
    let wire::state_payload::Value::WorkflowExecution(snapshot) = state else {
        panic!("workflow snapshot")
    };
    let nodes = snapshot.value.unwrap().node_executions.unwrap().items;
    use wire::node_execution_status_view::Value as Status;
    for (name, expected) in [
        ("main", Status::Running),
        ("review", Status::WaitingApproval),
        ("build", Status::Completed),
    ] {
        let node = nodes
            .iter()
            .find(|node| node.node_name.as_deref() == Some(name))
            .unwrap();
        assert_eq!(
            node.status.and_then(|s| s.value),
            Some(expected as i32),
            "{name}"
        );
    }
    host.finish().await;
}

// issues-2173 B-020
#[tokio::test]
async fn test_実行木の一覧_abortの記録がある過去の実行木はworktreeの読み込めない実行として出る() {
    // Given
    let mut host = Host::new().await;
    let execution = host.workflow("  main: {command: 'printf done'}\n").await;
    quit(&mut host.daemon, &mut host.socket).await;
    let root = host.root.path().canonicalize().unwrap();
    {
        let db = rusqlite::Connection::open(root.join("local-event-store.sqlite3")).unwrap();
        let inserted = db.execute(
            "INSERT INTO node_events (tree_id, seq, node_execution_id, parent_id, node_name, kind, attempt, event_type, session_id, detail, timestamp)
             SELECT tree_id, (SELECT MAX(seq) + 1 FROM node_events WHERE tree_id = ?1),
                    node_execution_id, parent_id, node_name, kind, attempt, 'abort_requested', NULL, '{}', timestamp
             FROM node_events WHERE tree_id = ?1 AND seq = 1",
            [&execution],
        ).unwrap();
        assert_eq!(inserted, 1);
    }
    // When
    (host.daemon, host.discovery) = start(&root);
    host.socket = connect(&host.discovery).await;
    let mut stream = subscribe_workspaces(&host.socket).await;
    // Then
    expect_workspace(
        &mut stream,
        "legacy Abort row in the selected worktree",
        |snapshot| {
            find_worktree(snapshot, &host.worktree).is_some_and(|tree| {
                tree.unreadable_executions.iter().any(|row| {
                    row.execution_id == execution
                        && row.fact_type.as_deref() == Some("abort_requested")
                })
            })
        },
    )
    .await;
    host.finish().await;
}
