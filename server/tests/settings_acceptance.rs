use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::StreamExt;
use releashd::test_support::{wait_for_daemon_discovery, wait_until};

use releashd::test_support::integration::client_protocol::{rpc, wire};
fn to_wire<T: prost::Message + Default>(
    value: &impl buffa::Message,
) -> Result<T, connectrpc::ConnectError> {
    T::decode(buffa::Message::encode_to_vec(value).as_slice())
        .map_err(|e| connectrpc::ConnectError::internal(e.to_string()))
}
struct Socket {
    client: rpc::ClientServiceClient<connectrpc::client::HttpClient>,
}
type StateStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = wire::state_payload::Value> + Send>>;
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
struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn start(directory: &Path) -> (Daemon, Socket) {
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_releashd"))
            .arg("--data-dir")
            .arg(directory)
            .env_remove("RELEASH_DATA_DIR")
            .env("RELEASH_WORKFLOWS_DIR", directory.join("workflows"))
            .current_dir(directory)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let discovery = wait_for_daemon_discovery(&mut daemon.0, directory).await;
    let config = connectrpc::client::ClientConfig::new(
        format!("http://127.0.0.1:{}", discovery["port"])
            .parse()
            .unwrap(),
    )
    .with_default_header(
        "authorization",
        format!("Bearer {}", discovery["token"].as_str().unwrap()),
    );
    (
        daemon,
        Socket {
            client: rpc::ClientServiceClient::new(
                connectrpc::client::HttpClient::plaintext_http2_only(),
                config,
            ),
        },
    )
}

// B-005, B-006, B-007
#[tokio::test(flavor = "multi_thread")]
async fn test_リポジトリ名_originと一覧の同名から決めて配信する() {
    // Given
    let data = tempfile::tempdir().unwrap();
    let repos = tempfile::tempdir().unwrap();
    let (_daemon, socket) = start(data.path()).await;
    let mut expected = Vec::new();
    for (folder, origin, name) in [
        (
            "work",
            "https://github.com/siro33950/releash.git",
            "releash",
        ),
        (
            "articles",
            "https://gitlab.com/example/different.git",
            "articles",
        ),
        (
            "other",
            "git@github.com:example/releash.git",
            "example/releash",
        ),
    ] {
        let path = repos.path().join(folder);
        let git = git2::Repository::init(&path).unwrap();
        let signature = git2::Signature::now("acceptance", "acceptance@example.com").unwrap();
        let tree_id = git.index().unwrap().write_tree().unwrap();
        let tree = git.find_tree(tree_id).unwrap();
        git.commit(Some("HEAD"), &signature, &signature, "initial", &tree, &[])
            .unwrap();
        git.remote("origin", origin).unwrap();
        // When
        socket
            .client
            .add_repo_path(rpc::AddRepoPathRequest {
                path: Some(path.to_str().unwrap().into()),
                ..Default::default()
            })
            .await
            .unwrap();
        expected.push((path.to_string_lossy().into_owned(), name.to_string()));
        if folder == "other" {
            expected[0].1 = "siro33950/releash".into();
        }
        let mut stream = subscribe_state(&socket, "workspaces", vec![]).await;
        // Then
        wait_until(
            Duration::from_secs(10),
            &format!("workspace rows {expected:?}"),
            async || {
                let value = stream.next().await.expect("workspace stream ended");
                let wire::state_payload::Value::Workspaces(snapshot) = value else {
                    return None;
                };
                Some(
                    snapshot
                        .repositories
                        .unwrap()
                        .items
                        .into_iter()
                        .map(|row| (row.path.unwrap(), row.name.unwrap()))
                        .collect::<Vec<_>>(),
                )
            },
            |rows| {
                rows.as_ref()
                    .is_some_and(|rows| expected.iter().all(|row| rows.contains(row)))
            },
        )
        .await;
    }
}

// B-016
#[tokio::test(flavor = "multi_thread")]
async fn test_ターミナル起動コマンド_確定した値を再購読して取得する() {
    // Given
    let data = tempfile::tempdir().unwrap();
    let (_daemon, socket) = start(data.path()).await;
    // When
    socket
        .client
        .update_terminal_startup_command(rpc::UpdateTerminalStartupCommandRequest {
            command: Some("echo accepted".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    // Then
    let mut stream = subscribe_state(&socket, "terminal-startup-command", vec![]).await;
    let value = tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("ターミナル起動コマンド_確定した値を再購読して取得する: timed out waiting for stream.next()")
        .unwrap();
    let wire::state_payload::Value::TerminalStartupCommand(command) = value else {
        panic!("terminal command payload");
    };
    assert_eq!(command.value.as_deref(), Some("echo accepted"));
}
