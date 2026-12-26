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
async fn read_state(socket: &Socket, target: &str) -> wire::state_payload::Value {
    subscribe_state(socket, target, vec![])
        .await
        .next()
        .await
        .unwrap()
}
async fn read_external_editor(socket: &Socket) -> String {
    let wire::state_payload::Value::ExternalEditor(editor) =
        read_state(socket, "external-editor").await
    else {
        panic!("external editor")
    };
    editor.selected.unwrap()
}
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
        .message::<rpc::OpenStateStreamResponse>()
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
                    .message::<rpc::OpenStateStreamResponse>()
                    .await
                    .unwrap()?
                    .to_owned_message();
                let event: wire::OpenStateStreamResponse = to_wire(&item).unwrap();
                let payload = match event.event {
                    Some(wire::open_state_stream_response::Event::Snapshot(value)) => Some(value),
                    Some(wire::open_state_stream_response::Event::Change(value)) => value.payload,
                    Some(wire::open_state_stream_response::Event::Failure(error)) => {
                        panic!(
                            "state subscription failed: {} ({})",
                            error.message, error.code
                        )
                    }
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
fn worktree_state<'a>(
    value: &'a wire::WorkspaceListSnapshot,
    path: &str,
) -> &'a wire::WorkspaceWorktreeList {
    find_worktree(value, path).unwrap()
}
/// 一覧の行のうち、条件を満たすものがあるか。
fn any_branch(
    value: &wire::WorkspaceListSnapshot,
    predicate: impl Fn(&wire::WorkspaceBranch) -> bool,
) -> bool {
    value
        .repositories
        .as_ref()
        .unwrap()
        .items
        .iter()
        .flat_map(|repo| &repo.branches.as_ref().unwrap().items)
        .any(predicate)
}
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(directory: &Path) -> (Daemon, Value) {
    start_with_parent(directory, false)
}
fn start_with_parent(directory: &Path, parent_pipe: bool) -> (Daemon, Value) {
    start_executable(
        Path::new(env!("CARGO_BIN_EXE_releashd")),
        directory,
        parent_pipe,
    )
}
fn start_executable(executable: &Path, directory: &Path, parent_pipe: bool) -> (Daemon, Value) {
    start_with_workflows(executable, directory, parent_pipe, None)
}
fn start_with_workflows(
    executable: &Path,
    directory: &Path,
    parent_pipe: bool,
    workflows: Option<&Path>,
) -> (Daemon, Value) {
    let mut command = Command::new(executable);
    command
        .arg("--data-dir")
        .arg(directory)
        .env_remove("RELEASH_DATA_DIR")
        .env_remove("RELEASH_WORKFLOWS_DIR")
        .env("SHELL", "/bin/sh")
        .env("XDG_CONFIG_HOME", directory.join("config"))
        .env("HOME", directory)
        .env("CLAUDE_CONFIG_DIR", directory.join(".claude"))
        .env("CODEX_HOME", directory.join(".codex"))
        .current_dir(directory)
        .stdin(if parent_pipe {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    if let Some(path) = workflows {
        command.env("RELEASH_WORKFLOWS_DIR", path);
    }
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

async fn connect(discovery: &Value) -> (Socket, String) {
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
    let info = client
        .get_server_info(rpc::GetServerInfoRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert_eq!(info.release, env!("CARGO_PKG_VERSION"));
    assert_eq!(info.daemon_id, discovery["daemon_id"].as_str().unwrap());
    assert!(discovery.get("instance_id").is_none());
    assert_eq!(info.pid as u64, discovery["pid"].as_u64().unwrap());
    assert_eq!(
        info.process_started_at,
        discovery["process_started_at"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    );
    assert_eq!(info.protocol, 2);
    assert!(info.capabilities.is_empty());
    assert_eq!(info.serving_status, rpc::ServingStatus::Serving);
    (Socket { client }, info.daemon_id)
}

#[cfg(unix)]
#[tokio::test]
async fn test_daemon起動_data_dirの全解決経路で子プロセスへ解決済みpathを渡す() {
    for mode in ["--data-dir", "environment", "default"] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let environment = root.join("environment");
        let default_base = if cfg!(target_os = "macos") {
            root.join("Library/Application Support")
        } else {
            root.join("data")
        };
        let resolved = match mode {
            "default" => default_base.join(
                releashd::test_support::integration::data_dir::default_data_dir_name_for_profile(
                    releashd::test_support::integration::data_dir::BuildProfile::current(),
                ),
            ),
            "environment" => environment.clone(),
            _ => root.join("explicit"),
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_releashd"));
        command
            .env("HOME", &root)
            .env("XDG_DATA_HOME", &default_base)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("CODEX_HOME", root.join(".codex"))
            .env("SHELL", "/bin/sh")
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if mode == "default" {
            command.env_remove("RELEASH_DATA_DIR");
        } else {
            command.env("RELEASH_DATA_DIR", &environment);
        }
        if mode == "--data-dir" {
            command.arg(mode).arg(&resolved);
        }
        // When
        let (mut daemon, discovery) =
            wait_for_discovery(Daemon(command.spawn().unwrap()), &resolved);
        let (mut socket, _) = connect(&discovery).await;
        request(
            &mut socket,
            "startup",
            wire::command_request::Command::UpdateTerminalStartupCommand(
                wire::UpdateTerminalStartupCommandRequest {
                    command: Some("printf '%s' \"$RELEASH_DATA_DIR\" > child-data-dir".into()),
                },
            ),
        )
        .await;
        request(
            &mut socket,
            "data-dir",
            wire::command_request::Command::GetOrSpawnTerminalSurface(
                wire::GetOrSpawnTerminalSurfaceRequest {
                    rows: Some(24),
                    cols: Some(80),
                    cwd: Some(root.to_string_lossy().into_owned()),
                    owner: Some(wire::TerminalSurfaceOwnerV1 {
                        variant: Some(wire::terminal_surface_owner_v1::Variant::Workspace(
                            wire::TerminalSurfaceOwnerV1Workspace {
                                workspace_path: Some(root.to_string_lossy().into_owned()),
                            },
                        )),
                    }),

                    ..Default::default()
                },
            ),
        )
        .await;
        // Then
        let expected = resolved.to_string_lossy();
        let deadline = Instant::now() + Duration::from_secs(10);
        while std::fs::read_to_string(root.join("child-data-dir"))
            .ok()
            .as_deref()
            != Some(expected.as_ref())
        {
            assert!(Instant::now() < deadline, "{mode}: child data dir mismatch");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        quit(&mut daemon, &mut socket).await;
    }
}
async fn request(
    socket: &mut Socket,
    _id: &str,
    command: wire::command_request::Command,
) -> wire::command_result::Command {
    call(&socket.client, command).await.unwrap()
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

/// サーバが隣の `releash` を CLI として扱うため、`releashd` を偽の `releash` と並べる。
fn install_beside_fake_cli(installation: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let releashd = installation.join("releashd");
    if std::fs::hard_link(env!("CARGO_BIN_EXE_releashd"), &releashd).is_err() {
        std::fs::copy(env!("CARGO_BIN_EXE_releashd"), &releashd).unwrap();
    }
    let cli = installation.join("releash");
    std::fs::write(&cli, "#!/bin/sh\nprintf 'fake-releash %s' \"$*\"\n").unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    releashd
}

#[tokio::test]
async fn test_daemon起動_同梱定義のディレクトリが無ければパスを示して失敗する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let installation = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let contents = installation.path().canonicalize().unwrap().join("Contents");
    let helpers = contents.join("Helpers");
    std::fs::create_dir_all(&helpers).unwrap();
    let executable = install_beside_fake_cli(&helpers);
    // When
    let output = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::process::Command::new(executable)
            .arg("--data-dir")
            .arg(directory.path())
            .env("HOME", directory.path())
            .env("SHELL", "/bin/sh")
            .env("XDG_CONFIG_HOME", directory.path().join("config"))
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    // Then
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.contains(&contents.join("Resources/workflows").display().to_string()),
        "{error}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_headless単独起動_commandと永続化と再起動とexitを実processで確認する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let installation = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let releashd = install_beside_fake_cli(installation.path());
    let (mut daemon, discovery) = start_executable(&releashd, directory.path(), false);
    assert_ne!(
        discovery["pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    let duplicate = Command::new(env!("CARGO_BIN_EXE_releashd"))
        .arg("--data-dir")
        .arg(directory.path())
        .env("HOME", directory.path())
        .env("XDG_CONFIG_HOME", directory.path().join("config"))
        .env_remove("RELEASH_DATA_DIR")
        .env("SHELL", "/bin/sh")
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert_eq!(duplicate.status.code(), Some(1));
    let rejection = String::from_utf8(duplicate.stderr).unwrap();
    let failure = rejection
        .lines()
        .find(|line| line.starts_with("Local data is currently in use"))
        .expect("safe startup failure");
    let correlation = failure.rsplit_once('(').unwrap().1.trim_end_matches(')');
    uuid::Uuid::parse_str(correlation).unwrap();
    let local_log = std::fs::read_to_string(directory.path().join("logs/releash.log")).unwrap();
    assert!(
        local_log.contains(&format!("application startup admission failed: {failure}")),
        "{local_log}"
    );
    assert!(local_log.contains("daemon"));
    assert_eq!(
        serde_json::from_slice::<Value>(
            &std::fs::read(directory.path().join("client-api.json")).unwrap()
        )
        .unwrap(),
        discovery
    );
    let (mut socket, instance) = connect(&discovery).await;
    // When / Then
    use wire::command_request::Command as C;
    request(
        &mut socket,
        "save",
        C::UpdateExternalEditor(wire::UpdateExternalEditorRequest {
            editor: Some("daemon-smoke".into()),
        }),
    )
    .await;
    assert_eq!(read_external_editor(&socket).await, "daemon-smoke");

    // Given
    let alias = if cfg!(debug_assertions) {
        "releash-dev"
    } else {
        "releash"
    };
    request(&mut socket, "startup", C::UpdateTerminalStartupCommand(wire::UpdateTerminalStartupCommandRequest { command: Some(format!(r#"printf '%s' "$RELEASH_DATA_DIR" > child-data-dir; printf '%s' "$RELEASH_PTY_ID" > child-pty-id; command -v {alias} > child-alias; {alias} --help > child-cli; printf '%s' "$$" > child-pid"#)) })).await;
    let second_workspace = directory.path().join("second");
    std::fs::create_dir(&second_workspace).unwrap();
    for (workspace, expected_id) in [(directory.path(), "1"), (second_workspace.as_path(), "2")] {
        // When
        request(
            &mut socket,
            "terminal",
            C::GetOrSpawnTerminalSurface(wire::GetOrSpawnTerminalSurfaceRequest {
                rows: Some(24),
                cols: Some(80),
                cwd: Some(workspace.to_string_lossy().into_owned()),
                owner: Some(wire::TerminalSurfaceOwnerV1 {
                    variant: Some(wire::terminal_surface_owner_v1::Variant::Workspace(
                        wire::TerminalSurfaceOwnerV1Workspace {
                            workspace_path: Some(workspace.to_string_lossy().into_owned()),
                        },
                    )),
                }),

                ..Default::default()
            }),
        )
        .await;

        // Then
        let deadline = Instant::now() + Duration::from_secs(10);
        while !workspace.join("child-pid").exists() {
            assert!(
                Instant::now() < deadline,
                "terminal startup command did not finish"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            std::fs::read_to_string(workspace.join("child-pty-id")).unwrap(),
            expected_id
        );
    }
    assert_eq!(
        std::fs::read_to_string(directory.path().join("child-data-dir")).unwrap(),
        directory.path().to_string_lossy()
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("child-alias"))
            .unwrap()
            .trim(),
        directory.path().join("bin").join(alias).to_string_lossy()
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("child-cli")).unwrap(),
        "fake-releash --help"
    );
    let wrapper = std::fs::read_to_string(directory.path().join("bin").join(alias)).unwrap();
    assert!(wrapper.contains(
        installation
            .path()
            .join("releash")
            .to_string_lossy()
            .as_ref()
    ));
    let child_pid = std::fs::read_to_string(directory.path().join("child-pid"))
        .unwrap()
        .parse::<i32>()
        .unwrap();
    quit(&mut daemon, &mut socket).await;
    assert_eq!(
        unsafe { libc::kill(child_pid, 0) },
        -1,
        "terminal child survived coordinated shutdown"
    );
    assert!(!directory.path().join("client-api.json").exists());
    let (mut restarted, next_discovery) = start(directory.path());
    assert_ne!(discovery["daemon_id"], next_discovery["daemon_id"]);
    assert_ne!(discovery["token"], next_discovery["token"]);
    let (mut socket, next_instance) = connect(&next_discovery).await;
    assert_ne!(instance, next_instance);
    assert_eq!(read_external_editor(&socket).await, "daemon-smoke");
    assert_eq!(read_external_editor(&socket).await, "daemon-smoke");
    quit(&mut restarted, &mut socket).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_daemon起動_ログ作成失敗でも従来どおりstoreとapiを利用できる() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("logs"), "unavailable log directory").unwrap();
    // When
    let (mut daemon, discovery) = start(directory.path());
    let (mut socket, _) = connect(&discovery).await;
    let wire::state_payload::Value::DesktopSettings(_) =
        read_state(&socket, "desktop-settings").await
    else {
        panic!("settings")
    };
    // Then
    quit(&mut daemon, &mut socket).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_daemon本番配線_repository一覧が購読へ配信される() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let legacy = directory.path().join(if cfg!(target_os = "macos") {
        "Library/Application Support/releash/workflows"
    } else {
        "config/releash/workflows"
    });
    std::fs::create_dir_all(legacy.join(".releash")).unwrap();
    std::fs::write(legacy.join(".releash/releash.lua"), "old").unwrap();
    std::fs::write(legacy.join("example.lua"), "return 42").unwrap();
    let (mut daemon, discovery) = start(directory.path());
    let (mut socket, _) = connect(&discovery).await;
    let repository = directory
        .path()
        .join("repository")
        .to_string_lossy()
        .into_owned();
    let mut states = socket
        .client
        .open_state_stream(rpc::OpenStateStreamRequest {
            client_id: "repositories".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    states
        .message::<rpc::OpenStateStreamResponse>()
        .await
        .unwrap()
        .unwrap();
    socket
        .client
        .start_state_subscription(rpc::StartStateSubscriptionRequest {
            client_id: "repositories".into(),
            subscription_id: "repositories".into(),
            target: "workspaces".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let initial: wire::OpenStateStreamResponse = to_wire(
        &states
            .message::<rpc::OpenStateStreamResponse>()
            .await
            .unwrap()
            .unwrap()
            .to_owned_message(),
    )
    .unwrap();
    assert!(matches!(
        initial.event,
        Some(wire::open_state_stream_response::Event::Snapshot(_))
    ));
    states
        .message::<rpc::OpenStateStreamResponse>()
        .await
        .unwrap()
        .unwrap();
    // When
    let result = request(
        &mut socket,
        "add-repo",
        wire::command_request::Command::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(repository.clone()),
        }),
    )
    .await;
    // Then
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event: wire::OpenStateStreamResponse = to_wire(
                &states
                    .message::<rpc::OpenStateStreamResponse>()
                    .await
                    .unwrap()
                    .unwrap()
                    .to_owned_message(),
            )
            .unwrap();
            let Some(wire::open_state_stream_response::Event::Change(change)) = event.event else {
                continue;
            };
            let Some(wire::state_payload::Value::Workspaces(list)) = change.payload.unwrap().value
            else {
                panic!("workspaces");
            };
            if list
                .repositories
                .unwrap()
                .items
                .iter()
                .any(|item| item.path.as_deref() == Some(repository.as_str()))
            {
                break;
            }
        }
    })
    .await
    .unwrap();
    drop(states);
    let wire::command_result::Command::AddRepoPath(added) = result else {
        panic!("add repo result");
    };
    assert!(added.added);
    let workflows = directory.path().join(".releash");
    assert!(!legacy.exists());
    assert!(!workflows.join(".releash").exists());
    assert_eq!(
        std::fs::read_to_string(workflows.join("example.lua")).unwrap(),
        "return 42"
    );
    assert!(workflows.join(".luarc.json").exists());
    assert!(workflows.join(".types/releash.lua").is_file());
    quit(&mut daemon, &mut socket).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn test_daemon本番配線_状態を購読へ配信する() {
    use std::os::unix::fs::PermissionsExt;
    use wire::command_request::Command as C;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let repo_path = root.join("repository");
    let repository = git2::Repository::init(&repo_path).unwrap();
    let signature = git2::Signature::now("daemon smoke", "smoke@example.test").unwrap();
    let tree_id = repository.index().unwrap().write_tree().unwrap();
    let commit = repository
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            "initial",
            &repository.find_tree(tree_id).unwrap(),
            &[],
        )
        .unwrap();
    let worktree = repo_path.to_str().unwrap();
    let fixture = root.join("provider-fixture");
    std::fs::write(&fixture, "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'claude 1.0.0'; exit; fi\nprintf '%s' \"$RELEASH_DATA_DIR\" > \"$0.data-dir.tmp\"; mv \"$0.data-dir.tmp\" \"$0.data-dir\"\nwhile :; do sleep 3600 & wait $!; done\n").unwrap();
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    request(
        &mut socket,
        "configured-repository",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(worktree.into()),
        }),
    )
    .await;
    let layer = repo_path.join(".releash");
    std::fs::create_dir(&layer).unwrap();
    std::fs::write(
        layer.join("repo-only.yml"),
        "description: repo\nnodes:\n  main:\n    command: echo ok\n",
    )
    .unwrap();
    let before = repository_files(&repo_path);
    for decision in [None, Some(true), Some(false)] {
        if let Some(trusted) = decision {
            request(
                &mut socket,
                "trust",
                C::DecideRepositoryTrust(wire::DecideRepositoryTrustRequest {
                    repo_path: Some(worktree.into()),
                    trusted: Some(trusted),
                }),
            )
            .await;
        }
        let result = request(
            &mut socket,
            "diagnose-worktree",
            C::DiagnoseWorkflowDirectory(wire::DiagnoseWorkflowDirectoryRequest {
                worktree: Some(worktree.into()),
                dir: None,
            }),
        )
        .await;
        let wire::command_result::Command::DiagnoseWorkflowDirectory(response) = result else {
            panic!("diagnostic report")
        };
        let report = response.report.unwrap();
        assert_eq!(
            report.workflows.iter().any(|w| w.name == "repo-only"),
            decision == Some(true)
        );
        assert_eq!(
            report
                .items
                .unwrap()
                .items
                .iter()
                .any(|item| item.code.as_deref() == Some("WFI001")),
            decision != Some(true)
        );
    }
    assert_eq!(repository_files(&repo_path), before);
    // When / Then: AgentSession notifier
    request(
        &mut socket,
        "provider",
        C::UpdateProviderExecutable(wire::UpdateProviderExecutableRequest {
            provider: Some("claude".into()),
            executable: Some(fixture.to_str().unwrap().into()),
        }),
    )
    .await;
    let selected = request(
        &mut socket,
        "session",
        C::CreateAgentSession(wire::CreateAgentSessionRequest {
            pane_id: None,
            workspace_identity: Some(worktree.into()),
            worktree_path: Some(worktree.into()),
            provider: Some("claude".into()),
            rows: Some(24),
            cols: Some(80),
            caller_request_id: Some(uuid::Uuid::new_v4().to_string()),
        }),
    )
    .await;
    let wire::command_result::Command::CreateAgentSession(selected) = selected else {
        panic!("session creation result");
    };
    let provider_data_dir = root.join("provider-fixture.data-dir");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !provider_data_dir.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("provider did not start");
    assert_eq!(
        std::fs::read_to_string(provider_data_dir).unwrap(),
        root.to_string_lossy()
    );
    let selected = selected.selection.unwrap();
    let selected_node_id = selected.node_id.unwrap();
    assert_eq!(
        selected.agent_session_id.as_deref(),
        Some(selected_node_id.as_str())
    );
    // 購読の最初の値は取得中で届くことがある。走査と実行木の読み取りが終わった値を待つ。
    let mut states = subscribe_workspaces(&socket).await;
    let snapshot = expect_workspace(&mut states, "initial execution tree", |value| {
        find_worktree(value, worktree).is_some_and(|tree| tree.snapshot.is_some())
    })
    .await;
    let tree = worktree_state(&snapshot, worktree)
        .snapshot
        .as_ref()
        .unwrap();
    let node_id = tree
        .nodes
        .as_ref()
        .unwrap()
        .items
        .iter()
        .find_map(|item| match &item.variant {
            Some(wire::workspace_tree_item::Variant::Node(node)) => node.id.clone(),
            _ => None,
        })
        .expect("standalone session node");
    assert_eq!(node_id, selected_node_id);
    request(
        &mut socket,
        "rename-session",
        C::RenameWorkspaceSessionNode(wire::RenameWorkspaceSessionNodeRequest {
            worktree_path: Some(worktree.into()),
            node_id: Some(node_id.clone()),
            name: Some("subscription verification".into()),
        }),
    )
    .await;
    expect_workspace(&mut states, "session rename", |value| worktree_state(value, worktree).snapshot.as_ref().unwrap().nodes.as_ref().unwrap().items.iter().any(|item| matches!(&item.variant, Some(wire::workspace_tree_item::Variant::Node(node)) if node.id.as_deref() == Some(&node_id) && node.title.as_deref() == Some("subscription verification")))).await;
    // When / Then: workflow notifier
    let workflows = root.join(".releash");
    std::fs::write(
        workflows.join("push-smoke.yml"),
        format!("\ndescription: push smoke\nnodes:\n  main:\n    command: while [ ! -f '{}' ]; do sleep 0.01; done; printf done\n    completion:\n      require: approval\n", root.join("output-ready").to_str().unwrap().replace('\'', "'\\''")),
    )
    .unwrap();
    let diagnosed = request(
        &mut socket,
        "diagnose-directory",
        C::DiagnoseWorkflowDirectory(wire::DiagnoseWorkflowDirectoryRequest {
            worktree: None,
            dir: Some(workflows.to_str().unwrap().into()),
        }),
    )
    .await;
    let wire::command_result::Command::DiagnoseWorkflowDirectory(diagnosed) = diagnosed else {
        panic!("diagnostic report");
    };
    let report = diagnosed.report.unwrap();
    assert!(report.workflows.iter().any(|w| w.name == "push-smoke"));
    assert!(report.facets.is_empty());
    for (dir, expected) in [
        ("relative".into(), connectrpc::ErrorCode::InvalidArgument),
        (
            root.join("missing").to_str().unwrap().to_string(),
            connectrpc::ErrorCode::NotFound,
        ),
    ] {
        let error = call(
            &socket.client,
            C::DiagnoseWorkflowDirectory(wire::DiagnoseWorkflowDirectoryRequest {
                worktree: None,
                dir: Some(dir),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, expected);
        if expected == connectrpc::ErrorCode::NotFound {
            assert_eq!(error.message.as_deref(), Some("Command failed"));
        }
    }
    assert!(!root.join("missing").exists());
    let workflow_result = request(
        &mut socket,
        "workflow",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("push-smoke".into()),
            worktree_path: Some(worktree.into()),
            ..Default::default()
        }),
    )
    .await;
    let wire::command_result::Command::StartWorkflow(workflow) = workflow_result else {
        panic!("workflow start result");
    };
    let execution_id = workflow.execution_id;
    expect_workspace(&mut states, "workflow start", |value| worktree_state(value, worktree).snapshot.as_ref().unwrap().nodes.as_ref().unwrap().items.iter().any(|item| matches!(&item.variant, Some(wire::workspace_tree_item::Variant::Node(node)) if node.id.as_deref() == Some(&execution_id) && node.title.as_deref() == Some("push-smoke")))).await;

    let mut execution =
        subscribe_state(&socket, "workflow-execution", vec![execution_id.clone()]).await;
    expect_state(&mut execution, "execution by id", |value| matches!(value, wire::state_payload::Value::WorkflowExecution(snapshot) if snapshot.value.is_some())).await;
    let mut output = subscribe_state(
        &socket,
        "workflow-output",
        vec![execution_id.clone(), "main".into()],
    )
    .await;
    expect_state(&mut output, "unsubmitted output", |value| matches!(value, wire::state_payload::Value::WorkflowOutput(snapshot) if snapshot.value.as_ref().is_some_and(|output| matches!(output.variant, Some(wire::workflow_output_view::Variant::NotSubmitted(_)))))).await;
    std::fs::write(root.join("output-ready"), "ready").unwrap();
    let mut missing = subscribe_state(
        &socket,
        "workflow-execution",
        vec![uuid::Uuid::new_v4().to_string()],
    )
    .await;
    expect_state(&mut missing, "missing execution", |value| matches!(value, wire::state_payload::Value::WorkflowExecution(snapshot) if snapshot.value.is_none())).await;
    let missing_id = uuid::Uuid::new_v4().to_string();
    let mut missing_output = subscribe_state(
        &socket,
        "workflow-output",
        vec![missing_id.clone(), "main".into()],
    )
    .await;
    expect_state(&mut missing_output, "missing output", |value| matches!(value, wire::state_payload::Value::WorkflowOutput(snapshot) if snapshot.value.is_none())).await;
    let mut missing_session =
        subscribe_state(&socket, "review-session-threads", vec![missing_id.clone()]).await;
    expect_state(&mut missing_session, "missing session", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.is_none())).await;
    let mut missing_thread = subscribe_state(
        &socket,
        "review-session-thread",
        vec![selected_node_id.clone(), missing_id.clone()],
    )
    .await;
    expect_state(&mut missing_thread, "missing thread", |value| matches!(value, wire::state_payload::Value::ReviewSessionThread(snapshot) if snapshot.value.is_none())).await;
    let mut missing_history = subscribe_state(
        &socket,
        "review-session-thread-history",
        vec![selected_node_id.clone(), missing_id],
    )
    .await;
    expect_state(&mut missing_history, "missing history", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreadHistory(snapshot) if snapshot.value.is_none())).await;
    drop((
        missing_output,
        missing_session,
        missing_thread,
        missing_history,
    ));
    // Given
    let oversized = serde_json::json!({"rank":4,"extra":"x".repeat(65_528)}).to_string();
    for metadata in [r#"{"rank":null}"#.to_owned(), oversized.clone()] {
        let invalid = C::CreateSessionReviewThread(wire::CreateSessionReviewThreadRequest {
            session_id: Some(selected_node_id.clone()),
            content: Some("invalid".into()),
            metadata: Some(metadata),
            ..Default::default()
        });
        // When
        let result = call(&socket.client, invalid).await;
        // Then
        assert!(result.is_err());
    }
    let mut session_threads = subscribe_state(
        &socket,
        "review-session-threads",
        vec![
            selected_node_id.clone(),
            "state=open".into(),
            "author=self".into(),
        ],
    )
    .await;
    expect_state(&mut session_threads, "empty session threads", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.is_empty()))).await;
    let created = request(
        &mut socket,
        "session-comment",
        C::CreateSessionReviewThread(wire::CreateSessionReviewThreadRequest {
            session_id: Some(selected_node_id.clone()),
            content: Some("session comment".into()),
            metadata: Some(r#"{"rank":3}"#.into()),
            ..Default::default()
        }),
    )
    .await;
    let wire::command_result::Command::CreateSessionReviewThread(created) = created else {
        panic!("session thread");
    };
    let created = created.thread.unwrap();
    assert_eq!(
        created.metadata["rank"].variant,
        Some(wire::thread_metadata_value::Variant::Integer(3))
    );
    let thread_id = created.id.unwrap();
    expect_state(&mut session_threads, "session thread created", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.iter().any(|thread| thread.id.as_deref() == Some(&thread_id))))).await;
    let mut worktree_threads = subscribe_state(
        &socket,
        "review-worktree-threads",
        vec![
            worktree.into(),
            "state=open".into(),
            r#"metadata={"rank":3}"#.into(),
            format!("thread={thread_id}"),
        ],
    )
    .await;
    expect_state(&mut worktree_threads, "worktree threads share session store", |value| matches!(value, wire::state_payload::Value::ReviewThreads(list) if list.items.len() == 1 && list.items[0].id.as_deref() == Some(&thread_id))).await;
    // Given
    let mut ranked = subscribe_state(
        &socket,
        "review-session-threads",
        vec![
            selected_node_id.clone(),
            "state=open".into(),
            r#"metadata={"rank":3}"#.into(),
        ],
    )
    .await;
    expect_state(&mut ranked, "rank matches", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.len() == 1 && list.items[0].id.as_deref() == Some(&thread_id)))).await;
    for metadata in [r#"{"rank":4,"bad":[]}"#.to_owned(), oversized] {
        let invalid = C::AppendSessionReviewComment(wire::AppendSessionReviewCommentRequest {
            session_id: Some(selected_node_id.clone()),
            thread_id: Some(thread_id.clone()),
            content: Some("invalid".into()),
            metadata: Some(metadata),
        });
        // When
        let result = call(&socket.client, invalid).await;
        let mut detail = subscribe_state(
            &socket,
            "review-session-thread",
            vec![selected_node_id.clone(), thread_id.clone()],
        )
        .await;
        // Then
        assert!(result.is_err());
        expect_state(&mut detail,"rejected append preserves the thread", |value| {
            matches!(value, wire::state_payload::Value::ReviewSessionThread(snapshot) if snapshot.value.as_ref().is_some_and(|thread| thread.comments.as_ref().is_some_and(|comments| comments.items.len()==1) && thread.metadata == created.metadata))
        }).await;
    }
    let mut history = subscribe_state(
        &socket,
        "review-session-thread-history",
        vec![selected_node_id.clone(), thread_id.clone()],
    )
    .await;
    expect_state(&mut history, "created history", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreadHistory(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.len() == 1))).await;
    request(
        &mut socket,
        "append-session-comment",
        C::AppendSessionReviewComment(wire::AppendSessionReviewCommentRequest {
            session_id: Some(selected_node_id.clone()),
            thread_id: Some(thread_id.clone()),
            content: Some("follow up".into()),
            metadata: Some(r#"{"rank":"3"}"#.into()),
        }),
    )
    .await;
    // Then
    expect_state(&mut ranked, "session excludes text rank", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.is_empty()))).await;
    expect_state(&mut worktree_threads, "worktree excludes text rank", |value| matches!(value, wire::state_payload::Value::ReviewThreads(list) if list.items.is_empty())).await;
    drop((ranked, worktree_threads));
    expect_state(&mut history, "appended history", |value| {
        use wire::review_history_entry_dto::Entry;
        use wire::thread_metadata_value::Variant;
        let wire::state_payload::Value::ReviewSessionThreadHistory(snapshot) = value else {return false};
        let Some(list) = &snapshot.value else {return false};
        list.items.len() == 2 &&
        matches!(&list.items[0].entry, Some(Entry::ThreadCreated(v)) if v.metadata["rank"].variant == Some(Variant::Integer(3))) &&
        matches!(&list.items[1].entry, Some(Entry::CommentAppended(v)) if v.metadata["rank"].variant == Some(Variant::Text("3".into())))
    }).await;
    request(
        &mut socket,
        "resolve-session-comment",
        C::ResolveSessionReviewThread(wire::ResolveSessionReviewThreadRequest {
            session_id: Some(selected_node_id.clone()),
            thread_id: Some(thread_id.clone()),
            outcome: Some("fixed".into()),
            summary: Some("addressed".into()),
        }),
    )
    .await;
    expect_state(&mut session_threads, "resolved thread excluded", |value| matches!(value, wire::state_payload::Value::ReviewSessionThreads(snapshot) if snapshot.value.as_ref().is_some_and(|list| list.items.is_empty()))).await;
    let mut thread = subscribe_state(
        &socket,
        "review-session-thread",
        vec![selected_node_id.clone(), thread_id.clone()],
    )
    .await;
    expect_state(&mut thread, "resolved thread by id", |value| matches!(value, wire::state_payload::Value::ReviewSessionThread(snapshot) if snapshot.value.as_ref().is_some_and(|thread| thread.state.as_ref().and_then(|state| state.value) == Some(wire::review_thread_state_dto::Value::Resolved as i32)))).await;
    drop((execution, output, missing, session_threads, history, thread));

    // When / Then: review threads reach the subscription after a comment command
    let has_production_comment = |list: &wire::ThreadExcerptsSnapshot| {
        list.items.iter().any(|item| {
            item.thread
                .as_ref()
                .unwrap()
                .comments
                .as_ref()
                .unwrap()
                .items
                .iter()
                .any(|comment| comment.content.as_deref() == Some("production comment"))
        })
    };
    let mut threads = subscribe_state(
        &socket,
        "review-threads",
        vec![worktree.into(), "head".into()],
    )
    .await;
    expect_state(&mut threads, "initial review threads", |value| matches!(value, wire::state_payload::Value::ThreadExcerpts(list) if !has_production_comment(list))).await;
    request(
        &mut socket,
        "comment",
        C::CreateReviewThread(wire::CreateReviewThreadRequest {
            worktree_name: Some(worktree.into()),
            content: Some("production comment".into()),
            ..Default::default()
        }),
    )
    .await;
    expect_state(&mut threads, "comment creation", |value| matches!(value, wire::state_payload::Value::ThreadExcerpts(list) if has_production_comment(list))).await;
    // When / Then: a thread on a line carries that line and the lines before it from the worktree diff
    std::fs::write(repo_path.join("excerpt.txt"), "first\nsecond\n").unwrap();
    request(
        &mut socket,
        "line comment",
        C::CreateReviewThread(wire::CreateReviewThreadRequest {
            worktree_name: Some(worktree.into()),
            file_path: Some("excerpt.txt".into()),
            line_number: Some(2),
            content: Some("line comment".into()),
            ..Default::default()
        }),
    )
    .await;
    expect_state(&mut threads, "thread excerpt", |value| {
        matches!(value, wire::state_payload::Value::ThreadExcerpts(list) if list.items.iter().any(|item| {
            item.lines
                .iter()
                .map(|line| (line.old_line, line.new_line, line.text.as_str(), line.targeted))
                .eq([(None, Some(1), "first", false), (None, Some(2), "second", true)])
        }))
    })
    .await;
    std::fs::remove_file(repo_path.join("excerpt.txt")).unwrap();
    // When / Then: the subscription owns the review-comments watch, without a comment command
    for entry in std::fs::read_dir(root.join("review-comments")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".events.json") {
            std::fs::write(&path, "[]").unwrap();
        }
    }
    expect_state(&mut threads, "external comment edit", |value| matches!(value, wire::state_payload::Value::ThreadExcerpts(list) if list.items.is_empty())).await;
    // When / Then: the directory subscription owns the worktree watch.
    let mut directory =
        subscribe_state(&socket, "directory", vec![worktree.into(), ".".into()]).await;
    directory.next().await.unwrap();
    std::fs::write(repo_path.join("smoke.txt"), "smoke").unwrap();
    expect_state(&mut directory, "directory after file change", |value| matches!(value, wire::state_payload::Value::Directory(snapshot) if snapshot.entries.iter().any(|entry| entry.path == "smoke.txt"))).await;
    // Given: a branch merged into the default branch through a merge commit.
    let side = repository
        .commit(
            None,
            &signature,
            &signature,
            "side",
            &repository.find_tree(tree_id).unwrap(),
            &[&repository.find_commit(commit).unwrap()],
        )
        .unwrap();
    repository
        .branch(
            "pushed-branch",
            &repository.find_commit(side).unwrap(),
            false,
        )
        .unwrap();
    repository
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            "merge",
            &repository.find_tree(tree_id).unwrap(),
            &[
                &repository.find_commit(commit).unwrap(),
                &repository.find_commit(side).unwrap(),
            ],
        )
        .unwrap();
    // When / Then: the workspace subscription owns the repository watch.
    assert!(!repository.path().join("worktrees").exists());
    let created = request(
        &mut socket,
        "create-first-linked",
        C::CreateWorktrees(wire::CreateWorktreesRequest {
            repo_path: worktree.into(),
            branches: vec!["pushed-branch".into()],
            ..Default::default()
        }),
    )
    .await;
    let wire::command_result::Command::CreateWorktrees(created) = created else {
        panic!("worktree creation result")
    };
    let linked = created.paths.into_iter().next().unwrap();
    expect_workspace(&mut states, "first linked worktree creation", |value| {
        any_branch(value, |branch| {
            branch.name.as_deref() == Some("pushed-branch")
                && branch.worktree_path.as_deref() == Some(linked.as_str())
        })
    })
    .await;
    request(
        &mut socket,
        "remove-linked",
        C::RemoveWorktree(wire::RemoveWorktreeRequest {
            repo_path: Some(worktree.into()),
            worktree_path: Some(linked.clone()),
            force: Some(true),
        }),
    )
    .await;
    expect_workspace(&mut states, "linked worktree removal", |value| {
        !any_branch(value, |branch| {
            branch.worktree_path.as_deref() == Some(linked.as_str())
        })
    })
    .await;
    let external = root.join("external-worktree");
    let reference = repository
        .find_reference("refs/heads/pushed-branch")
        .unwrap();
    let mut options = git2::WorktreeAddOptions::new();
    options.reference(Some(&reference));
    repository
        .worktree("external", &external, Some(&options))
        .unwrap();
    let external = external
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    expect_workspace(&mut states, "external linked worktree creation", |value| {
        any_branch(value, |branch| {
            branch.worktree_path.as_deref() == Some(external.as_str())
        })
    })
    .await;
    let db = rusqlite::Connection::open_with_flags(
        root.join("local-event-store.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let sessions = || {
        db.prepare(
            "SELECT event_type, detail FROM node_events WHERE node_execution_id = ? ORDER BY seq",
        )
        .unwrap()
        .query_map([&node_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };
    let before_quit = sessions();
    assert!(before_quit
        .iter()
        .any(|(event, _)| event == "session_attached"));
    assert!(!before_quit
        .iter()
        .any(|(event, _)| event == "process_exited"));
    quit(&mut daemon, &mut socket).await;
    assert_eq!(
        sessions(),
        before_quit,
        "terminal shutdown must preserve AgentSession state"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_親ui終了_stdinを閉じてもdaemonとterminalが動き続ける() {
    let directory = tempfile::tempdir().unwrap();
    let (mut daemon, discovery) = start_with_parent(directory.path(), true);
    let (mut socket, _) = connect(&discovery).await;
    request(
        &mut socket,
        "startup",
        wire::command_request::Command::UpdateTerminalStartupCommand(
            wire::UpdateTerminalStartupCommandRequest {
                command: Some(
                    "sleep 100 & echo $! > grandchild-pid; printf '%s' \"$$\" > child-pid".into(),
                ),
            },
        ),
    )
    .await;
    request(
        &mut socket,
        "terminal-parent",
        wire::command_request::Command::GetOrSpawnTerminalSurface(
            wire::GetOrSpawnTerminalSurfaceRequest {
                rows: Some(24),
                cols: Some(80),
                cwd: Some(directory.path().to_string_lossy().into_owned()),
                owner: Some(wire::TerminalSurfaceOwnerV1 {
                    variant: Some(wire::terminal_surface_owner_v1::Variant::Workspace(
                        wire::TerminalSurfaceOwnerV1Workspace {
                            workspace_path: Some(directory.path().to_string_lossy().into_owned()),
                        },
                    )),
                }),

                ..Default::default()
            },
        ),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !directory.path().join("child-pid").exists() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pids: Vec<i32> = ["child-pid", "grandchild-pid"]
        .iter()
        .map(|name| {
            std::fs::read_to_string(directory.path().join(name))
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
        .collect();
    drop(daemon.0.stdin.take());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(daemon.0.try_wait().unwrap().is_none());
    assert!(directory.path().join("client-api.json").exists());
    for pid in pids {
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0);
    }
    socket
        .client
        .get_server_info(rpc::GetServerInfoRequest::default())
        .await
        .unwrap();
    quit(&mut daemon, &mut socket).await;
    assert!(!directory.path().join("client-api.json").exists());
}

#[tokio::test]
async fn test_connect提出_worktreeなしで待機中nodeにartifactを記録する() {
    use std::os::unix::fs::PermissionsExt;
    use wire::command_request::Command as C;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let repo_path = root.join("repository");
    let repository = git2::Repository::init(&repo_path).unwrap();
    let signature = git2::Signature::now("daemon smoke", "smoke@example.test").unwrap();
    let tree_id = repository.index().unwrap().write_tree().unwrap();
    repository
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            "initial",
            &repository.find_tree(tree_id).unwrap(),
            &[],
        )
        .unwrap();
    let worktree = repo_path.to_str().unwrap();
    let fixture = root.join("provider-fixture");
    std::fs::write(&fixture, "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'claude 1.0.0'; exit; fi\nwhile :; do sleep 3600 & wait $!; done\n").unwrap();
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    request(
        &mut socket,
        "repository",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(worktree.into()),
        }),
    )
    .await;
    request(
        &mut socket,
        "provider",
        C::UpdateProviderExecutable(wire::UpdateProviderExecutableRequest {
            provider: Some("claude".into()),
            executable: Some(fixture.to_str().unwrap().into()),
        }),
    )
    .await;
    let workflows = root.join(".releash");
    let instructions = workflows.join("instructions");
    std::fs::create_dir_all(&instructions).unwrap();
    std::fs::write(
        instructions.join("submit-smoke.md"),
        "Submit the result artifact.",
    )
    .unwrap();
    std::fs::write(workflows.join("submit-smoke.yml"), "\ndescription: Connect artifact submission\nschemas:\n  result: {type: object, properties: {result: {type: string}}, required: [result]}\nnodes:\n  main:\n    session: {provider: claude, facets: {instruction: instructions/submit-smoke.md}}\n    artifact: result\n").unwrap();
    let started = request(
        &mut socket,
        "workflow",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("submit-smoke".into()),
            worktree_path: Some(worktree.into()),
            ..Default::default()
        }),
    )
    .await;
    let wire::command_result::Command::StartWorkflow(started) = started else {
        panic!("workflow start");
    };
    let execution_id = started.execution_id;
    let mut execution =
        subscribe_state(&socket, "workflow-execution", vec![execution_id.clone()]).await;
    let state = expect_state(&mut execution, "artifact waiting session", |value| matches!(value, wire::state_payload::Value::WorkflowExecution(snapshot) if snapshot.value.as_ref().is_some_and(|view| view.node_executions.as_ref().is_some_and(|nodes| nodes.items.iter().any(|node| node.session_id.is_some() && node.has_artifact == Some(false)))))).await;
    let wire::state_payload::Value::WorkflowExecution(state) = state else {
        unreachable!()
    };
    let node_id = state
        .value
        .unwrap()
        .node_executions
        .unwrap()
        .items
        .into_iter()
        .find(|node| node.node_name.as_deref() == Some("main"))
        .unwrap()
        .id
        .unwrap();
    let value = wire::WorkflowValue {
        variant: Some(wire::workflow_value::Variant::ObjectValue(
            wire::WorkflowValueObject {
                entries: [(
                    "result".into(),
                    wire::WorkflowValue {
                        variant: Some(wire::workflow_value::Variant::StringValue(
                            wire::ResultString {
                                value: Some("accepted".into()),
                            },
                        )),
                    },
                )]
                .into_iter()
                .collect(),
            },
        )),
    };
    let mut node_artifact = subscribe_state(&socket, "node-artifact", vec![node_id.clone()]).await;
    expect_state(&mut node_artifact, "node artifact before submit", |state| matches!(state, wire::state_payload::Value::WorkflowOutput(snapshot) if snapshot.value.as_ref().is_some_and(|output| matches!(output.variant, Some(wire::workflow_output_view::Variant::NotSubmitted(_)))))).await;
    // When
    request(
        &mut socket,
        "submit",
        C::WorkflowSubmitOutput(wire::WorkflowSubmitOutputRequest {
            node_execution_id: Some(node_id.clone()),
            artifact: Some(wire::WorkflowSubmitArtifactInput {
                contract: Some("result".into()),
                value: Some(value.clone()),
            }),
        }),
    )
    .await;
    // Then
    expect_state(&mut execution, "artifact recorded on target node", |state| matches!(state, wire::state_payload::Value::WorkflowExecution(snapshot) if snapshot.value.as_ref().is_some_and(|view| view.node_executions.as_ref().is_some_and(|nodes| nodes.items.iter().any(|node| node.id.as_deref() == Some(&node_id) && node.has_artifact == Some(true) && node.artifact.as_ref().is_some_and(|artifact| artifact.contract.as_deref() == Some("result") && artifact.value.as_ref() == Some(&value))))))).await;
    let mut output = subscribe_state(
        &socket,
        "workflow-output",
        vec![execution_id, "main".into()],
    )
    .await;
    expect_state(&mut output, "submitted output", |state| matches!(state, wire::state_payload::Value::WorkflowOutput(snapshot) if snapshot.value.as_ref().is_some_and(|output| matches!(&output.variant, Some(wire::workflow_output_view::Variant::Submitted(output)) if output.contract.as_deref() == Some("result") && output.structured_output.as_ref() == Some(&value))))).await;
    expect_state(&mut node_artifact, "node artifact after submit", |state| matches!(state, wire::state_payload::Value::WorkflowOutput(snapshot) if snapshot.value.as_ref().is_some_and(|output| matches!(&output.variant, Some(wire::workflow_output_view::Variant::Submitted(output)) if output.structured_output.as_ref() == Some(&value))))).await;
    drop((execution, output, node_artifact));
    quit(&mut daemon, &mut socket).await;
}

#[tokio::test]
async fn test_daemon状態購読_server_infoと一致し停止受理後にstoppingを配信する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let (mut daemon, discovery) = start(directory.path());
    let (socket, _) = connect(&discovery).await;
    let response = socket
        .client
        .get_server_info(rpc::GetServerInfoRequest::default())
        .await
        .unwrap();
    let info: wire::GetServerInfoResponse = to_wire(&response.into_owned()).unwrap();
    let eligibility = info.cli_installation.as_ref().unwrap();
    assert_eq!(
        eligibility.status,
        wire::CliInstallationStatus::Development as i32
    );
    let error = socket
        .client
        .install_cli(rpc::InstallCliRequest::default())
        .await
        .unwrap_err();
    assert_eq!(error.code, connectrpc::ErrorCode::FailedPrecondition);
    assert_eq!(error.message.as_deref(), Some(eligibility.reason.as_str()));
    let gui = directory
        .path()
        .join("AppTranslocation/id/Releash.app/Contents/MacOS/releash-desktop");
    std::fs::create_dir_all(gui.parent().unwrap()).unwrap();
    std::fs::write(&gui, "").unwrap();
    let response = socket
        .client
        .check_login_registration(rpc::CheckLoginRegistrationRequest {
            executable_path: gui.to_str().unwrap().into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let registration: wire::CheckLoginRegistrationResponse =
        to_wire(&response.into_owned()).unwrap();
    assert_eq!(
        registration.status,
        if cfg!(target_os = "macos") {
            wire::LoginRegistrationStatus::Translocated
        } else {
            wire::LoginRegistrationStatus::Allowed
        } as i32
    );
    let response = socket
        .client
        .check_login_registration(rpc::CheckLoginRegistrationRequest {
            executable_path: std::env::current_exe().unwrap().to_str().unwrap().into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let registration: wire::CheckLoginRegistrationResponse =
        to_wire(&response.into_owned()).unwrap();
    assert_eq!(
        registration.status,
        wire::LoginRegistrationStatus::Allowed as i32
    );
    let mut stream = subscribe_state(&socket, "daemon-info", vec![]).await;
    // When / Then
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .unwrap()
            .unwrap(),
        wire::state_payload::Value::DaemonInfo(info.clone())
    );
    assert_eq!(info.serving_status, wire::ServingStatus::Serving as i32);
    socket
        .client
        .stop_daemon(rpc::StopDaemonRequest::default())
        .await
        .unwrap();
    let mut stopping = info;
    stopping.serving_status = wire::ServingStatus::Stopping as i32;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .unwrap()
            .unwrap(),
        wire::state_payload::Value::DaemonInfo(stopping)
    );
    drop(stream);
    let deadline = Instant::now() + Duration::from_secs(20);
    while daemon.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!directory.path().join("client-api.json").exists());
}

#[path = "daemon_smoke/file_workspace_acceptance.rs"]
mod file_workspace_acceptance;

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn test_履歴_B007_B020_ArchiveのSessionとWorkflowを時刻順に購読し名前で絞る() {
    use std::os::unix::fs::PermissionsExt;
    use wire::command_request::Command as C;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let repo_path = root.join("repository");
    let repository = git2::Repository::init(&repo_path).unwrap();
    let signature = git2::Signature::now("history acceptance", "history@example.test").unwrap();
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
    let worktree = repo_path.to_str().unwrap();
    let fixture = root.join("provider-fixture");
    std::fs::write(&fixture, "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'claude 1.0.0'; exit; fi\nexec sleep 3600\n").unwrap();
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (mut daemon, discovery) = start(&root);
    let (mut socket, _) = connect(&discovery).await;
    request(
        &mut socket,
        "repository",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(worktree.into()),
        }),
    )
    .await;
    request(
        &mut socket,
        "provider",
        C::UpdateProviderExecutable(wire::UpdateProviderExecutableRequest {
            provider: Some("claude".into()),
            executable: Some(fixture.to_str().unwrap().into()),
        }),
    )
    .await;
    let mut sessions = Vec::new();
    for name in ["Thread 面の見せ方", "Session B"] {
        let created = request(
            &mut socket,
            "session",
            C::CreateAgentSession(wire::CreateAgentSessionRequest {
                workspace_identity: Some(worktree.into()),
                worktree_path: Some(worktree.into()),
                provider: Some("claude".into()),
                rows: Some(24),
                cols: Some(80),
                caller_request_id: Some(uuid::Uuid::new_v4().to_string()),
                ..Default::default()
            }),
        )
        .await;
        let wire::command_result::Command::CreateAgentSession(created) = created else {
            panic!("session creation")
        };
        let created = created.selection.unwrap();
        let node = created.node_id.unwrap();
        request(
            &mut socket,
            "rename",
            C::RenameWorkspaceSessionNode(wire::RenameWorkspaceSessionNodeRequest {
                worktree_path: Some(worktree.into()),
                node_id: Some(node.clone()),
                name: Some(name.into()),
            }),
        )
        .await;
        sessions.push((created.agent_session_id.unwrap(), node));
    }
    let workflows = root.join(".releash");
    std::fs::write(workflows.join("development-v4.yml"), "\ndescription: history acceptance\nnodes:\n  main:\n    command: printf done\n    completion:\n      require: approval\n").unwrap();
    // Session B の Archive、workflow の更新、Session A の Archive を別々の秒にする。
    let archive = |execution: &str| {
        C::ArchiveWorkspaceWorkflowExecution(wire::ArchiveWorkspaceWorkflowExecutionRequest {
            worktree_path: Some(worktree.into()),
            execution_id: Some(execution.into()),
        })
    };
    request(&mut socket, "archive", archive(&sessions[1].1)).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let started = request(
        &mut socket,
        "workflow",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("development-v4".into()),
            worktree_path: Some(worktree.into()),
            ..Default::default()
        }),
    )
    .await;
    let wire::command_result::Command::StartWorkflow(started) = started else {
        panic!("workflow start")
    };
    let workflow = started.execution_id;
    let mut execution =
        subscribe_state(&socket, "workflow-execution", vec![workflow.clone()]).await;
    expect_state(&mut execution, "workflow waiting for approval", |value| {
        matches!(value, wire::state_payload::Value::WorkflowExecution(snapshot)
            if snapshot.value.iter().flat_map(|tree| &tree.node_executions)
                .flat_map(|nodes| &nodes.items).any(|node| node.can_approve == Some(true)))
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    request(&mut socket, "archive", archive(&workflow)).await;
    request(&mut socket, "archive", archive(&sessions[0].1)).await;
    // When
    let mut history = subscribe_state(&socket, "archived-history", vec![worktree.into()]).await;
    let snapshot = expect_state(&mut history, "three archived rows", |value| {
        matches!(value,
            wire::state_payload::Value::ArchivedHistory(list) if list.items.len() == 3
        )
    })
    .await;
    // Then
    let wire::state_payload::Value::ArchivedHistory(list) = snapshot else {
        unreachable!()
    };
    let ids = list
        .items
        .iter()
        .map(|item| match item.variant.as_ref().unwrap() {
            wire::archived_history_item::Variant::Session(session) => {
                session.agent_session_id.as_str()
            }
            wire::archived_history_item::Variant::Workflow(workflow) => {
                workflow.execution_id.as_deref().unwrap()
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            sessions[0].0.as_str(),
            workflow.as_str(),
            sessions[1].0.as_str()
        ]
    );
    let titles = list
        .items
        .iter()
        .map(|item| match item.variant.as_ref().unwrap() {
            wire::archived_history_item::Variant::Session(session) => session.name.as_str(),
            wire::archived_history_item::Variant::Workflow(workflow) => {
                workflow.title.as_deref().unwrap()
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(titles, ["Thread 面の見せ方", "development-v4", "Session B"]);
    // When
    let mut filtered = subscribe_state(
        &socket,
        "archived-history",
        vec![worktree.into(), "search=thread".into()],
    )
    .await;
    let snapshot = expect_state(&mut filtered, "name search", |value| {
        matches!(value, wire::state_payload::Value::ArchivedHistory(_))
    })
    .await;
    // Then
    let wire::state_payload::Value::ArchivedHistory(list) = snapshot else {
        unreachable!()
    };
    assert_eq!(list.items.len(), 1);
    let Some(wire::archived_history_item::Variant::Session(session)) = &list.items[0].variant
    else {
        panic!("only the matching Session remains")
    };
    assert_eq!(session.agent_session_id, sessions[0].0);
    assert_eq!(session.name, "Thread 面の見せ方");
    drop((history, filtered));
    quit(&mut daemon, &mut socket).await;
}

#[path = "daemon_smoke/unreadable_execution_acceptance.rs"]
mod unreadable_execution_acceptance;

#[tokio::test(flavor = "multi_thread")]
async fn test_利用者の層_既存の移行先または指定先だけに補完を作る() {
    for specified in [false, true] {
        // Given
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let home = root.join(".releash");
        let custom = root.join("custom");
        let legacy = root.join(if cfg!(target_os = "macos") {
            "Library/Application Support/releash/workflows"
        } else {
            "config/releash/workflows"
        });
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("same.yml"), "old").unwrap();
        if !specified {
            std::fs::create_dir(&home).unwrap();
            std::fs::write(home.join("same.yml"), "user").unwrap();
        }
        // When
        let (mut daemon, discovery) = start_with_workflows(
            Path::new(env!("CARGO_BIN_EXE_releashd")),
            root,
            false,
            specified.then_some(custom.as_path()),
        );
        let (mut socket, _) = connect(&discovery).await;
        quit(&mut daemon, &mut socket).await;
        // Then
        assert_eq!(
            std::fs::read_to_string(legacy.join("same.yml")).unwrap(),
            "old"
        );
        assert!(!legacy.join(".types").exists());
        if specified {
            assert!(!home.exists());
            assert!(custom.join(".types/releash.lua").is_file());
        } else {
            assert_eq!(
                std::fs::read_to_string(home.join("same.yml")).unwrap(),
                "user"
            );
            assert!(home.join(".types/releash.lua").is_file());
        }
    }
}

fn repository_files(
    path: &Path,
) -> std::collections::BTreeMap<std::path::PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            entries.insert(entry.path(), None);
            entries.extend(repository_files(&entry.path()));
        } else {
            entries.insert(entry.path(), Some(std::fs::read(entry.path()).unwrap()));
        }
    }
    entries
}

async fn registered_worktree(root: &Path) -> (Daemon, Socket, std::path::PathBuf) {
    registered_worktree_with_executable(root, Path::new(env!("CARGO_BIN_EXE_releashd"))).await
}

async fn registered_worktree_with_executable(
    root: &Path,
    executable: &Path,
) -> (Daemon, Socket, std::path::PathBuf) {
    use wire::command_request::Command as C;
    let path = root.join("repo");
    let git = git2::Repository::init(&path).unwrap();
    let signature = git2::Signature::now("test", "test@example.com").unwrap();
    let tree = git.index().unwrap().write_tree().unwrap();
    git.commit(
        Some("HEAD"),
        &signature,
        &signature,
        "initial",
        &git.find_tree(tree).unwrap(),
        &[],
    )
    .unwrap();
    let (daemon, discovery) = start_executable(executable, root, false);
    let (mut socket, _) = connect(&discovery).await;
    let worktree = path.to_str().unwrap();
    request(
        &mut socket,
        "add",
        C::AddRepoPath(wire::AddRepoPathRequest {
            path: Some(worktree.into()),
        }),
    )
    .await;
    (daemon, socket, path)
}

async fn trust_repository(socket: &mut Socket, worktree: &str) {
    use wire::command_request::Command as C;
    request(
        socket,
        "trust",
        C::DecideRepositoryTrust(wire::DecideRepositoryTrustRequest {
            repo_path: Some(worktree.into()),
            trusted: Some(true),
        }),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_定義の起動_リポジトリを信用した後にだけ起動できる() {
    use wire::command_request::Command as C;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (mut daemon, mut socket, path) = registered_worktree(&root).await;
    let worktree = path.to_str().unwrap();
    std::fs::create_dir(path.join(".releash")).unwrap();
    std::fs::write(
        path.join(".releash/local.yml"),
        "description: local
nodes:
  main:
    command: echo ok
",
    )
    .unwrap();
    let launch = || {
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("local".into()),
            worktree_path: Some(worktree.into()),
            ..Default::default()
        })
    };
    // When
    let rejected = call(&socket.client, launch()).await;
    // Then
    assert!(rejected.is_err());
    // When
    trust_repository(&mut socket, worktree).await;
    // Then
    request(&mut socket, "start", launch()).await;
    quit(&mut daemon, &mut socket).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_定義名の購読_信用した作業ツリーに層を作ると新しい定義名が届く() {
    // Given
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (mut daemon, mut socket, path) = registered_worktree(&root).await;
    let worktree = path.to_str().unwrap();
    trust_repository(&mut socket, worktree).await;
    let layer = path.join(".releash");
    let mut names = subscribe_state(&socket, "workflow-names", vec![worktree.into()]).await;
    expect_state(&mut names, "層の作成前", |value| {
        matches!(value, wire::state_payload::Value::WorkflowNames(list) if !list.items.iter().any(|name| name == "added"))
    }).await;
    // When
    std::fs::create_dir(&layer).unwrap();
    std::fs::write(
        layer.join("added.yml"),
        "description: added\nnodes:\n  main: {command: echo ok}\n",
    )
    .unwrap();
    // Then
    expect_state(&mut names, "層の作成後", |value| {
        matches!(value, wire::state_payload::Value::WorkflowNames(list) if list.items.iter().any(|name| name == "added"))
    }).await;
    drop(names);
    quit(&mut daemon, &mut socket).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_command起動_サーバの隣のcliをproviderと同じwrapperから実行し保存先を継承する() {
    use wire::command_request::Command as C;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let installation = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let executable = install_beside_fake_cli(installation.path());
    let (mut daemon, mut socket, path) =
        registered_worktree_with_executable(&root, &executable).await;
    let alias = if cfg!(debug_assertions) {
        "releash-dev"
    } else {
        "releash"
    };
    std::fs::write(
        root.join(".releash/cli-check.yml"),
        format!(
            r#"description: CLI
nodes:
  main:
    command: |
      command -v releash > primary-path
      releash --help > primary-output
      command -v {alias} > alias-path
      {alias} --version > alias-output
      printf '%s' "$RELEASH_DATA_DIR" > data-dir
      : > done
"#
        ),
    )
    .unwrap();
    // When
    request(
        &mut socket,
        "start",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("cli-check".into()),
            worktree_path: Some(path.to_string_lossy().into_owned()),
            ..Default::default()
        }),
    )
    .await;
    // Then
    tokio::time::timeout(Duration::from_secs(10), async {
        while !path.join("done").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Command did not finish");
    let read = |file: &str| std::fs::read_to_string(path.join(file)).unwrap();
    assert_eq!(
        read("primary-path").trim(),
        root.join("bin/releash").to_string_lossy()
    );
    assert_eq!(read("primary-output"), "fake-releash --help");
    assert_eq!(
        read("alias-path").trim(),
        root.join("bin").join(alias).to_string_lossy()
    );
    assert_eq!(read("alias-output"), "fake-releash --version");
    assert_eq!(read("data-dir"), root.to_string_lossy());

    // Given
    use std::os::unix::fs::PermissionsExt;
    let fixture = root.join("provider-fixture");
    std::fs::write(
        &fixture,
        r#"#!/bin/sh
if [ "$1" = --version ]; then echo 'claude 1.0.0'; exit; fi
printf '%s' "$RELEASH_DATA_DIR" > provider-data-dir
command -v releash > provider-path
releash --help > provider-output
: > provider-done
exec cat
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
    request(
        &mut socket,
        "provider",
        C::UpdateProviderExecutable(wire::UpdateProviderExecutableRequest {
            provider: Some("claude".into()),
            executable: Some(fixture.to_str().unwrap().into()),
        }),
    )
    .await;
    let workflows = root.join(".releash");
    std::fs::create_dir_all(workflows.join("instructions")).unwrap();
    std::fs::write(workflows.join("instructions/provider.md"), "Check the CLI.").unwrap();
    std::fs::write(
        workflows.join("provider-check.yml"),
        r#"description: Provider CLI
nodes:
  main:
    session: {provider: claude, facets: {instruction: instructions/provider.md}}
"#,
    )
    .unwrap();

    // When
    request(
        &mut socket,
        "provider-check",
        C::StartWorkflow(wire::StartWorkflowRequest {
            workflow_name: Some("provider-check".into()),
            worktree_path: Some(path.to_string_lossy().into_owned()),
            ..Default::default()
        }),
    )
    .await;

    // Then
    tokio::time::timeout(Duration::from_secs(10), async {
        while !path.join("provider-done").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("provider did not start");
    assert_eq!(read("provider-data-dir"), root.to_string_lossy());
    assert_eq!(read("provider-path"), read("primary-path"));
    assert_eq!(read("provider-output"), read("primary-output"));
    quit(&mut daemon, &mut socket).await;
}
