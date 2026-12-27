use releashd::test_support::integration::fixtures::fixtures_adaptor_gateway_terminal_surface_runtime_gateway_impl_insert_test_session as insert_test_session;
use releashd::test_support::integration::fixtures::fixtures_usecase_terminal_surface_spawn_usecase_workspace_owner as workspace_owner;
use releashd::test_support::integration::platform::TechnicalFailure;

use parking_lot::Mutex;
use releashd::test_support::integration::platform::IncrementalCheckpointJournal;
use releashd::test_support::integration::platform::NativeTerminalCheckpoint;
use releashd::test_support::integration::platform::NativeTerminalCheckpointRecord;
use releashd::test_support::integration::platform::NativeTerminalEmulator;
use releashd::test_support::integration::platform::TechnicalFailureNature;
use releashd::test_support::integration::platform::TerminalCheckpointFileStore;
use releashd::test_support::integration::terminal::attach_checkpoint;
use releashd::test_support::integration::terminal::remove_checkpoint_target;
use releashd::test_support::integration::terminal::BackgroundCheckpointFixture;
use releashd::test_support::integration::terminal::TerminalRuntimeSpawnRequest;
use releashd::test_support::integration::terminal::TerminalSurface;
use releashd::test_support::integration::terminal::TerminalSurfaceGateway;
use releashd::test_support::integration::terminal::TerminalSurfaceGatewayError;
use releashd::test_support::integration::terminal::TerminalSurfaceOwner;
use releashd::test_support::integration::terminal::TerminalSurfaceRuntimeGatewayFor;
use releashd::test_support::integration::terminal::CHECKPOINT_JOURNAL_COMPACTION_BYTES;
use releashd::test_support::integration::terminal::TERMINAL_SURFACE_SCROLLBACK_ROWS;
use releashd::test_support::integration::workspace::WorkspaceIdentity;
use std::sync::Arc;
use std::time::Duration;

#[test]
pub fn test_ターミナル画面_再起動復元_復元点破損時は新規画面で上書きしない() {
    let data_dir = tempfile::TempDir::new().unwrap();
    let store = TerminalCheckpointFileStore::new(data_dir.path(), TERMINAL_SURFACE_SCROLLBACK_ROWS);
    store
        .save(
            "workspace:5:/repo",
            &NativeTerminalCheckpoint {
                replay: "recoverable".to_string(),
                sequence: 4,
                cols: 80,
                rows: 24,
            },
        )
        .unwrap();
    let checkpoint_path = std::fs::read_dir(data_dir.path().join("terminal-surfaces"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&checkpoint_path, b"{broken-checkpoint").unwrap();
    let gateway = TerminalSurfaceRuntimeGatewayFor::new(data_dir.path().to_path_buf());

    let result = releashd::test_support::integration::terminal::get_or_spawn(
        &releashd::test_support::integration::telemetry::TelemetryGateway,
        &gateway,
        &releashd::test_support::integration::platform::TerminalSurfaceEventHub::new(),
        24,
        80,
        Some("/repo".to_string()),
        workspace_owner("/repo"),
        None,
    );
    assert!(result.is_err());
    assert_eq!(
        std::fs::read(checkpoint_path).unwrap(),
        b"{broken-checkpoint"
    );
}

#[test]
pub fn test_ターミナル画面_pty起動は初期checkpoint永続化を待たない() {
    let data_dir = tempfile::TempDir::new().unwrap();
    std::fs::write(
        data_dir.path().join("terminal-surfaces"),
        b"not-a-directory",
    )
    .unwrap();
    let gateway = TerminalSurfaceRuntimeGatewayFor::new(data_dir.path().to_path_buf());

    gateway
        .spawn_runtime(TerminalRuntimeSpawnRequest {
            runtime_generation: 1,
            owner: workspace_owner("/repo"),
            rows: 24,
            cols: 80,
            cwd: Some(data_dir.path().to_string_lossy().into_owned()),
            process: None,
            initial_terminal_surface: None,
        })
        .unwrap();

    gateway.request_runtime_stop(1).unwrap();
}

#[tokio::test]
pub async fn test_定期保存の期限切れ_子を回収して保留データと保存枠を返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store =
        TerminalCheckpointFileStore::new(directory.path(), TERMINAL_SURFACE_SCROLLBACK_ROWS);
    let journal = Arc::new(Mutex::new(IncrementalCheckpointJournal::new(
        NativeTerminalCheckpoint {
            replay: String::new(),
            sequence: 0,
            cols: 80,
            rows: 24,
        },
        false,
    )));
    journal
        .lock()
        .record(NativeTerminalCheckpointRecord::Output {
            sequence: 1,
            data: "kept-output".into(),
        })
        .unwrap();
    let background = BackgroundCheckpointFixture::new(
        store.clone(),
        "deadline".into(),
        1,
        Arc::new(Mutex::new(NativeTerminalEmulator::new(
            80,
            24,
            TERMINAL_SURFACE_SCROLLBACK_ROWS,
        ))),
        journal.clone(),
    );
    let attempt = background.clone();
    // When
    crate::adaptor_gateway_shared_background_worker::assert_expired_releases(async move {
        attempt.flush().await
    })
    .await;
    // Then
    assert!(background.io_available());
    let pending = journal.lock().take_pending();
    assert!(pending.base.is_some());
    assert_eq!(pending.records.len(), 1);
    journal.lock().restore_failed(pending);
    background.flush().await.unwrap();
    let loaded = store.load("deadline").unwrap().unwrap();
    assert_eq!(loaded.sequence, 1);
    assert!(loaded.replay.contains("kept-output"));
}

fn attach_missing_checkpoint_target(
    directory: &std::path::Path,
    background_flush: bool,
) -> TerminalSurfaceRuntimeGatewayFor {
    let gateway = TerminalSurfaceRuntimeGatewayFor::default();
    insert_test_session(&gateway, 1, "missing-checkpoint", Some("/repo"), None);
    let journal = Arc::new(Mutex::new(IncrementalCheckpointJournal::new(
        NativeTerminalCheckpoint {
            replay: String::new(),
            sequence: 0,
            cols: 80,
            rows: 24,
        },
        false,
    )));
    if background_flush {
        journal
            .lock()
            .record(NativeTerminalCheckpointRecord::Output {
                sequence: 1,
                data: "x"
                    .repeat(CHECKPOINT_JOURNAL_COMPACTION_BYTES as usize)
                    .into(),
            })
            .unwrap();
    }
    let store = TerminalCheckpointFileStore::new(directory, TERMINAL_SURFACE_SCROLLBACK_ROWS);
    attach_checkpoint(&gateway, 1, store, journal, background_flush);
    remove_checkpoint_target(&gateway, 1);
    gateway
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
pub async fn test_checkpoint背景保存_scheduler経由でも対象不存在を業務の失敗として返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let gateway = attach_missing_checkpoint_target(directory.path(), true);
    // When / Then
    assert_eq!(
        gateway.flush_checkpoints(),
        Err(TerminalSurfaceGatewayError::NotFound(
            "Terminal Surface for PTY 1 not found".into()
        ))
    );
}

#[test]
pub fn test_checkpoint一括保存_compactのio失敗を保持する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let gateway = attach_missing_checkpoint_target(directory.path(), false);
    gateway.insert_surface(TerminalSurface::new_with_session_key(
        1,
        "missing-checkpoint".into(),
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "missing-checkpoint")
            .unwrap(),
        None,
    ));
    let path = directory.path().join("terminal-surfaces");
    std::fs::write(&path, b"file").unwrap();
    let source = std::fs::create_dir_all(&path).unwrap_err();
    assert_eq!(source.kind(), std::io::ErrorKind::AlreadyExists);
    // When / Then
    assert_eq!(
        gateway.flush_checkpoints(),
        Err(TerminalSurfaceGatewayError::Technical(TechnicalFailure {
            nature: TechnicalFailureNature::Other,
            message: source.to_string(),
        }))
    );
}

#[test]
pub fn test_ターミナル画面終了_sighupを無視するプロセスも強制終了してから登録簿から削除する() {
    // Given
    use releashd::test_support::integration::terminal::kill_runtime_generation;
    use releashd::test_support::integration::terminal::TerminalProcessLaunch;
    let data_dir = tempfile::TempDir::new().unwrap();
    let pid_file = data_dir.path().join("pid");
    let gateway = TerminalSurfaceRuntimeGatewayFor::new(data_dir.path().to_path_buf());
    let owner =
        TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "session:test").unwrap();
    gateway
        .spawn_runtime(TerminalRuntimeSpawnRequest {
            runtime_generation: 1,
            owner: owner.clone(),
            rows: 24,
            cols: 80,
            cwd: Some(data_dir.path().to_string_lossy().into_owned()),
            process: Some(
                TerminalProcessLaunch::new(
                    "/bin/sh",
                    vec![
                        "-c".into(),
                        r#"trap '' HUP; echo $$ > "$1.tmp"; mv "$1.tmp" "$1"; exec sleep 30"#
                            .into(),
                        "test-shell".into(),
                        pid_file.to_string_lossy().into_owned(),
                    ],
                    releashd::test_support::integration::platform::ChildProcessEnvironment::new(
                        vec![],
                    )
                    .unwrap(),
                )
                .unwrap(),
            ),
            initial_terminal_surface: None,
        })
        .unwrap();
    gateway.insert_surface(TerminalSurface::new_with_session_key(
        1,
        owner.stable_key(),
        owner,
        None,
    ));
    gateway.start_output_reader(1).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let pid = loop {
        match std::fs::read_to_string(&pid_file) {
            Ok(pid) => break pid.trim().to_owned(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => assert!(
                std::time::Instant::now() < deadline,
                "waiting for SIGHUP handler, PID file {pid_file:?} still absent: {error}"
            ),
            Err(error) => panic!("reading PID file {pid_file:?}: {error}"),
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    // When
    kill_runtime_generation(&gateway, 1).unwrap();

    // Then
    assert!(gateway.snapshot(1).is_none());
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive, "process {pid} survived the stop");
}

#[test]
fn test_端末のシェル起動_移動後もworkspaceの作業場所を渡す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bash-init.sh"), "").unwrap();
    let mut gateway = TerminalSurfaceRuntimeGatewayFor::new(dir.path().into());
    gateway.test_bash_init_dir = Some(dir.path().into());
    let owner = workspace_owner("/repo");
    let key = owner.stable_key();
    gateway
        .spawn_runtime(TerminalRuntimeSpawnRequest {
            runtime_generation: 1,
            owner: owner.clone(),
            rows: 24,
            cols: 80,
            cwd: Some(dir.path().to_string_lossy().into_owned()),
            process: None,
            initial_terminal_surface: None,
        })
        .unwrap();
    gateway.insert_surface(TerminalSurface::new(1_u64, owner, None));
    gateway.start_output_reader(1).unwrap();
    // When
    gateway.write(&key, "result=$PWD/result; cd / && printf '%s' \"$RELEASH_WORKTREE_PATH\" > \"$result.tmp\" && /bin/mv \"$result.tmp\" \"$result\"; exit\r").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let result = dir.path().join("result");
    let path = loop {
        match std::fs::read_to_string(&result) {
            Ok(path) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "waiting for shell to publish {result:?} after cd: {error}, terminal: {:?}",
                    gateway.snapshot(1)
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("reading {result:?}: {error}"),
        }
    };
    gateway.wait_runtime_output_drain(1).unwrap();
    // Then
    assert_eq!(path, "/repo");
}

#[test]
fn test_端末のシェル起動_wrapperの作成失敗を技術的な失敗として返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bin"), "").unwrap();
    let gateway = TerminalSurfaceRuntimeGatewayFor::new(dir.path().into());
    // When
    let result = gateway.spawn_runtime(TerminalRuntimeSpawnRequest {
        runtime_generation: 1,
        owner: workspace_owner("/repo"),
        rows: 24,
        cols: 80,
        cwd: None,
        process: None,
        initial_terminal_surface: None,
    });
    // Then
    assert!(
        matches!(result, Err(TerminalSurfaceGatewayError::Technical(error)) if error.message.contains("alias bin dir"))
    );
}

#[test]
pub fn test_端末のプロセス起動_起動内容の変数を保ち端末のidと表示設定を優先する() {
    use releashd::test_support::integration::platform::ChildProcessEnvironment;
    use releashd::test_support::integration::terminal::TerminalProcessLaunch;
    // Given
    let data_dir = tempfile::tempdir().unwrap();
    let gateway = TerminalSurfaceRuntimeGatewayFor::new(data_dir.path().to_path_buf());
    let environment = ChildProcessEnvironment::new(vec![
        ("CUSTOM".into(), "value".into()),
        ("RELEASH_PTY_ID".into(), "old".into()),
        ("TERM".into(), "dumb".into()),
        ("COLORTERM".into(), "none".into()),
        ("NO_COLOR".into(), "1".into()),
    ])
    .unwrap();
    let script = r#"printf '%s\n' "$CUSTOM" "$RELEASH_PTY_ID" "$TERM" "$COLORTERM" "${NO_COLOR+set}" > result"#;
    let process =
        TerminalProcessLaunch::new("/bin/sh", vec!["-c".into(), script.into()], environment)
            .unwrap();

    // When
    gateway
        .spawn_runtime(TerminalRuntimeSpawnRequest {
            runtime_generation: 42,
            owner: workspace_owner("/repo"),
            rows: 24,
            cols: 80,
            cwd: Some(data_dir.path().to_string_lossy().into_owned()),
            process: Some(process),
            initial_terminal_surface: None,
        })
        .unwrap();
    gateway.start_output_reader(42).unwrap();
    gateway.wait_runtime_output_drain(42).unwrap();

    // Then
    assert_eq!(
        std::fs::read_to_string(data_dir.path().join("result")).unwrap(),
        "value\n42\nxterm-256color\ntruecolor\n\n"
    );
}
