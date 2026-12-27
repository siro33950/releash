fn value(result: impl serde::Serialize) -> Result<serde_json::Value, serde_json::Value> {
    serde_json::to_value(result).map_err(|error| serde_json::json!(error.to_string()))
}

use base64::Engine;
use releashd::test_support::integration::transport::ClientCommandDispatch;
use releashd::test_support::integration::wire;
use serde_json::Value;
use std::sync::Arc;

use prost::Message;
use serde_json::json;

fn parity_app() -> (ClientTestDependencies, Arc<ClientCommandDispatch>) {
    parity_app_with_runtime(None)
}

fn parity_app_with_runtime(
    runtime: Option<Arc<releashd::test_support::integration::workflow::WorkflowRuntimeUsecase>>,
) -> (ClientTestDependencies, Arc<ClientCommandDispatch>) {
    let (mut app, _, store) = make_client_dependencies();
    let runtime = runtime.unwrap_or_else(|| {
        let gateway =
            crate::adaptor_controller_api_mod::test_support::RecordingRuntimeGateway::default();
        Arc::new(crate::adaptor_controller_api_mod::test_support::runtime(
            Arc::new(gateway),
            Arc::new(
                releashd::test_support::integration::workflow::ExecutionTreeArchiveFactRepository::new(
                    store.clone(),
                ),
            ),
        ))
    });
    app.client.workflow_runtime_usecase = Some(runtime);
    app.client.review_comment_usecase = Some(Arc::new(
        releashd::test_support::integration::platform::build_review_comment_usecase(),
    ));
    app.client.workspace_state_store = Some(Arc::new(
        releashd::test_support::integration::platform::WorkspaceStateStore::with_store(store),
    ));
    use releashd::test_support::integration::sessions::FakeProviderExecutableConfigRepository;
    use releashd::test_support::integration::sessions::FakeProviderExecutableProbeGateway;
    app.client.provider_availability_usecase = Some(Arc::new(
        releashd::test_support::integration::sessions::ProviderAvailabilityUsecase::initialize(
            Arc::new(FakeProviderExecutableConfigRepository::default()),
            Arc::new(FakeProviderExecutableProbeGateway::default()),
            Default::default(),
        )
        .unwrap(),
    ));
    let mut dispatch = ClientCommandDispatch::new(
        releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
            releashd::test_support::integration::daemon::serving(),
        ),
    );
    dispatch.register_dependencies(&app.client);
    let dispatch = Arc::new(dispatch);
    app.dispatch = Some(dispatch.clone());
    (app, dispatch)
}

async fn assert_parity(
    dispatch: &ClientCommandDispatch,
    command: &str,
    args: Value,
    expected: Result<Value, Value>,
) {
    let payload = wire::command_request_from_value(command, args).unwrap();
    let request = wire::CommandRequest::decode(payload.encode_to_vec().as_slice()).unwrap();
    let actual = match dispatch.dispatch(request.command.unwrap()).await {
        Ok(result) => Ok(releashd::test_support::integration::transport::from_value(
            wire::CommandResult {
                command: Some(result),
            },
        )
        .unwrap()),
        Err(error) => {
            Err(releashd::test_support::integration::transport::from_value(error).unwrap())
        }
    };
    assert_eq!(actual, expected, "{command}");
}

#[tokio::test]
pub async fn test_クライアントdispatch_proto全commandの登録と引数検証() {
    // Given
    let (app, dispatch) = parity_app();
    // When / Then
    assert!(wire::COMMAND_NAMES.contains(&"start_workflow"));
    assert!(wire::COMMAND_NAMES.contains(&"refresh_workspaces"));
    for command in wire::COMMAND_NAMES {
        assert!(dispatch.contains(command), "{command}");
    }
    for args in [json!({}), json!({"workflowName":9})] {
        let error = invoke_dispatch(&app, "start_workflow", args)
            .await
            .unwrap_err();
        assert_eq!(error["code"], "INVALID_REQUEST");
    }
}

#[tokio::test]
pub async fn test_クライアントrpc_期限切れで処理を止め要求枠を再利用できる() {
    // Given
    let mut dispatch = ClientCommandDispatch::new(
        releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
            releashd::test_support::integration::daemon::serving(),
        ),
    );
    let started = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Semaphore::new(0));
    let completed = Arc::new(tokio::sync::Semaphore::new(0));
    let active = Arc::new(tokio::sync::Semaphore::new(1));
    let notifications = (
        started.clone(),
        resume.clone(),
        completed.clone(),
        active.clone(),
    );
    dispatch.register_domain(
        &["start_workflow"],
        Box::new(move |_| {
            let (started, resume, completed, active) = notifications.clone();
            Box::pin(async move {
                let _active = active.acquire_owned().await.unwrap();
                started.notify_one();
                resume.acquire().await.unwrap().forget();
                completed.add_permits(1);
                Ok(wire::command_result::Command::StartWorkflow(
                    wire::StartWorkflowResponse {
                        execution_id: "done".into(),
                    },
                ))
            })
        }),
    );
    let data = tempfile::tempdir().unwrap();
    let router = crate::adaptor_controller_api_mod::test_support::test_router_with_optional_deps(
        data.path(),
        "client",
        Some(releashd::test_support::integration::transport::client_api_deps(Arc::new(dispatch))),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = releashd::test_support::integration::transport::connect_client(
        &releashd::test_support::integration::transport::ClientEndpoint {
            url: format!("http://{address}"),
            token: "client".into(),
        },
    );
    use std::time::Duration;
    // Connect converts its std deadline to Tokio time, including earlier virtual advances.
    let timeout = || {
        tokio::time::Instant::now()
            .into_std()
            .saturating_duration_since(std::time::Instant::now())
            + Duration::from_secs(3)
    };
    for attempt in 1..=64 {
        let request = client.start_workflow_with_options(
            releashd::test_support::integration::transport::rpc::StartWorkflowRequest {
                workflow_name: Some("workflow".into()),
                worktree_path: Some("/repo".into()),
                ..Default::default()
            },
            connectrpc::client::CallOptions::default().with_timeout(timeout()),
        );
        tokio::pin!(request);
        tokio::select! {
            _ = started.notified() => {}
            result = &mut request => panic!("request {attempt} returned before handler started: {result:?}"),
            _ = tokio::time::sleep(Duration::from_secs(2)) => panic!("request {attempt}: no handler start, available permits: {}",active.available_permits()),
        }
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(3)).await;
        let result = request.await;
        tokio::time::resume();
        assert_eq!(
            result.unwrap_err().code,
            connectrpc::ErrorCode::DeadlineExceeded
        );
        let stopped = tokio::time::timeout(std::time::Duration::from_secs(1), active.acquire())
            .await
            .unwrap_or_else(|_| {
                panic!("request {attempt}: handler still holds permit after deadline")
            })
            .unwrap();
        drop(stopped);
    }
    // When
    resume.add_permits(1);
    let result = client
        .start_workflow_with_options(
            releashd::test_support::integration::transport::rpc::StartWorkflowRequest {
                workflow_name: Some("workflow".into()),
                worktree_path: Some("/repo".into()),
                ..Default::default()
            },
            connectrpc::client::CallOptions::default().with_timeout(timeout()),
        )
        .await
        .unwrap();
    // Then
    assert_eq!(result.into_owned().execution_id, "done");
    assert_eq!(completed.available_permits(), 1);
    server.abort();
}

fn mutation_repository() -> (tempfile::TempDir, String) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("repository");
    let repo = git2::Repository::init(&path).unwrap();
    let signature = git2::Signature::now("test", "test@example.com").unwrap();
    let tree_id = repo.index().unwrap().write_tree().unwrap();
    let tree = repo.find_tree(tree_id).unwrap();
    repo.commit(
        Some("refs/heads/base"),
        &signature,
        &signature,
        "initial",
        &tree,
        &[],
    )
    .unwrap();
    repo.set_head("refs/heads/base").unwrap();
    (temp, path.to_string_lossy().into_owned())
}

#[tokio::test]
pub async fn test_操作command_connectの実行結果とエラーがdispatchと一致する() {
    // Given
    let (_temp, path) = mutation_repository();
    let repo = git2::Repository::open(&path).unwrap();
    let path = repo.workdir().unwrap().to_string_lossy().into_owned();
    let gateway = Arc::new(
        crate::adaptor_controller_api_mod::test_support::RecordingRuntimeGateway::default(),
    );
    let runtime = Arc::new(crate::adaptor_controller_api_mod::test_support::runtime(
        gateway.clone(),
        Arc::new(releashd::test_support::integration::workflow::NoopArchiveRepository),
    ));
    let (mut app, _, _store) = make_client_dependencies();
    app.client.workflow_runtime_usecase = Some(runtime.clone());
    app.client.review_comment_usecase = Some(Arc::new(
        releashd::test_support::integration::platform::build_review_comment_usecase(),
    ));
    let config = app.client.config_repository.as_ref().unwrap();
    let mut settings = config.load().unwrap();
    settings.add_repo_path(&path);
    config.save(settings).unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut dispatch = ClientCommandDispatch::new(
        releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
            releashd::test_support::integration::daemon::serving(),
        ),
    );
    dispatch.register_dependencies(&app.client);
    let dispatch = Arc::new(dispatch);
    app.dispatch = Some(dispatch.clone());
    let router = crate::adaptor_controller_api_mod::test_support::test_router_with_optional_deps(
        data.path(),
        "client",
        Some(releashd::test_support::integration::transport::client_api_deps(dispatch)),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = releashd::test_support::integration::transport::connect_client(
        &releashd::test_support::integration::transport::ClientEndpoint {
            url: format!("http://{address}"),
            token: "client".into(),
        },
    );

    let cases = [
        ("refresh_workspaces", json!({}), true),
        (
            "workflow_submit_output",
            json!({"nodeExecutionId":"missing-node","artifact":{"contract":"review-result","value":{"status":"approved"}}}),
            false,
        ),
    ];
    assert_eq!(
        cases
            .iter()
            .map(|(name, _, _)| *name)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );
    // When / Then
    for (command, args, succeeds) in cases {
        let expected = invoke_dispatch(&app, command, args.clone()).await;
        assert_eq!(expected.is_ok(), succeeds, "{command}: {expected:?}");
        if let Err(error) = &expected {
            assert!(error.is_string(), "usecase error: {command}: {error}");
        }
        let actual =
            releashd::test_support::integration::transport::request_client(&client, command, args)
                .await
                .map_err(|error| {
                    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                        .decode(error.details[0].value.as_ref().unwrap())
                        .unwrap();
                    releashd::test_support::integration::transport::from_value(
                        wire::CommandError::decode(bytes.as_slice()).unwrap(),
                    )
                    .unwrap()
                });
        assert_eq!(actual, expected, "{command}");
    }
    server.abort();
}

#[tokio::test]
pub async fn test_worktree削除_protoは実引数の成功とusecaseエラーを保持する() {
    async fn wait_for_deletion(
        runtime: &releashd::test_support::integration::workflow::WorkflowRuntimeUsecase,
        path: &str,
    ) {
        releashd::test_support::wait_until(
            std::time::Duration::from_secs(5),
            &format!("worktree mutation available at {path}"),
            async || runtime.begin_worktree_mutation(path).err(),
            Option::is_none,
        )
        .await;
    }
    // Given
    let (_temp, path) = mutation_repository();
    let (app, dispatch) = parity_app();
    let uc = app.client.app_state.as_ref().unwrap().git_usecase.clone();
    let branch = "feature/parity";
    let worktree_path = uc
        .create_worktree(&path, branch, true, Some("base"))
        .unwrap()
        .path;
    let runtime = app.client.workflow_runtime_usecase.as_ref().unwrap();
    // When / Then
    std::fs::write(
        std::path::Path::new(&worktree_path).join("dirty.txt"),
        "dirty",
    )
    .unwrap();
    let expected = outcome(
        invoke_dispatch(
            &app,
            "remove_worktree",
            json!({"repoPath": path.clone(),"worktreePath": worktree_path.clone(),"force": false}),
        )
        .await,
    );
    assert!(expected.is_err());
    assert_parity(
        &dispatch,
        "remove_worktree",
        json!({"repoPath":path,"worktreePath":worktree_path,"force":false}),
        expected,
    )
    .await;
    let expected = outcome(
        invoke_dispatch(
            &app,
            "remove_worktree",
            json!({"repoPath": path.clone(),"worktreePath": worktree_path.clone(),"force": true}),
        )
        .await,
    );
    assert!(expected.is_ok());
    wait_for_deletion(runtime.as_ref(), &worktree_path).await;
    uc.create_worktree(&path, branch, false, Some("base"))
        .unwrap();
    std::fs::write(
        std::path::Path::new(&worktree_path).join("dirty.txt"),
        "dirty",
    )
    .unwrap();
    assert_parity(
        &dispatch,
        "remove_worktree",
        json!({"repoPath":path,"worktreePath":worktree_path,"force":true}),
        expected,
    )
    .await;
    wait_for_deletion(runtime.as_ref(), &worktree_path).await;
    assert!(!std::path::Path::new(&worktree_path).exists());
}

#[tokio::test]
pub async fn test_staging変更_protoは複数pathとusecaseエラーを保持する() {
    // Given
    let (_temp, path) = mutation_repository();
    let (app, dispatch) = parity_app();
    let paths = vec!["space name.txt".to_string(), "日本語.txt".to_string()];
    for name in &paths {
        std::fs::write(std::path::Path::new(&path).join(name), name).unwrap();
    }
    let uc = app.client.app_state.as_ref().unwrap().code_usecase.clone();
    let expected = outcome(
        invoke_dispatch(
            &app,
            "git_stage",
            json!({"repoPath": path.clone(),"paths": paths.clone()}),
        )
        .await,
    );
    assert!(expected.is_ok());
    uc.git_unstage(&path, paths.clone()).unwrap();
    // When / Then
    assert_parity(
        &dispatch,
        "git_stage",
        json!({"repoPath":path,"paths":paths}),
        expected,
    )
    .await;
    assert_eq!(
        git2::Repository::open(&path)
            .unwrap()
            .index()
            .unwrap()
            .len(),
        2
    );
    let expected = outcome(
        invoke_dispatch(
            &app,
            "git_unstage",
            json!({"repoPath": path.clone(),"paths": paths.clone()}),
        )
        .await,
    );
    uc.git_stage(&path, paths.clone()).unwrap();
    assert_parity(
        &dispatch,
        "git_unstage",
        json!({"repoPath":path,"paths":paths}),
        expected,
    )
    .await;
    assert_eq!(
        git2::Repository::open(&path)
            .unwrap()
            .index()
            .unwrap()
            .len(),
        0
    );
    for name in ["git_stage", "git_unstage"] {
        let missing = format!("{path}/missing-repo");
        let expected =
            outcome(invoke_dispatch(&app, name, json!({"repoPath":missing,"paths":paths})).await);
        assert!(expected.is_err());
        assert_parity(
            &dispatch,
            name,
            json!({"repoPath":missing,"paths":paths}),
            expected,
        )
        .await;
    }
}

#[tokio::test]
pub async fn test_workflow変更_protoは実引数とruntime結果を保持する() {
    // Given
    use crate::adaptor_controller_api_mod::test_support::RecordingRuntimeGateway;
    let directory = tempfile::tempdir().unwrap();
    let worktree = directory
        .path()
        .canonicalize()
        .unwrap()
        .join("workspace with space");
    std::fs::create_dir(&worktree).unwrap();
    let worktree_path = worktree.to_str().unwrap();
    let gateway = Arc::new(RecordingRuntimeGateway::default());
    let runtime = Arc::new(crate::adaptor_controller_api_mod::test_support::runtime(
        gateway.clone(),
        Arc::new(releashd::test_support::integration::workflow::NoopArchiveRepository),
    ));
    let (app, dispatch) = parity_app_with_runtime(Some(runtime));
    for failure in [false, true] {
        if failure {
            *gateway.start_error.lock().unwrap() = Some(
                releashd::test_support::integration::workflow::WorkflowError::technical(
                    "start failed",
                ),
            );
        }
        // When / Then
        let expected = outcome(
            invoke_dispatch(&app, "start_workflow", json!({"workflowName": "workflow-name","worktreePath": worktree_path,"request": Some("日本語の依頼")}))
            .await,
        );
        assert_eq!(expected.is_err(), failure, "{expected:?}");
        assert_parity(&dispatch, "start_workflow", json!({"workflowName":"workflow-name","worktreePath":worktree_path,"request":"日本語の依頼"}), expected).await;
    }
    let starts = gateway.starts.lock().unwrap();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0], starts[1]);
    assert_eq!(starts[0].workflow_name, "workflow-name");
    assert_eq!(starts[0].worktree_path, worktree_path);
    assert_eq!(starts[0].request.as_deref(), Some("日本語の依頼"));
}

fn outcome<T: serde::Serialize, E: serde::Serialize>(result: Result<T, E>) -> Result<Value, Value> {
    result
        .map_err(|error| serde_json::to_value(error).unwrap())
        .and_then(value)
}

async fn invoke_dispatch(
    app: &ClientTestDependencies,
    command: &str,
    args: Value,
) -> Result<Value, Value> {
    let dispatch = app.dispatch.as_ref().unwrap();
    let request = wire::command_request_from_value(command, args)
        .map_err(|error| json!({"code":"INVALID_REQUEST", "message":error}))?;
    dispatch
        .dispatch(request.command.unwrap())
        .await
        .map(|command| {
            releashd::test_support::integration::transport::from_value(wire::CommandResult {
                command: Some(command),
            })
            .unwrap()
        })
        .map_err(|error| releashd::test_support::integration::transport::from_value(error).unwrap())
}

#[tokio::test]
pub async fn test_workspace保存_connectで保存した項目を再起動後に復元する() {
    // Given

    let data = tempfile::tempdir().unwrap();
    let worktree = data.path().join("worktree");
    std::fs::create_dir_all(worktree.join("src")).unwrap();
    std::fs::write(worktree.join("src/main.rs"), "fn main() {}\n").unwrap();
    let state = json!({"version":1,"tabs":{"editors":[{"path":"src/main.rs","name":"main.rs"}]},"layout":{"centerTab":"editor","activeView":"git","leftNavCollapsed":true,"rightCollapsed":true,"rightBottomCollapsed":false}});
    let (app, _) = parity_app();
    let mut deps = app.client;
    deps.workspace_state_store = Some(Arc::new(
        releashd::test_support::integration::platform::workspace_state_store(
            data.path().to_owned(),
        ),
    ));
    let mut dispatch = ClientCommandDispatch::new(
        releashd::test_support::integration::daemon::DaemonUsecase::test_with_repository(
            releashd::test_support::integration::daemon::serving(),
        ),
    );
    dispatch.register_dependencies(&deps);
    let router = crate::adaptor_controller_api_mod::test_support::test_router_with_optional_deps(
        data.path(),
        "client",
        Some(releashd::test_support::integration::transport::client_api_deps(Arc::new(dispatch))),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (shutdown_sender, shutdown_receiver) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        // When
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_receiver.await;
            })
            .await
            .unwrap();
    });
    let client = releashd::test_support::integration::transport::connect_client(
        &releashd::test_support::integration::transport::ClientEndpoint {
            url: format!("http://{address}"),
            token: "client".into(),
        },
    );
    // Then
    let mut requested = state.clone();
    requested["etag"] = json!("0");
    let saved = releashd::test_support::integration::transport::request_client(
        &client,
        "save_workspace_state",
        json!({"worktreeName":"workspace","state":requested}),
    )
    .await
    .unwrap();
    let saved = &saved["state"];
    assert_eq!(saved["etag"], json!("1"));
    assert_eq!(saved["version"], json!(1));
    drop(client);
    shutdown_sender.send(()).unwrap();
    server.await.unwrap();
    drop(deps);
    let restarted = releashd::test_support::integration::platform::workspace_state_store(
        data.path().to_owned(),
    );
    let expected = state;
    let restored = crate::adaptor_gateway_workspace_state_repository_impl::load(
        &restarted,
        "workspace",
        worktree.to_str().unwrap(),
    )
    .await
    .unwrap()
    .unwrap();
    use releashd::test_support::integration::persistence::EventCodecRegistry;
    use releashd::test_support::integration::platform::LocalDomainEvent;
    let encoded = EventCodecRegistry::new()
        .encode(&LocalDomainEvent::WorkspaceStateChanged(Box::new(
            restored.clone(),
        )))
        .unwrap();
    let mut restored = wire::WorkspaceStateDto::try_from(restored).unwrap();
    restored.etag = Some("1".into());
    let mut restored =
        wire::from_message("releash.client.v1.WorkspaceStateDto", &restored).unwrap();
    restored.as_object_mut().unwrap().remove("etag");
    assert_eq!(restored, expected);
    let connection =
        rusqlite::Connection::open(data.path().join("local-event-store.sqlite3")).unwrap();
    let persisted: Vec<u8> = connection.query_row("SELECT payload FROM events WHERE event_type = 'workspace.state_changed' ORDER BY global_sequence DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    assert_eq!(persisted, encoded.payload);
}

#[tokio::test]
pub async fn test_生成要求_workflow名とworkspaceのetagの欠落を拒否する() {
    // Given
    let (_, dispatch) = parity_app();
    use wire::command_request::Command;
    // When / Then
    for request in [
        Command::StartWorkflow(wire::StartWorkflowRequest::default()),
        Command::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
            worktree_name: Some("workspace".into()),
            state: Some(wire::WorkspaceStateDto {
                pane_layout: None,
                version: Some(2),
                ..Default::default()
            }),
        }),
    ] {
        let error = dispatch.dispatch(request).await.unwrap_err();
        assert_eq!(
            releashd::test_support::integration::transport::from_value(error).unwrap()["code"],
            "INVALID_REQUEST"
        );
    }
}

#[tokio::test]
pub async fn test_登録希望_proto経由の一般設定保存から独立して永続化する() {
    // Given
    let (app, dispatch) = parity_app();
    let repository = app.client.config_repository.as_ref().unwrap();
    let original = repository.load().unwrap();
    for requested in [true, false] {
        // When
        assert_parity(
            &dispatch,
            "update_login_item_preference",
            json!({"requested": requested}),
            Ok(Value::Null),
        )
        .await;
        for start_minimized in [true, false] {
            assert_parity(
                &dispatch,
                "update_app_settings",
                json!({"app": {"start_minimized": start_minimized}}),
                Ok(Value::Null),
            )
            .await;
            // Then
            let mut expected = original.clone();
            expected.update_auto_launch(requested);
            expected.update_start_minimized(start_minimized);
            assert_eq!(repository.load().unwrap(), expected);
        }
    }
    // When
    let error = dispatch
        .dispatch(wire::command_request::Command::UpdateLoginItemPreference(
            wire::UpdateLoginItemPreferenceRequest { requested: None },
        ))
        .await
        .unwrap_err();
    // Then
    assert_eq!(
        releashd::test_support::integration::transport::from_value(error).unwrap()["code"],
        "INVALID_REQUEST"
    );
    assert!(!repository.load().unwrap().auto_launch());
}

#[tokio::test]
pub async fn test_一般設定保存_必須入力の欠落ではどの設定も変更しない() {
    // Given
    let (app, dispatch) = parity_app();
    let repository = app.client.config_repository.as_ref().unwrap();
    let original = repository.load().unwrap();
    for app in [
        None,
        Some(wire::WindowSettings {
            start_minimized: None,
        }),
    ] {
        // When
        let error = dispatch
            .dispatch(wire::command_request::Command::UpdateAppSettings(
                wire::UpdateAppSettingsRequest { app },
            ))
            .await
            .unwrap_err();
        // Then
        assert_eq!(
            releashd::test_support::integration::transport::from_value(error).unwrap()["code"],
            "INVALID_REQUEST"
        );
        assert_eq!(repository.load().unwrap(), original);
    }
}

struct ClientTestDependencies {
    data_dir: std::path::PathBuf,
    client: releashd::test_support::integration::transport::ClientDependencies,
    dispatch: Option<Arc<ClientCommandDispatch>>,
}
fn make_client_dependencies() -> (
    ClientTestDependencies,
    std::path::PathBuf,
    Arc<releashd::test_support::integration::persistence::LocalEventStore>,
) {
    let (dependencies, data_dir, store) =
        crate::adaptor_controller_client_workflow_mod::tests::make_read_only_app();
    (
        ClientTestDependencies {
            data_dir: data_dir.clone(),
            client: dependencies.client,
            dispatch: None,
        },
        data_dir,
        store,
    )
}

#[tokio::test]
pub async fn test_行threadの側_protoと保存復元で前後の側を保持する() {
    use releashd::test_support::integration::client_protocol::wire::review_line_side_dto::Value as Side;
    for (side, expected) in [
        ("deletions", Side::Deletions),
        ("additions", Side::Additions),
    ] {
        // Given
        let (app, dispatch) = parity_app();
        let args = json!({"worktreeName":"repository","filePath":"file.rs","lineNumber":2,"endLine":3,
            "side":side,"endSide":side,"content":"selected line"});
        // When
        let request = wire::command_request_from_value("create_review_thread", args).unwrap();
        let response = dispatch.dispatch(request.command.unwrap()).await.unwrap();
        let result =
            releashd::test_support::integration::transport::from_value(wire::CommandResult {
                command: Some(response),
            })
            .unwrap();
        // Then
        assert_eq!(result["thread"]["target"]["side"], side);
        assert_eq!(result["thread"]["target"]["endSide"], side);
        let threads = app
            .client
            .review_comment_usecase
            .as_ref()
            .unwrap()
            .list_threads(
                &app.data_dir,
                "repository",
                None,
                releashd::test_support::integration::platform::ReviewActor::human(),
            )
            .unwrap();
        let target = wire::ReviewThreadDto::try_from(threads[0].clone())
            .unwrap()
            .target
            .unwrap();
        assert_eq!(target.side.unwrap().value, Some(expected as i32));
        assert_eq!(target.line_number, Some(2));
        assert_eq!(target.end_line, Some(3));
    }
}
