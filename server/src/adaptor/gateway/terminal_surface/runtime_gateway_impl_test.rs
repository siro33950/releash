use super::*;
use crate::adaptor::gateway::terminal_surface::test_helpers::*;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::terminal_surface::output::TerminalSurfaceOutputControl;
use crate::usecase::terminal_surface::test_helpers::workspace_owner;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex as StdMutex};

fn session_owner(path: &str, session_id: &str) -> TerminalSurfaceOwner {
    TerminalSurfaceOwner::session(WorkspaceIdentity::new(path), session_id).unwrap()
}

#[test]
fn test_出力順序区間_削除済み世代ではcallbackを実行しない() {
    // Given
    let gateway = TerminalSurfaceRuntimeGatewayFor::default();
    gateway.insert_surface(TerminalSurface::new(1, workspace_owner("/repo"), None));
    let mut visited = false;

    // When
    assert!(gateway.with_output_order(1, &mut || visited = true));
    assert!(visited);
    visited = false;
    gateway.remove_surface(1).unwrap();
    let entered = gateway.with_output_order(1, &mut || visited = true);

    // Then
    assert!(!visited);
    assert!(!entered);
}

struct BlockingFirstEventSink {
    first_started: Arc<(StdMutex<bool>, Condvar)>,
    release_first: Arc<(StdMutex<bool>, Condvar)>,
    sequences: StdMutex<Vec<u64>>,
}

#[derive(Default)]
struct RecordingEventSink {
    changes: StdMutex<Vec<(String, u64)>>,
    events: StdMutex<Vec<TerminalSurfaceOutputEvent>>,
}

#[derive(Default)]
struct SummarySink {
    removed: StdMutex<Vec<u64>>,
}

#[test]
fn test_ターミナル状態通知_削除時に世代を伝える() {
    // Given
    let sink = Arc::new(SummarySink::default());
    let gateway = TerminalSurfaceRuntimeGatewayFor::new_with_event_sink(
        Arc::new(|_| {}),
        std::path::PathBuf::new(),
        sink.clone(),
        false,
    );
    let workspace = TerminalSurface::new(1, workspace_owner("/repo"), None);
    let mut session = TerminalSurface::new(2, session_owner("/repo", "session"), None);
    session
        .record_output(session.runtime_generation, std::time::Instant::now())
        .unwrap();

    // When
    gateway.insert_surface(workspace.clone());
    gateway.insert_surface(session.clone());
    gateway.remove_surface(1).unwrap();
    gateway.remove_surface(2).unwrap();

    // Then
    assert_eq!(*sink.removed.lock().unwrap(), vec![1, 2]);
}

#[test]
fn test_ターミナル画面イベント_連番採番と配信を一つの順序操作にする() {
    let order = Arc::new(TerminalSurfaceEventOrder::default());
    let next_sequence = Arc::new(AtomicU64::new(0));
    let first_started = Arc::new((StdMutex::new(false), Condvar::new()));
    let release_first = Arc::new((StdMutex::new(false), Condvar::new()));
    let sink = Arc::new(BlockingFirstEventSink {
        first_started: Arc::clone(&first_started),
        release_first: Arc::clone(&release_first),
        sequences: StdMutex::new(Vec::new()),
    });

    let first = std::thread::spawn({
        let order = Arc::clone(&order);
        let next_sequence = Arc::clone(&next_sequence);
        let sink = Arc::clone(&sink);
        move || {
            order.advance_and_publish(Some(sink.as_ref()), || {
                let sequence = next_sequence.fetch_add(1, Ordering::SeqCst) + 1;
                Some((
                    sequence,
                    TerminalSurfaceOutputEvent::Output {
                        session_key: "surface".to_string(),
                        data: "first".into(),
                        sequence,
                    },
                ))
            })
        }
    });
    let (started, changed) = &*first_started;
    let _guard = changed
        .wait_while(started.lock().unwrap(), |started| !*started)
        .unwrap();
    let second = std::thread::spawn({
        let order = Arc::clone(&order);
        let next_sequence = Arc::clone(&next_sequence);
        let sink = Arc::clone(&sink);
        move || {
            order.advance_and_publish(Some(sink.as_ref()), || {
                let sequence = next_sequence.fetch_add(1, Ordering::SeqCst) + 1;
                Some((
                    sequence,
                    TerminalSurfaceOutputEvent::Resize {
                        session_key: "surface".to_string(),
                        cols: 120,
                        rows: 40,
                        sequence,
                    },
                ))
            })
        }
    });
    let (released, changed) = &*release_first;
    *released.lock().unwrap() = true;
    changed.notify_all();

    assert_eq!(first.join().unwrap(), Some(1));
    assert_eq!(second.join().unwrap(), Some(2));
    assert_eq!(*sink.sequences.lock().unwrap(), vec![1, 2]);
}

#[test]
fn test_ターミナル画面_実行環境_初期状態では画面を持たない() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    assert!(gateway.list_summaries().is_empty());
}

#[test]
fn test_ターミナル画面_一覧概要取得時に画面再現器の全画面再生を再構成しない() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key", Some("/repo"), None);
    gateway
        .runtimes
        .lock()
        .get(&1)
        .unwrap()
        .terminal_surface
        .lock()
        .apply("runtime-only-output");

    let surfaces = gateway.list_summaries();

    assert_eq!(surfaces.len(), 1);
    assert_eq!(surfaces[0].session_key, "key");
    assert!(!gateway
        .registry
        .lock()
        .get(1)
        .unwrap()
        .checkpoint
        .replay
        .contains("runtime-only-output"));
}

#[test]
fn test_ターミナル画面_取得または生成_既存画面の概要取得で全画面再生を再構成しない() {
    // Given
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let owner = session_owner("/repo", "agent");
    let session_key = owner.stable_key();
    insert_test_session(&gateway, 1, &session_key, Some("/repo"), None);
    {
        let mut registry = gateway.registry.lock();
        let mut surface = registry.remove(1).unwrap();
        surface.owner = owner.clone();
        registry.insert(surface);
    }
    gateway
        .runtimes
        .lock()
        .get(&1)
        .unwrap()
        .terminal_surface
        .lock()
        .apply("runtime-only-output");

    // When
    crate::usecase::terminal_surface::spawn_usecase::get_or_spawn(
        &crate::adaptor::gateway::telemetry::TelemetryGateway,
        &gateway,
        &crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::new(),
        24,
        80,
        Some("/repo".to_string()),
        owner,
        None,
    )
    .unwrap();
    // Then
    assert_eq!(gateway.snapshot_materialization_count(), 0);
    assert!(!gateway
        .registry
        .lock()
        .get(1)
        .unwrap()
        .checkpoint
        .replay
        .contains("runtime-only-output"));
}

#[test]
fn test_ターミナル画面入力_存在しないptyはエラーを返す() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let result = gateway.write("missing", "hello");
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not found"));
}

#[test]
fn test_ターミナル画面寸法変更_存在しないptyはエラーを返す() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let result = gateway.resize("missing", 24, 80);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not found"));
}

#[test]
fn test_ターミナル画面_寸法変更_零の寸法を無視する() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    assert!(gateway.resize("missing", 0, 80).is_ok());
    assert!(gateway.resize("missing", 24, 0).is_ok());
    assert!(gateway.resize("missing", 0, 0).is_ok());
}

#[test]
fn test_ターミナル画面出力_正しいutf8を保持する() {
    let mut pending = Vec::new();
    let result = process_pty_output(b"hello world", &mut pending);
    assert_eq!(result.as_deref(), Some("hello world"));
    assert!(pending.is_empty());
}

#[test]
fn test_ターミナル画面出力_空入力では出力しない() {
    let mut pending = Vec::new();
    assert!(process_pty_output(b"", &mut pending).is_none());
}

struct BlockingResizer {
    started: Arc<(StdMutex<bool>, Condvar)>,
    release: Arc<(StdMutex<bool>, Condvar)>,
}

impl NativePtyResizer for BlockingResizer {
    fn resize(
        &mut self,
        _rows: u16,
        _cols: u16,
    ) -> Result<(), crate::infrastructure::terminal::native_pty::NativePtyError> {
        let (started, changed) = &*self.started;
        *started.lock().unwrap() = true;
        changed.notify_all();
        let (released, changed) = &*self.release;
        let _guard = changed
            .wait_while(released.lock().unwrap(), |released| !*released)
            .unwrap();
        Ok(())
    }
}

#[test]
fn test_ターミナル画面入力_存在するptyへ書き込む() {
    // Given
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let (_, written) = insert_test_session_with_resizer(
        &gateway,
        1,
        "key",
        Some("/repo"),
        None,
        Box::new(MockResizer { rows: 24, cols: 80 }),
    );
    // When
    let result = gateway.write("key", "hello");
    // Then
    assert!(result.is_ok());
    written.assert_contents(b"hello");
}

#[test]
fn test_ターミナル画面入力_attachment_sequenceをpty書込順へ変換する() {
    // Given
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let (_, written) = insert_test_session_with_resizer(
        &gateway,
        1,
        "key",
        Some("/repo"),
        None,
        Box::new(MockResizer { rows: 24, cols: 80 }),
    );
    gateway.activate_input_attachment("key", "attachment-a");

    // When
    assert!(gateway
        .write_attached("key", "attachment-a", 1, "second")
        .is_ok());
    written.assert_contents(b"");
    assert!(gateway
        .write_attached("key", "attachment-a", 0, "first")
        .is_ok());

    // Then
    written.assert_contents(b"firstsecond");
}

#[test]
fn test_ターミナル画面入力_連続する入力不能は応答で失敗し購読へ通知しない() {
    let recorded = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGateway {
        event_sink: Some(recorded.clone()),
        input_ingress: Mutex::new(TerminalSurfaceInputIngressRegistry::with_pending_capacity(
            1,
        )),
        ..Default::default()
    };
    gateway.activate_input_attachment("key", "attachment-a");

    assert!(gateway
        .write_attached("key", "attachment-a", 2, "third")
        .is_ok());
    assert!(gateway
        .write_attached("key", "attachment-a", 3, "fourth")
        .is_err());
    assert!(gateway
        .write_attached("key", "attachment-a", 4, "fifth")
        .is_err());

    assert!(recorded.events.lock().unwrap().is_empty());
}

#[test]
fn test_ターミナル画面入力_失効attachmentのwrite失敗は応答だけで伝える() {
    let recorded = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGateway {
        event_sink: Some(recorded.clone()),
        ..Default::default()
    };
    gateway.activate_input_attachment("key", "attachment-b");

    let result = gateway.write_attached("key", "attachment-a", 0, "stale");

    assert!(matches!(
        result,
        Err(error) if error.message() == "Terminal input attachment is no longer active"
    ));
    assert!(recorded.events.lock().unwrap().is_empty());
}

#[test]
fn test_ターミナル画面入力_runtime書込失敗は応答だけで伝え未処理入力を保持する() {
    // Given
    let recorded = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGateway {
        event_sink: Some(recorded.clone()),
        ..Default::default()
    };
    gateway.activate_input_attachment("key", "attachment-a");

    // When
    let result = gateway.write_attached("key", "attachment-a", 0, "input");

    // Then
    assert!(result.is_err());
    assert!(recorded.events.lock().unwrap().is_empty());
    let pending = gateway
        .input_ingress
        .lock()
        .admit("key", "attachment-a", 1, "next".into())
        .unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|input| input.data.as_str())
            .collect::<Vec<_>>(),
        vec!["input", "next"]
    );
}

fn journal_output_context(
    journal_enabled: bool,
    flush_calls: Arc<std::sync::atomic::AtomicUsize>,
) -> (
    TerminalOutputReaderContext,
    Arc<Mutex<IncrementalCheckpointJournal>>,
) {
    let registry = Arc::new(Mutex::new(TerminalSurfaceRegistry::default()));
    registry
        .lock()
        .insert(TerminalSurface::new_with_session_key(
            1,
            "journal-key".to_string(),
            session_owner("/repo", "journal"),
            None,
        ));
    let journal = Arc::new(Mutex::new(IncrementalCheckpointJournal::new(
        NativeTerminalCheckpoint {
            replay: String::new(),
            sequence: 0,
            cols: 80,
            rows: 24,
        },
        true,
    )));
    let terminal_surface = Arc::new(Mutex::new(NativeTerminalEmulator::new(
        80,
        24,
        TERMINAL_SURFACE_SCROLLBACK_ROWS,
    )));
    let session_key = uuid::Uuid::new_v4().to_string();
    let scheduler = CheckpointScheduler {
        dirty: Arc::new(move |_| {
            flush_calls.fetch_add(1, Ordering::SeqCst);
        }),
        session_key: session_key.clone(),
        flush: Arc::new(|| Ok(())),
        background: Arc::new(BackgroundCheckpoint {
            store: TerminalCheckpointFileStore::new(
                std::env::temp_dir().as_path(),
                TERMINAL_SURFACE_SCROLLBACK_ROWS,
            ),
            session_key,
            registry: Arc::clone(&registry),
            runtime_generation: 1,
            terminal_surface: Arc::clone(&terminal_surface),
            journal: Arc::clone(&journal),
            io: Arc::new(Mutex::new(())),
        }),
    };
    let context = TerminalOutputReaderContext {
        native_pty: NativePtyRuntime::from_parts(
            Box::new(std::io::sink()),
            Box::new(MockKiller {
                killed: Default::default(),
            }),
            Box::new(MockResizer { rows: 24, cols: 80 }),
        ),
        program_statuses: Arc::new(Mutex::new(TerminalProgramStatuses::new(1.into()))),
        shell_observation: Default::default(),
        osc7: Default::default(),
        event_sink: None,
        event_order: Arc::new(TerminalSurfaceEventOrder::default()),
        registry,
        runtime_generation: 1,
        terminal_surface,
        checkpoint_scheduler: Some(scheduler),
        session_key: "journal-key".to_string(),
        output_drained: Arc::new((Mutex::new(false), parking_lot::Condvar::new())),
        checkpoint_journal: Some(Arc::clone(&journal)),
        journal_enabled,
        first_provider_byte_started_at: Instant::now(),
    };
    (context, journal)
}

#[test]
fn test_ターミナル出力journal_有効時はrecordとmark_dirtyを実行する() {
    // Given
    let flush_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (context, journal) = journal_output_context(true, Arc::clone(&flush_calls));

    // When
    publish_terminal_output(&context, "journal-data".to_string());

    let pending = journal.lock().take_pending();
    // Then
    assert!(matches!(
        pending.records.as_slice(),
        [NativeTerminalCheckpointRecord::Output { sequence: 1, data }]
            if data.as_ref() == "journal-data"
    ));
    assert!(flush_calls.load(Ordering::SeqCst) > 0);
}

#[test]
fn test_ターミナル出力journal_無効時はrecordとmark_dirtyを実行しない() {
    // Given
    let flush_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (context, journal) = journal_output_context(false, Arc::clone(&flush_calls));

    // When
    publish_terminal_output(&context, "journal-data".to_string());

    // Then
    assert!(journal.lock().take_pending().records.is_empty());
    assert_eq!(flush_calls.load(Ordering::SeqCst), 0);
    let registry = context.registry.lock();
    let surface = registry.find_by_session_key("journal-key").unwrap();
    assert_eq!(surface.latest_sequence, 1);
}

#[test]
fn test_ターミナル画面入力_provider_process終了後はwriterが残っていても拒否する() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key", Some("/repo"), None);
    assert!(gateway.registry.lock().mark_exited(1, Some(0)).is_some());

    let result = gateway.write("key", "must-not-be-accepted");

    assert!(matches!(
        result,
        Err(error) if error.message() == "Terminal Surface is not writable for owner key"
    ));
}

struct RecordingResizer(Arc<StdMutex<Vec<(u16, u16)>>>);
impl NativePtyResizer for RecordingResizer {
    fn resize(
        &mut self,
        rows: u16,
        cols: u16,
    ) -> Result<(), crate::infrastructure::terminal::native_pty::NativePtyError> {
        self.0.lock().unwrap().push((rows, cols));
        Ok(())
    }
}

#[test]
fn test_ターミナル画面_寸法変更_存在するptyと画面再現器を変更する() {
    // Given
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let sent = Arc::new(StdMutex::new(Vec::new()));
    insert_test_session_with_resizer(
        &gateway,
        1,
        "key",
        Some("/repo"),
        None,
        Box::new(RecordingResizer(sent.clone())),
    );
    // When
    let outcome = gateway.resize("key", 30, 100);
    // Then
    assert_eq!(outcome, Ok(TerminalResizeOutcome::Resized));
    assert_eq!(sent.lock().unwrap().as_slice(), [(30, 100)]);
    assert_eq!(
        gateway.runtimes.lock()[&1].terminal_surface.lock().size(),
        (100, 30)
    );
}

#[test]
fn test_ターミナル画面_寸法変更_同じ寸法ではptyへ送らず記録も配信もしない() {
    // Given: 画面再現器は 80x24 で始まる
    let sink = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGatewayFor {
        event_sink: Some(sink.clone()),
        ..Default::default()
    };
    let sent = Arc::new(StdMutex::new(Vec::new()));
    insert_test_session_with_resizer(
        &gateway,
        1,
        "key",
        Some("/repo"),
        None,
        Box::new(RecordingResizer(sent.clone())),
    );
    // When
    let outcome = gateway.resize("key", 24, 80);
    // Then
    assert_eq!(
        outcome,
        Ok(crate::domain::terminal_surface::gateway::TerminalResizeOutcome::Unchanged)
    );
    assert!(sent.lock().unwrap().is_empty());
    assert!(sink.events.lock().unwrap().is_empty());
    assert_eq!(
        gateway
            .find_summary_by_session_key("key")
            .unwrap()
            .latest_sequence,
        1
    );
}

#[test]
fn test_ターミナル画面_寸法変更_実pty変更中の出力適用を同じ画面内で直列化する() {
    // Given
    let gateway = Arc::new(TerminalSurfaceRuntimeGateway::default());
    let resize_started = Arc::new((StdMutex::new(false), Condvar::new()));
    let release_resize = Arc::new((StdMutex::new(false), Condvar::new()));
    insert_test_session_with_resizer(
        gateway.as_ref(),
        1,
        "key",
        Some("/repo"),
        None,
        Box::new(BlockingResizer {
            started: Arc::clone(&resize_started),
            release: Arc::clone(&release_resize),
        }),
    );
    let terminal_surface = Arc::clone(&gateway.runtimes.lock().get(&1).unwrap().terminal_surface);
    let event_order = Arc::clone(&gateway.runtimes.lock().get(&1).unwrap().event_order);
    let registry = Arc::clone(&gateway.registry);

    // When
    let resize = std::thread::spawn({
        let gateway = Arc::clone(&gateway);
        move || gateway.resize("key", 30, 100)
    });
    let (started, changed) = &*resize_started;
    let _guard = changed
        .wait_while(started.lock().unwrap(), |started| !*started)
        .unwrap();

    let serialized = event_order.serialization.try_lock().is_none();
    let output = std::thread::spawn(move || {
        event_order.advance_and_publish(None, || {
            let mut surface = terminal_surface.lock();
            // Then
            assert_eq!(surface.size(), (100, 30));
            surface.apply("output-after-resize");
            let sequence = registry.lock().record_output(1, Instant::now())?;
            Some((
                sequence,
                TerminalSurfaceOutputEvent::Output {
                    session_key: "key".to_string(),
                    data: "output-after-resize".into(),
                    sequence,
                },
            ))
        });
    });
    let (released, changed) = &*release_resize;
    *released.lock().unwrap() = true;
    changed.notify_all();

    resize.join().unwrap().unwrap();
    output.join().unwrap();
    assert!(
        serialized,
        "output must not be applied between native PTY resize and emulator resize"
    );
}

#[test]
fn test_ターミナル画面参照_登録簿の概要を返す() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key", Some("/repo"), Some("dev"));
    let found = gateway.find_summary_by_session_key("key").unwrap();
    assert_eq!(found.runtime_generation.value(), 1);
    assert_eq!(found.label.as_deref(), Some("dev"));
    assert_eq!(found.latest_sequence, 1);
}

#[test]
fn test_ターミナル画面終了_登録簿と実行環境を削除する() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let killed = insert_test_session(&gateway, 1, "key", Some("/repo"), None);

    crate::usecase::terminal_surface::lifecycle_usecase::kill_runtime_generation(&gateway, 1)
        .unwrap();

    assert!(killed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(gateway.snapshot(1).is_none());
    assert!(gateway.runtimes.lock().get(&1).is_none());
}

#[test]
fn test_ターミナル画面一括終了_登録簿が選んだ作業木だけを終了する() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key-1", Some("/repo"), Some("dev"));
    insert_test_session(&gateway, 2, "key-2", Some("/repo"), Some("test"));
    insert_test_session(&gateway, 3, "key-3", Some("/other"), None);

    let mut killed =
        crate::usecase::terminal_surface::lifecycle_usecase::kill_by_worktree(&gateway, "/repo");
    killed.sort_unstable();

    assert_eq!(killed, vec![1, 2]);
    assert!(gateway.snapshot(1).is_none());
    assert!(gateway.snapshot(2).is_none());
    assert!(gateway.snapshot(3).is_some());
}

#[test]
fn test_ターミナル画面終了_画面削除後の終了通知を拒否する() {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key-1", Some("/repo"), None);
    gateway.remove_surface(1);

    assert!(gateway.registry.lock().mark_exited(1, Some(0)).is_none());
}

struct FlowControlledSink {
    hub: Arc<crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub>,
    waiting: mpsc::Sender<std::thread::ThreadId>,
    events: mpsc::Sender<TerminalSurfaceOutputEvent>,
}

struct ObservedReader {
    read: mpsc::Sender<()>,
    data: std::io::Cursor<Vec<u8>>,
}

impl std::io::Read for ObservedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.read.send(()).unwrap();
        self.data.read(buf)
    }
}

#[test]
fn test_流量停止_実出力readerとprocessorが履歴の低水位まで停止し再開する() {
    use crate::usecase::terminal_surface::output::TerminalSurfaceOutputControl;
    // Given
    let hub = Arc::new(
        crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::with_flags(8, true),
    );
    let (waiting, waits) = mpsc::channel();
    let (events, received) = mpsc::channel();
    let sink = Arc::new(FlowControlledSink {
        hub: hub.clone(),
        waiting,
        events,
    });
    let (mut context, _) = journal_output_context(false, Arc::new(Default::default()));
    context.event_sink = Some(sink);
    let drained = context.output_drained.clone();
    let (read, reads) = mpsc::channel();
    let output = NativePtyOutput::from_parts(
        Box::new(ObservedReader {
            read,
            data: std::io::Cursor::new(b"resumed".to_vec()),
        }),
        Box::new(MockKiller {
            killed: Arc::new(Default::default()),
        }),
    );
    hub.subscribe_output("journal-key", "client", 100_001);
    // When
    spawn_output_reader(output, context);
    let first = waits.recv();
    let second = waits.recv();
    hub.wait_for_output_workers("journal-key", 2);
    let read_while_paused = reads.try_recv();
    let output_while_paused = received.try_recv();
    hub.processed_output("journal-key", "client", 95_001);
    hub.wait_for_output_workers("journal-key", 2);
    let read_at_low_watermark = reads.try_recv();
    hub.processed_output("journal-key", "client", 1);
    // Then
    reads.recv().expect("reads disconnected");
    let output = received.recv().expect("received disconnected");
    let exit = received.recv().expect("received disconnected");
    let (done, changed) = &*drained;
    let mut done = done.lock();
    changed.wait_while(&mut done, |done| !*done);
    assert!(*done, "expected output drain, last drained={}", *done);
    assert_ne!(
        first.expect("first output worker pauses"),
        second.expect("second output worker pauses")
    );
    assert!(matches!(read_while_paused, Err(mpsc::TryRecvError::Empty)));
    assert!(matches!(
        output_while_paused,
        Err(mpsc::TryRecvError::Empty)
    ));
    assert!(matches!(
        read_at_low_watermark,
        Err(mpsc::TryRecvError::Empty)
    ));
    assert!(
        matches!(output, TerminalSurfaceOutputEvent::Output { data, .. } if data.as_ref() == "resumed")
    );
    assert!(matches!(
        exit,
        TerminalSurfaceOutputEvent::Exit {
            exit_code: Some(0),
            ..
        }
    ));
}

#[test]
fn test_流量停止_実processorの出力で高水位を超えると後続出力を低水位まで止める() {
    use crate::usecase::terminal_surface::output::TerminalSurfaceOutputControl;
    // Given
    let hub = Arc::new(
        crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::with_flags(8, true),
    );
    let (waiting, waits) = mpsc::channel();
    let (events, received) = mpsc::channel();
    let sink = Arc::new(FlowControlledSink {
        hub: hub.clone(),
        waiting,
        events,
    });
    let (mut context, _) = journal_output_context(false, Arc::new(Default::default()));
    context.event_sink = Some(sink);
    hub.subscribe_output("journal-key", "client", 0);
    let (send, commands) = mpsc::sync_channel(4);
    let worker = std::thread::spawn(move || run_output_processor(commands, &context));
    // When
    waits.recv().expect("waits disconnected");
    let units = 7 * crate::infrastructure::terminal::output_batcher::OUTPUT_BATCH_MAX_CODE_UNITS;
    send.send(TerminalOutputCommand::Data {
        data: "x".repeat(units),
    })
    .unwrap();
    let mut published = 0;
    while published < units {
        let TerminalSurfaceOutputEvent::Output { data, .. } =
            received.recv().expect("received disconnected")
        else {
            panic!("output");
        };
        published += data.len();
    }
    let stopped = waits.recv();
    send.send(TerminalOutputCommand::Data {
        data: "next".into(),
    })
    .unwrap();
    send.send(TerminalOutputCommand::Exit(Some(0))).unwrap();
    hub.wait_for_output_workers("journal-key", 1);
    let premature = received.try_recv();
    hub.processed_output("journal-key", "client", units - 4_999);
    let resumed = received.recv();
    worker.join().expect("join output processor after exit");
    // Then
    stopped.expect("processor pauses at high watermark");
    assert!(matches!(premature, Err(mpsc::TryRecvError::Empty)));
    assert!(
        matches!(resumed.expect("processor resumes after draining output"), TerminalSurfaceOutputEvent::Output { data, .. } if data.as_ref() == "next")
    );
    assert!(matches!(
        received.recv().expect("received disconnected"),
        TerminalSurfaceOutputEvent::Exit {
            exit_code: Some(0),
            ..
        }
    ));
}

#[test]
fn test_ターミナル削除_画面削除後のruntime削除の有無によらず入力attachmentを解放する() {
    for remove_runtime_after_surface in [false, true] {
        // Given
        let gateway = TerminalSurfaceRuntimeGateway::default();
        insert_test_session(&gateway, 1, "key", Some("/repo"), None);
        gateway.activate_input_attachment("key", "input");
        gateway
            .write_attached("key", "input", 1, "pending")
            .unwrap();
        gateway.activate_input_attachment("other", "other-input");

        // When
        assert!(gateway.remove_surface(1).is_some());
        if remove_runtime_after_surface {
            gateway.remove_runtime(1);
        }

        // Then
        let mut ingress = gateway.input_ingress.lock();
        assert_eq!(
            ingress.admit("key", "input", 0, "stale".into()),
            Err(TerminalSurfaceInputIngressError::StaleAttachment)
        );
        assert!(ingress
            .admit("other", "other-input", 0, "active".into())
            .is_ok());
    }
}

#[tokio::test]
async fn test_ターミナル再作成_継続購読へ終了とsnapshotを届け入力連番と処理済み通知を保つ() {
    assert_terminal_recreation(false).await;
}

#[tokio::test]
async fn test_ターミナル再作成_送り待ちが空でも購読と入力と処理済み通知を保つ() {
    assert_terminal_recreation(true).await;
}

async fn assert_terminal_recreation(drain_exit: bool) {
    // Given
    use crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub;
    use crate::test_support::state_subscription::{Event, StateSubscriptionEvent};
    use crate::usecase::state_subscription::StateSubscriptionUsecase;
    use crate::usecase::state_subscription::SubscriptionTarget;
    use crate::usecase::terminal_surface::application::TerminalSurfaceApplication;
    use futures_util::StreamExt;
    let hub = Arc::new(TerminalSurfaceEventHub::with_flags(256, true));
    let gateway = Arc::new(TerminalSurfaceRuntimeGatewayFor::new_with_event_sink(
        Arc::new(|_| {}),
        std::path::PathBuf::new(),
        hub.clone(),
        false,
    ));
    let owner = workspace_owner("/repo");
    let key = owner.stable_key();
    let target = SubscriptionTarget::Terminal(owner.clone()).to_string();
    let (_, old_written) = insert_test_session_with_resizer(
        &gateway,
        1,
        &key,
        Some("/repo"),
        None,
        Box::new(MockResizer { rows: 24, cols: 80 }),
    );
    gateway.insert_surface(TerminalSurface::new(1, owner.clone(), None));
    hub.initialize(crate::test_support::state_subscription::registration(
        &key, "/repo", None, 1, 0,
    ))
    .unwrap();
    let terminal = Arc::new(TerminalSurfaceApplication::new(
        std::sync::Arc::new(crate::adaptor::gateway::telemetry::TelemetryGateway),
        gateway.clone(),
        Arc::new(crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender())),
        hub.clone(),
        crate::test_support::terminal_config(""),
    ));
    let subscriptions = StateSubscriptionUsecase::new(
        vec![],
        crate::test_support::state_subscription::read_driver(),
    );
    let subscriptions = subscriptions.with_terminal(terminal.clone());
    let stream = subscriptions.open("client".into()).unwrap();
    tokio::pin!(stream);
    stream.next().await;
    subscriptions
        .deps()
        .start_subscription(
            "client",
            &crate::usecase::state_subscription::SubscriptionTarget::parse(&target).unwrap(),
            "input",
        )
        .await
        .unwrap();
    stream.next().await;
    stream.next().await;
    terminal.write_attached(&owner, "input", 0, "old").unwrap();
    old_written.assert_contents(b"old");
    // When
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: key.clone(),
        runtime_generation: 1,
        exit_code: Some(7),
        sequence: 0,
    });
    if drain_exit {
        let next = stream.next().await;
        assert!(
            matches!(next, Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, value))) if matches!(crate::test_support::state_subscription::terminal_item(&value), crate::adaptor::presenter::client::terminal_event::Item::Exit(exit) if exit.exit_code == Some(7)))
        );
    }
    gateway.remove_surface(1).unwrap();
    gateway.remove_runtime(1);
    let (_, new_written) = insert_test_session_with_resizer(
        &gateway,
        2,
        &key,
        Some("/repo"),
        None,
        Box::new(MockResizer { rows: 24, cols: 80 }),
    );
    gateway.insert_surface(TerminalSurface::new(2, owner.clone(), None));
    hub.initialize(crate::test_support::state_subscription::registration(
        &key, "/repo", None, 2, 0,
    ))
    .unwrap();
    // Then
    if !drain_exit {
        let next = stream.next().await;
        assert!(
            matches!(next, Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, value))) if matches!(crate::test_support::state_subscription::terminal_item(&value), crate::adaptor::presenter::client::terminal_event::Item::Exit(exit) if exit.exit_code == Some(7)))
        );
    }
    let next = stream.next().await;
    assert!(
        matches!(next, Some(StateSubscriptionEvent::Item(_, Event::Snapshot(version, value))) if version.epoch.ends_with(":2") && matches!(crate::test_support::state_subscription::terminal_item(&value), crate::adaptor::presenter::client::terminal_event::Item::Snapshot(_)))
    );
    terminal.write_attached(&owner, "input", 1, "new").unwrap();
    new_written.assert_contents(b"new");
    hub.publish(TerminalSurfaceOutputEvent::Output {
        session_key: key.clone(),
        sequence: 1,
        data: "x".repeat(100_001).into(),
    });
    assert!(matches!(
        stream.next().await,
        Some(StateSubscriptionEvent::Item(_, Event::Bookmark(_)))
    ));
    let next = stream.next().await;
    assert!(
        matches!(next, Some(StateSubscriptionEvent::Item(_, Event::Change(_, _, value))) if matches!(crate::test_support::state_subscription::terminal_item(&value), crate::adaptor::presenter::client::terminal_event::Item::Output(output) if output.sequence == 1 && output.data.len() == 100_001))
    );
    let waiting_hub = hub.clone();
    let waiting_key = key.clone();
    let waiter = tokio::task::spawn_blocking(move || waiting_hub.wait_output(&waiting_key));
    hub.wait_for_output_workers(&key, 1);
    for _ in 0..20 {
        crate::test_support::state_subscription::terminal_processed(
            &subscriptions,
            "client",
            &target,
            5000,
        )
        .unwrap();
    }
    waiter.await.unwrap();
    subscriptions
        .terminal
        .stop_delivery(
            "client",
            &crate::usecase::state_subscription::SubscriptionTarget::parse(&target).unwrap(),
            "input",
            &subscriptions
                .usecase
                .test_presenter()
                .unwrap()
                .delivery("input")
                .unwrap()
                .2,
        )
        .unwrap();
    assert!(terminal
        .write_attached(&owner, "input", 2, "stale")
        .is_err());
    assert!(crate::test_support::state_subscription::terminal_processed(
        &subscriptions,
        "client",
        &target,
        5000
    )
    .is_err());
}

struct FailingResizer(std::io::ErrorKind);

impl NativePtyResizer for FailingResizer {
    fn resize(
        &mut self,
        _: u16,
        _: u16,
    ) -> Result<(), crate::infrastructure::terminal::native_pty::NativePtyError> {
        Err(
            crate::infrastructure::terminal::native_pty::NativePtyError {
                kind: self.0,
                message: "resize source failure".into(),
            },
        )
    }
}

#[derive(Debug)]
struct FailingKiller(std::io::ErrorKind);

#[test]
fn test_pty外部失敗_resizeで性質と元のメッセージを保持する() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    // Given
    for (kind, nature) in [
        (
            std::io::ErrorKind::WouldBlock,
            TechnicalFailureNature::Transient,
        ),
        (
            std::io::ErrorKind::TimedOut,
            TechnicalFailureNature::TimedOut,
        ),
        (
            std::io::ErrorKind::PermissionDenied,
            TechnicalFailureNature::Other,
        ),
    ] {
        let gateway = TerminalSurfaceRuntimeGatewayFor::default();
        insert_test_session_with_resizer(
            &gateway,
            1,
            "key",
            Some("/repo"),
            None,
            Box::new(FailingResizer(kind)),
        );
        // When
        let error = gateway.resize("key", 30, 100).unwrap_err();
        // Then
        assert_eq!(
            error,
            TerminalSurfaceGatewayError::Technical(TechnicalFailure {
                nature,
                message: "resize source failure".into(),
            })
        );
    }
}

#[test]
fn test_pty外部失敗_killで性質と元のメッセージを保持する() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    // Given
    for (kind, nature) in [
        (
            std::io::ErrorKind::WouldBlock,
            TechnicalFailureNature::Transient,
        ),
        (
            std::io::ErrorKind::TimedOut,
            TechnicalFailureNature::TimedOut,
        ),
        (
            std::io::ErrorKind::PermissionDenied,
            TechnicalFailureNature::Other,
        ),
    ] {
        let gateway = TerminalSurfaceRuntimeGatewayFor::default();
        insert_test_session(&gateway, 1, "key", Some("/repo"), None);
        gateway.runtimes.lock().get_mut(&1).unwrap().native_pty = NativePtyRuntime::from_parts(
            Box::new(std::io::sink()),
            Box::new(FailingKiller(kind)),
            Box::new(MockResizer { rows: 24, cols: 80 }),
        );
        // When
        let error = gateway.request_runtime_stop(1).unwrap_err();
        // Then
        assert_eq!(
            error,
            TerminalSurfaceGatewayError::Technical(TechnicalFailure {
                nature,
                message: "Failed to kill PTY: kill source failure".into(),
            })
        );
    }
}

#[test]
fn test_checkpoint保存_技術的な失敗の性質とメッセージを保持する() {
    use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
    // Given / When / Then
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let failure = TechnicalFailure {
            nature,
            message: "source failure".into(),
        };
        assert_eq!(
            checkpoint_work_failure(failure.clone().into()),
            TerminalSurfaceGatewayError::Technical(failure)
        );
    }
}

impl TerminalSurfaceEventSink for RecordingEventSink {
    fn program_status_changed(&self, key: &str, generation: u64) {
        self.changes
            .lock()
            .unwrap()
            .push((key.to_owned(), generation));
    }
    fn publish(&self, event: TerminalSurfaceOutputEvent) {
        self.events.lock().unwrap().push(event);
    }
}

impl TerminalSurfaceEventSink for SummarySink {
    fn program_status_changed(&self, _: &str, _: u64) {}
    fn remove(&self, runtime_generation: u64) -> bool {
        self.removed.lock().unwrap().push(runtime_generation);
        false
    }

    fn publish(&self, _: TerminalSurfaceOutputEvent) {}
}

impl TerminalSurfaceEventSink for BlockingFirstEventSink {
    fn program_status_changed(&self, _: &str, _: u64) {}
    fn publish(&self, event: TerminalSurfaceOutputEvent) {
        let sequence = match event {
            TerminalSurfaceOutputEvent::Status { sequence, .. }
            | TerminalSurfaceOutputEvent::Output { sequence, .. }
            | TerminalSurfaceOutputEvent::Resize { sequence, .. }
            | TerminalSurfaceOutputEvent::Exit { sequence, .. } => sequence,
        };
        if sequence == 1 {
            let (started, changed) = &*self.first_started;
            *started.lock().unwrap() = true;
            changed.notify_all();
            let (released, changed) = &*self.release_first;
            let _guard = changed
                .wait_while(released.lock().unwrap(), |released| !*released)
                .unwrap();
        }
        self.sequences.lock().unwrap().push(sequence);
    }
}

impl TerminalSurfaceEventSink for FlowControlledSink {
    fn program_status_changed(&self, _: &str, _: u64) {}
    fn wait_output(&self, session_key: &str) {
        self.waiting.send(std::thread::current().id()).unwrap();
        self.hub.wait_output(session_key);
    }

    fn publish(&self, event: TerminalSurfaceOutputEvent) {
        self.hub.publish(event.clone());
        self.events.send(event).unwrap();
    }
}

impl portable_pty::ChildKiller for FailingKiller {
    fn kill(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::new(self.0, "kill source failure"))
    }
    fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
        Box::new(Self(self.0))
    }
}

#[test]
fn test_出力drain待ち_ptyが閉じないときは上限で戻る() {
    // Given
    let output_drained = Arc::new((Mutex::new(false), parking_lot::Condvar::new()));
    let mut requested = None;
    // When
    let drained =
        wait_for_output_drain_with(&output_drained, |_, _, timeout| requested = Some(timeout));
    // Then
    assert!(!drained);
    assert_eq!(requested, Some(OUTPUT_DRAIN_TIMEOUT));
}

fn observe_test_shell(gateway: &TerminalSurfaceRuntimeGatewayFor, cwd: &str) {
    let (state, order) = {
        let runtimes = gateway.runtimes.lock();
        let runtime = &runtimes[&1];
        (
            runtime.shell_observation.clone(),
            runtime.event_order.clone(),
        )
    };
    publish_shell_observation(
        crate::infrastructure::terminal::native_pty::NativeShellObservation {
            osc7_cwd: Some(cwd.into()),
            osc7_updated: true,
            process_cwd: "/process".into(),
            shell_group: 10,
            foreground_group: 11,
            initial_program: "zsh".into(),
            current_program: "zsh".into(),
            child_groups: vec![],
        },
        &state,
        &gateway.registry,
        &order,
        gateway.event_sink.as_deref(),
        1,
    );
}

fn shell_gateway() -> (TerminalSurfaceRuntimeGatewayFor, Arc<RecordingEventSink>) {
    let sink = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGatewayFor::new_with_event_sink(
        Arc::new(|_| {}),
        std::path::PathBuf::new(),
        sink.clone(),
        false,
    );
    insert_test_session(&gateway, 1, "shell", Some("/repo"), None);
    (gateway, sink)
}

#[test]
fn test_shell観測_生値をdomain状態へ変換して配信する() {
    // Given
    let (gateway, sink) = shell_gateway();
    // When
    observe_test_shell(&gateway, "/osc7");
    // Then
    assert!(
        matches!(sink.events.lock().unwrap().as_slice(), [TerminalSurfaceOutputEvent::Status { session_key, state, sequence: 1 }] if session_key == "shell" && state.cwd.as_deref() == Some("/osc7") && state.has_foreground_process)
    );
}

#[test]
fn test_shell観測_同じ状態は再配信しない() {
    // Given
    let (gateway, sink) = shell_gateway();
    observe_test_shell(&gateway, "/osc7");
    // When
    observe_test_shell(&gateway, "/osc7");
    // Then
    assert_eq!(sink.events.lock().unwrap().len(), 1);
}

#[test]
fn test_shell観測_終了済みterminalには配信しない() {
    // Given
    let (gateway, sink) = shell_gateway();
    gateway.registry.lock().mark_exited(1, Some(0)).unwrap();
    gateway.runtimes.lock()[&1]
        .shell_observation
        .lock()
        .mark_exited();
    // When
    observe_test_shell(&gateway, "/osc7");
    // Then
    assert!(sink.events.lock().unwrap().is_empty());
    assert_eq!(
        gateway.shell_state(1),
        Some(crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false
        })
    );
}

#[test]
fn test_shell状態の読み取り_観測せず最後の状態を返す() {
    // Given
    let (gateway, _) = shell_gateway();
    assert_eq!(gateway.shell_state(1), None);
    observe_test_shell(&gateway, "/first");
    observe_test_shell(&gateway, "/last");
    // When / Then
    assert_eq!(
        gateway.shell_state(1),
        Some(crate::domain::terminal_surface::TerminalShellState {
            cwd: Some("/last".into()),
            has_foreground_process: true
        })
    );
    assert_eq!(gateway.shell_state(99), None);
}

#[test]
fn test_shell終了_前面処理ありの観測を更新し終了後の観測は反映しない() {
    // Given
    let (gateway, sink) = shell_gateway();
    observe_test_shell(&gateway, "/last");
    assert!(gateway.shell_state(1).unwrap().has_foreground_process);
    let context = output_context(&gateway);
    // When
    publish_terminal_exit(&context, Some(0));
    observe_test_shell(&gateway, "/ignored");
    // Then
    assert!(gateway.snapshot(1).unwrap().process_state.is_exited());
    assert_eq!(
        gateway.shell_state(1),
        Some(crate::domain::terminal_surface::TerminalShellState {
            cwd: Some("/last".into()),
            has_foreground_process: false,
        })
    );
    assert!(matches!(
        sink.events.lock().unwrap().as_slice(),
        [
            TerminalSurfaceOutputEvent::Status { .. },
            TerminalSurfaceOutputEvent::Exit {
                exit_code: Some(0),
                state,
                ..
            }
        ] if state.cwd.as_deref() == Some("/last") && !state.has_foreground_process
    ));
}

fn output_context(gateway: &TerminalSurfaceRuntimeGatewayFor) -> TerminalOutputReaderContext {
    let runtimes = gateway.runtimes.lock();
    let runtime = &runtimes[&1];
    TerminalOutputReaderContext {
        native_pty: runtime.native_pty.clone(),
        event_sink: gateway.event_sink.clone(),
        event_order: runtime.event_order.clone(),
        registry: gateway.registry.clone(),
        runtime_generation: 1,
        terminal_surface: runtime.terminal_surface.clone(),
        checkpoint_scheduler: None,
        session_key: runtime.session_key.clone(),
        output_drained: runtime.output_drained.clone(),
        checkpoint_journal: None,
        journal_enabled: false,
        first_provider_byte_started_at: Instant::now(),
        osc7: runtime.native_pty.osc7.clone(),
        program_statuses: runtime.program_statuses.clone(),
        shell_observation: runtime.shell_observation.clone(),
    }
}

struct PasteWriter {
    written: mpsc::Sender<Vec<u8>>,
    release: Option<mpsc::Receiver<()>>,
}

impl std::io::Write for PasteWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.written.send(data.to_vec()).unwrap();
        if let Some(release) = self.release.take() {
            release.recv().expect("release disconnected");
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn paste_session(
    release: Option<mpsc::Receiver<()>>,
) -> (
    TerminalSurfaceRuntimeGateway,
    TerminalOutputReaderContext,
    mpsc::Receiver<Vec<u8>>,
) {
    let gateway = TerminalSurfaceRuntimeGateway::default();
    let killed = insert_test_session(&gateway, 1, "key", None, None);
    let (written, input) = mpsc::channel();
    gateway.runtimes.lock().get_mut(&1).unwrap().native_pty = NativePtyRuntime::from_parts(
        Box::new(PasteWriter { written, release }),
        Box::new(MockKiller { killed }),
        Box::new(MockResizer { rows: 24, cols: 80 }),
    );
    let context = output_context(&gateway);
    (gateway, context, input)
}

fn receive_output(
    context: &TerminalOutputReaderContext,
    modes: &mut TerminalInputModes,
    data: String,
) {
    if let Some(accepting) = modes.apply(&data) {
        apply_paste_acceptance(context, accepting);
    }
    publish_terminal_output(context, data);
}

#[test]
fn test_貼り付け_復元したモードを使わず現行の受付通知後に順番に確定する() {
    // Given
    let (gateway, context, input) = paste_session(None);
    let mut modes = TerminalInputModes::default();
    *context.terminal_surface.lock() = NativeTerminalEmulator::restore(
        &NativeTerminalCheckpoint {
            replay: "\x1b[?2004h".into(),
            sequence: 0,
            cols: 80,
            rows: 24,
        },
        TERMINAL_SURFACE_SCROLLBACK_ROWS,
    );
    receive_output(&context, &mut modes, "startup\x1b[?20".into());
    gateway.submit_paste("key", "a\nb").unwrap();
    gateway.submit_paste("key", "c").unwrap();
    gateway.write("key", "before").unwrap();

    // When
    receive_output(&context, &mut modes, "04h".into());
    gateway.write("key", "after-split").unwrap();
    receive_output(&context, &mut modes, "\x1b[?2004l".into());
    gateway.submit_paste("key", "d").unwrap();
    gateway.write("key", "paused").unwrap();
    receive_output(&context, &mut modes, "\x1b[?2004h\x1b[?2004h".into());
    gateway.submit_paste("key", "e").unwrap();
    receive_output(&context, &mut modes, "\x1b[?2004l".into());
    gateway.submit_paste("key", "discard").unwrap();
    publish_terminal_exit(&context, Some(0));
    let after = gateway.write("key", "after");
    let late = gateway.submit_paste("key", "late");
    drop(context);
    drop(gateway);
    let writes = input.into_iter().flatten().collect::<Vec<_>>();

    // Then
    assert_eq!(
        writes,
        concat!(
            "before",
            "\x1b[200~a\nb\x1b[201~\r",
            "\x1b[200~c\x1b[201~\r",
            "after-splitpaused",
            "\x1b[200~d\x1b[201~\r",
            "\x1b[200~e\x1b[201~\r",
        )
        .as_bytes()
    );
    assert!(after.is_err());
    assert!(matches!(
        late,
        Err(TerminalSurfaceGatewayError::InvalidOperation(_))
    ));
}

#[test]
fn test_貼り付け_預かりの上限超過を入力不能として返す() {
    // Given
    let gateway = TerminalSurfaceRuntimeGateway::default();
    insert_test_session(&gateway, 1, "key", None, None);
    gateway.submit_paste("key", "first").unwrap();

    // When
    let result = gateway.submit_paste("key", &"x".repeat(1024 * 1024));

    // Then
    assert!(matches!(
        result,
        Err(TerminalSurfaceGatewayError::InputUnavailable(
            TerminalSurfaceInputUnavailableCause::HeldPasteCapacityExceeded
        ))
    ));
}

fn fill_input_queue(context: &TerminalOutputReaderContext, input: &mpsc::Receiver<Vec<u8>>) {
    context.native_pty.write(b"start").unwrap();
    assert_eq!(input.recv().expect("input disconnected"), b"start");
    loop {
        if let Err(error) = context.native_pty.write(b"x") {
            assert_eq!(error.kind, std::io::ErrorKind::WouldBlock);
            break;
        }
    }
}

#[test]
fn test_貼り付け_入力キュー満杯で書けなかった保留分を再送しない() {
    // Given
    crate::test_support::install_capturing_logger();
    let failed_writes = || {
        crate::test_support::captured_error_messages()
            .iter()
            .filter(|message| {
                message.starts_with("failed to write held paste to PTY 1:")
                    && message.contains("PTY input queue is full")
            })
            .count()
    };
    let before = failed_writes();
    let (release, wait) = mpsc::channel();
    let (gateway, context, input) = paste_session(Some(wait));
    let mut modes = TerminalInputModes::default();
    gateway.submit_paste("key", "discard").unwrap();
    fill_input_queue(&context, &input);

    // When
    receive_output(&context, &mut modes, "\x1b[?2004h".into());
    let first = failed_writes();
    release.send(()).unwrap();
    let queued = input.recv().expect("input disconnected");
    receive_output(&context, &mut modes, "\x1b[?2004l".into());
    gateway.submit_paste("key", "next").unwrap();
    receive_output(&context, &mut modes, "\x1b[?2004h".into());
    drop(context);
    drop(gateway);
    let writes = input.into_iter().flatten().collect::<Vec<_>>();

    // Then
    assert_eq!(first, before + 1);
    assert_eq!(failed_writes(), first);
    assert!(!queued.is_empty());
    assert!(queued.iter().all(|byte| *byte == b'x'));
    assert_eq!(writes, b"\x1b[200~next\x1b[201~\r");
}

#[test]
fn test_貼り付け_即時書き込みの失敗を返し次の受付で再送しない() {
    // Given
    let (release, wait) = mpsc::channel();
    let (gateway, context, input) = paste_session(Some(wait));
    let mut modes = TerminalInputModes::default();
    receive_output(&context, &mut modes, "\x1b[?2004h".into());
    fill_input_queue(&context, &input);

    // When
    let result = gateway.submit_paste("key", "discard");
    release.send(()).unwrap();
    let queued = input.recv().expect("input disconnected");
    receive_output(&context, &mut modes, "\x1b[?2004l".into());
    receive_output(&context, &mut modes, "\x1b[?2004h".into());
    drop(context);
    drop(gateway);
    let writes = input.into_iter().flatten().collect::<Vec<_>>();

    // Then
    assert!(matches!(
        result,
        Err(TerminalSurfaceGatewayError::Technical(_))
    ));
    assert!(queued.iter().all(|byte| *byte == b'x'));
    assert!(writes.is_empty());
}

struct ControlledPtyReader {
    ready: mpsc::Sender<()>,
    chunks: mpsc::Receiver<&'static [u8]>,
}

impl std::io::Read for ControlledPtyReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.ready.send(()).unwrap();
        match self.chunks.recv() {
            Ok(mut chunk) => chunk.read(buf),
            Err(_) => Ok(0),
        }
    }
}

fn start_controlled_reader(
    context: TerminalOutputReaderContext,
) -> (mpsc::Sender<&'static [u8]>, mpsc::Receiver<()>) {
    let (ready, reads) = mpsc::channel();
    let (send, chunks) = mpsc::channel();
    let output = NativePtyOutput::from_parts(
        Box::new(ControlledPtyReader { ready, chunks }),
        Box::new(MockKiller {
            killed: Default::default(),
        }),
    );
    spawn_output_reader(output, context);
    reads.recv().expect("reads disconnected");
    (send, reads)
}

#[test]
fn test_端末出力_集約が使用中でも通常出力を読み進め受付の反映前に作業場所を取り込む() {
    // Given
    let (gateway, context, _input) = paste_session(None);
    let osc7 = context.osc7.clone();
    let (send, reads) = start_controlled_reader(context);
    let registry = gateway.registry.lock();

    // When
    send.send(b"startup").unwrap();
    reads.recv().expect("reads disconnected");
    send.send(b"\x1b]7;file:///work\x07\x1b[?2004h").unwrap();
    let observed = loop {
        let mut state = osc7.lock();
        if state.cwd.is_some() {
            break state.observation();
        }
        drop(state);
        std::thread::yield_now();
    };
    drop(registry);
    reads.recv().expect("reads disconnected");

    // Then
    assert_eq!(observed, (Some("/work".into()), true));
}

#[test]
fn test_貼り付け_受付停止を読んだ後は出力の公開前でも次の受付まで預かる() {
    // Given
    let (gateway, mut context, input) = paste_session(None);
    let terminal = context.terminal_surface.clone();
    let (waiting, _waits) = mpsc::channel();
    let (events, published) = mpsc::channel();
    context.event_sink = Some(Arc::new(FlowControlledSink {
        hub: Arc::new(
            crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub::with_flags(
                8, true,
            ),
        ),
        waiting,
        events,
    }));
    let (send, reads) = start_controlled_reader(context);
    let emit = |data: &'static [u8]| {
        send.send(data).unwrap();
        // 次の read に入った時点で、直前の出力を公開キューへ送り終えている。
        reads.recv().expect("reads disconnected");
    };
    emit(b"\x1b[?2004h");
    published.recv().expect("published disconnected");
    gateway.submit_paste("key", "active").unwrap();
    gateway.write("key", "running").unwrap();

    // When
    let checkpoint = terminal.lock();
    emit(b"\x1b[?2004l");
    gateway.submit_paste("key", "held").unwrap();
    gateway.write("key", "paused").unwrap();
    drop(checkpoint);
    published.recv().expect("published disconnected");
    gateway.write("key", "published").unwrap();
    let checkpoint = terminal.lock();
    emit(b"\x1b[?2004h\x1b[?2004l");
    gateway.submit_paste("key", "second").unwrap();
    gateway.write("key", "still-paused").unwrap();
    emit(b"\x1b[?2004h");
    gateway.write("key", "resumed").unwrap();
    drop(checkpoint);
    drop(send);
    drop(gateway);
    let writes = input.into_iter().flatten().collect::<Vec<_>>();

    // Then
    assert_eq!(
        writes,
        concat!(
            "\x1b[200~active\x1b[201~\r",
            "runningpausedpublishedstill-paused",
            "\x1b[200~held\x1b[201~\r",
            "\x1b[200~second\x1b[201~\r",
            "resumed",
        )
        .as_bytes()
    );
}

#[test]
fn test_貼り付け_復元点の未完了な受付開始を現行プロセスの出力で完結させない() {
    // Given
    let (gateway, context, input) = paste_session(None);
    let mut previous = NativeTerminalEmulator::new(80, 24, TERMINAL_SURFACE_SCROLLBACK_ROWS);
    previous.apply("\x1b[?1004h\x1b[?2004");
    let checkpoint = previous.snapshot(1);
    let terminal = context.terminal_surface.clone();
    *terminal.lock() =
        NativeTerminalEmulator::restore(&checkpoint, TERMINAL_SURFACE_SCROLLBACK_ROWS);
    let output = NativePtyOutput::from_parts(
        Box::new(std::io::Cursor::new(b"h")),
        Box::new(MockKiller {
            killed: Default::default(),
        }),
    );
    gateway.submit_paste("key", "held").unwrap();

    // When
    spawn_output_reader(output, context);
    drop(gateway);
    let writes = input.into_iter().flatten().collect::<Vec<_>>();
    let replay = terminal.lock().snapshot(2).replay;

    // Then
    assert!(checkpoint.replay.ends_with("\u{9b}?2004"));
    assert!(writes.is_empty());
    assert!(replay.contains("\x1b[?1004h"));
    assert!(replay.contains("\x1b[?2004h"));
}

struct BlockingSessionSink {
    blocked_session_key: String,
    started: Arc<(StdMutex<bool>, Condvar)>,
    release: Arc<(StdMutex<bool>, Condvar)>,
}

#[test]
fn test_ターミナル画面_イベント順序_別画面の配信を相互に停止させない() {
    // Given
    let first_started = Arc::new((StdMutex::new(false), Condvar::new()));
    let release_first = Arc::new((StdMutex::new(false), Condvar::new()));
    let sink = Arc::new(BlockingSessionSink {
        blocked_session_key: "surface-a".to_string(),
        started: Arc::clone(&first_started),
        release: Arc::clone(&release_first),
    });
    let gateway = Arc::new(TerminalSurfaceRuntimeGatewayFor::new_with_event_sink(
        Arc::new(|_| {}),
        Default::default(),
        sink,
        true,
    ));
    insert_test_session(&gateway, 1, "surface-a", Some("/repo"), None);
    insert_test_session(&gateway, 2, "surface-b", Some("/repo"), None);

    let first = std::thread::spawn({
        let gateway = Arc::clone(&gateway);
        move || gateway.resize("surface-a", 30, 100)
    });
    let (started, changed) = &*first_started;
    let _guard = changed
        .wait_while(started.lock().unwrap(), |started| !*started)
        .unwrap();
    // When
    let independent = gateway.registry.try_lock().is_some()
        && gateway
            .runtimes
            .try_lock()
            .is_some_and(|runtimes| runtimes[&2].event_order.serialization.try_lock().is_some());
    let second = independent.then(|| gateway.resize("surface-b", 31, 101));
    let (released, changed) = &*release_first;
    *released.lock().unwrap() = true;
    changed.notify_all();

    first.join().unwrap().unwrap();
    // Then
    second.expect("surface-a blocked surface-b").unwrap();
}

#[test]
fn test_ターミナル画面_寸法変更_次の画面_連番で配信する() {
    // Given
    let captured = Arc::new(RecordingEventSink::default());
    let gateway = TerminalSurfaceRuntimeGatewayFor::new_with_event_sink(
        Arc::new(|_| {}),
        Default::default(),
        captured.clone(),
        true,
    );
    insert_test_session(&gateway, 1, "key", Some("/repo"), None);

    // When
    gateway.resize("key", 30, 100).unwrap();

    // Then
    assert!(matches!(
        captured.events.lock().unwrap().as_slice(),
        [TerminalSurfaceOutputEvent::Resize {
            cols: 100,
            rows: 30,
            sequence: 1,
            ..
        }]
    ));
}

impl TerminalSurfaceEventSink for BlockingSessionSink {
    fn program_status_changed(&self, _: &str, _: u64) {}
    fn publish(&self, event: TerminalSurfaceOutputEvent) {
        let session_key = event.session_key();
        if session_key != self.blocked_session_key {
            return;
        }
        let (started, changed) = &*self.started;
        *started.lock().unwrap() = true;
        changed.notify_all();
        let (released, changed) = &*self.release;
        let _guard = changed
            .wait_while(released.lock().unwrap(), |released| !*released)
            .unwrap();
    }
}

fn compact_runtime_checkpoint(
    gateway: &TerminalSurfaceRuntimeGatewayFor,
    runtime_generation: u64,
) -> Result<(), TerminalSurfaceGatewayError> {
    let runtimes = gateway.runtimes.lock();
    let runtime = runtimes.get(&runtime_generation).unwrap();
    compact_checkpoint(
        runtime.checkpoint_store.as_ref().unwrap(),
        &runtime.session_key,
        &gateway.registry,
        runtime_generation,
        &runtime.terminal_surface,
        runtime.checkpoint_journal.as_ref().unwrap(),
    )
    .map_err(checkpoint_work_failure)
}

fn missing_checkpoint_gateway() -> TerminalSurfaceRuntimeGatewayFor {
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
    let store = TerminalCheckpointFileStore::new(
        std::path::Path::new("unused"),
        TERMINAL_SURFACE_SCROLLBACK_ROWS,
    );
    super::test_support::attach_checkpoint(&gateway, 1, store, journal, false);
    super::test_support::remove_checkpoint_target(&gateway, 1);
    gateway
}

#[test]
fn test_checkpoint一括保存_対象不存在を業務の失敗として返す() {
    // Given
    let gateway = missing_checkpoint_gateway();
    // When / Then
    assert_eq!(
        gateway.flush_checkpoints(),
        Err(TerminalSurfaceGatewayError::NotFound(
            "Terminal Surface not found for owner missing-checkpoint".into()
        ))
    );
    let result = compact_runtime_checkpoint(&gateway, 1);
    assert_eq!(
        result,
        Err(TerminalSurfaceGatewayError::NotFound(
            "Terminal Surface for PTY 1 not found".into()
        ))
    );
}

#[test]
fn test_checkpoint一括保存_schedulerの技術的失敗を保持する() {
    use crate::domain::failure::TechnicalFailure;
    use crate::domain::failure::TechnicalFailureNature;
    // Given
    for nature in [
        TechnicalFailureNature::Transient,
        TechnicalFailureNature::TimedOut,
        TechnicalFailureNature::Cancelled,
        TechnicalFailureNature::Other,
    ] {
        let gateway = missing_checkpoint_gateway();
        let failure = TechnicalFailure {
            nature,
            message: "scheduler failure".into(),
        };
        let source = failure.clone();
        gateway
            .runtimes
            .lock()
            .get_mut(&1)
            .unwrap()
            .checkpoint_scheduler
            .as_mut()
            .unwrap()
            .flush = Arc::new(move || Err(source.clone().into()));
        // When / Then
        assert_eq!(
            gateway.flush_checkpoints(),
            Err(TerminalSurfaceGatewayError::Technical(failure))
        );
    }
}

#[test]
fn test_端末状態_終了した世代の記録を保ち次の世代は空で始まる() {
    use crate::domain::terminal_surface::{
        ProgramStatus, ProgramStatusRecordId, ProgramStatusReport,
    };
    // Given
    let gateway = TerminalSurfaceRuntimeGatewayFor::default();
    insert_test_session(&gateway, 1, "key", Some("/repo"), None);
    let context = output_context(&gateway);
    context
        .program_statuses
        .lock()
        .apply(ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status: ProgramStatus::Blocked,
        });
    assert!(gateway.program_statuses(1).unwrap().has_blocked());
    // When
    publish_terminal_exit(&context, Some(0));
    insert_test_session(&gateway, 2, "key", Some("/repo"), None);
    let exited = gateway.program_statuses_version(1);
    let current = gateway.program_statuses_version(2);
    let absent = gateway.program_statuses_version(3);
    // Then
    assert_eq!(exited, Some(gateway.program_statuses(1).unwrap().version()));
    assert_eq!(
        current,
        Some(gateway.program_statuses(2).unwrap().version())
    );
    assert_eq!(absent, None);
    assert!(gateway.program_statuses(1).unwrap().has_blocked());
    assert_eq!(
        gateway.program_statuses(2),
        Some(TerminalProgramStatuses::new(2.into()))
    );
}

#[test]
fn test_端末状態_購読がなくても分割された問い合わせに応答する() {
    // Given
    let (gateway, context, input) = paste_session(None);
    let (send, reads) = start_controlled_reader(context);
    // When
    for bytes in [b"\x1b]7501;?\x1b".as_slice(), b"\\"] {
        send.send(bytes).unwrap();
        reads.recv().unwrap();
    }
    drop(send);
    drop(gateway);
    // Then
    assert_eq!(
        input.into_iter().flatten().collect::<Vec<_>>(),
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
    );
}

#[test]
fn test_端末状態_workspaceでは問い合わせに応答しない() {
    // Given
    let (gateway, context, input) = paste_session(None);
    {
        let mut registry = gateway.registry.lock();
        let mut surface = registry.remove(1).unwrap();
        surface.owner = workspace_owner("/repo");
        registry.insert(surface);
    }
    // When
    answer_program_status_query(&context);
    // Then
    assert_eq!(input.try_recv(), Err(mpsc::TryRecvError::Empty));
}

#[test]
fn test_端末状態_完全リセットで操作待ちを消して変更を通知する() {
    // Given
    let (gateway, mut context, _input) = paste_session(None);
    let sink = Arc::new(RecordingEventSink::default());
    context.event_sink = Some(sink.clone());
    let (send, reads) = start_controlled_reader(context);
    send.send(b"\x1b]7501;state=blocked\x07").unwrap();
    reads.recv().unwrap();
    assert!(gateway.program_statuses(1).unwrap().has_blocked());
    sink.changes.lock().unwrap().clear();
    // When
    send.send(b"\x1bc").unwrap();
    reads.recv().unwrap();
    // Then
    assert!(!gateway.program_statuses(1).unwrap().has_blocked());
    assert_eq!(*sink.changes.lock().unwrap(), [("key".to_owned(), 1)]);
}

#[test]
fn test_端末状態_一度の読み取りに含まれる問い合わせ件数分の応答を書き込む() {
    // Given
    let (gateway, context, input) = paste_session(None);
    let (send, reads) = start_controlled_reader(context);
    // When
    send.send(b"\x1b]7501;?\x07\x1b]7501;?\x07").unwrap();
    reads.recv().unwrap();
    drop(send);
    drop(gateway);
    // Then
    assert_eq!(
        input.into_iter().flatten().collect::<Vec<_>>(),
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
            .repeat(2)
    );
}
