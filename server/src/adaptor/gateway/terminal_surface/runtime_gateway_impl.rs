use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::domain::terminal_surface::entities::{
    TerminalProgramStatuses, TerminalSurface, TerminalSurfaceInputIngressError,
    TerminalSurfaceInputIngressRegistry, TerminalSurfacePaste, TerminalSurfacePasteError,
    TerminalSurfaceRegistry, TerminalSurfaceSpawnReservation, TerminalSurfaceSpawnReservationError,
    TerminalSurfaceSummary, TerminalSurfaceWriteTargetError,
};
use crate::domain::terminal_surface::gateway::TerminalResizeOutcome;
use crate::domain::terminal_surface::gateway::{
    TerminalRuntimeSpawnRequest, TerminalSurfaceGateway, TerminalSurfaceGatewayError,
    TerminalSurfaceInputUnavailableCause, TerminalSurfaceRepository,
};
use crate::usecase::terminal_surface::output::{
    TerminalSurfaceEventSink, TerminalSurfaceOutputEvent,
};

use crate::domain::terminal_surface::{
    TerminalSurfaceCheckpoint as DomainTerminalCheckpoint, TERMINAL_SURFACE_SCROLLBACK_ROWS,
};
use crate::infrastructure::terminal::checkpoint_journal::IncrementalCheckpointJournal;
#[cfg(test)]
use crate::infrastructure::terminal::native_pty::NativePtyResizer;
use crate::infrastructure::terminal::native_pty::{
    NativePtyOutput, NativePtyProcessConfig, NativePtyRuntime, NativePtySpawnConfig,
    NativePtySystem,
};
use crate::infrastructure::terminal::output_batcher::TerminalOutputBatcher;
use crate::infrastructure::terminal::terminal_emulator::{
    NativeTerminalCheckpoint, NativeTerminalCheckpointRecord, NativeTerminalEmulator,
    TerminalCheckpointFileStore,
};
use crate::infrastructure::terminal::terminal_input_modes::TerminalInputModes;
use crate::infrastructure::terminal::utf8_decoder::decode_utf8_chunk;
use crate::usecase::failure::WorkFailure;

pub(crate) struct AttachedTerminalRuntime {
    pub(super) native_pty: NativePtyRuntime,
    pub(super) program_statuses: Arc<Mutex<TerminalProgramStatuses>>,
    pub(super) shell_observation:
        Arc<Mutex<crate::domain::terminal_surface::entities::TerminalShellStatus>>,
    pub(super) output: Option<NativePtyOutput>,
    pub(super) event_order: Arc<TerminalSurfaceEventOrder>,
    pub(super) terminal_surface: Arc<Mutex<NativeTerminalEmulator>>,
    pub(super) checkpoint_scheduler: Option<CheckpointScheduler>,
    pub(super) session_key: String,
    pub(super) output_drained: Arc<(Mutex<bool>, Condvar)>,
    pub(super) checkpoint_journal: Option<Arc<Mutex<IncrementalCheckpointJournal>>>,
    pub(super) checkpoint_store: Option<TerminalCheckpointFileStore>,
    pub(super) checkpoint_io: Option<Arc<Mutex<()>>>,
}

#[cfg(any(test, feature = "test-support"))]
pub type TerminalSurfaceRuntimeGateway = TerminalSurfaceRuntimeGatewayFor;

pub struct TerminalSurfaceRuntimeGatewayFor {
    checkpoint_dirty: Arc<dyn Fn(&str) + Send + Sync>,
    data_dir: Option<std::path::PathBuf>,
    event_sink: Option<Arc<dyn TerminalSurfaceEventSink>>,
    registry: Arc<Mutex<TerminalSurfaceRegistry>>,
    input_ingress: Mutex<TerminalSurfaceInputIngressRegistry>,
    spawn_resolved: Condvar,
    pub(super) runtimes: Mutex<HashMap<u64, AttachedTerminalRuntime>>,
    native_pty: NativePtySystem,
    #[cfg(feature = "test-support")]
    pub test_bash_init_dir: Option<std::path::PathBuf>,
    journal_enabled: bool,
    #[cfg(any(test, feature = "test-support"))]
    snapshot_materialization_count: std::sync::atomic::AtomicUsize,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) before_output_order: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) during_output_order: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) after_output_order: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    #[cfg(any(test, feature = "test-support"))]
    test_output_orders: Mutex<HashMap<u64, Arc<TerminalSurfaceEventOrder>>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for TerminalSurfaceRuntimeGatewayFor {
    fn default() -> Self {
        Self {
            checkpoint_dirty: Arc::new(|_| {}),
            data_dir: None,
            event_sink: None,
            registry: Arc::new(Mutex::new(TerminalSurfaceRegistry::default())),
            input_ingress: Mutex::new(TerminalSurfaceInputIngressRegistry::default()),
            spawn_resolved: Condvar::new(),
            runtimes: Mutex::new(HashMap::new()),
            native_pty: NativePtySystem,
            #[cfg(feature = "test-support")]
            test_bash_init_dir: None,
            journal_enabled: true,
            snapshot_materialization_count: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(any(test, feature = "test-support"))]
            before_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            during_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            after_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            test_output_orders: Mutex::new(HashMap::new()),
        }
    }
}

fn process_pty_output(raw_chunk: &[u8], pending: &mut Vec<u8>) -> Option<String> {
    let raw = decode_utf8_chunk(raw_chunk, pending)?;
    let result = crate::infrastructure::terminal::shell_integration::strip_osc_cmd_done(&raw);

    if result.filtered_output.is_empty() {
        return None;
    }

    Some(result.filtered_output)
}

pub fn to_domain_checkpoint(checkpoint: &NativeTerminalCheckpoint) -> DomainTerminalCheckpoint {
    DomainTerminalCheckpoint {
        replay: checkpoint.replay.clone(),
        sequence: checkpoint.sequence,
        cols: checkpoint.cols,
        rows: checkpoint.rows,
    }
}

fn into_domain_checkpoint(checkpoint: NativeTerminalCheckpoint) -> DomainTerminalCheckpoint {
    DomainTerminalCheckpoint {
        replay: checkpoint.replay,
        sequence: checkpoint.sequence,
        cols: checkpoint.cols,
        rows: checkpoint.rows,
    }
}

fn materialize_surface(
    registry: &Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: &Arc<Mutex<NativeTerminalEmulator>>,
) -> Option<TerminalSurface> {
    let checkpoint = materialize_checkpoint(registry, runtime_generation, terminal_surface).ok()?;
    let summary = registry.lock().get(runtime_generation)?.summary();
    Some(TerminalSurface {
        session_key: summary.session_key,
        owner: summary.owner,
        worktree_path: summary.worktree_path,
        label: summary.label,
        runtime_generation: summary.runtime_generation,
        process_state: summary.process_state,
        latest_sequence: checkpoint.sequence,
        last_output_at: summary.last_output_at,
        checkpoint: into_domain_checkpoint(checkpoint),
    })
}

fn materialize_checkpoint(
    registry: &Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: &Arc<Mutex<NativeTerminalEmulator>>,
) -> Result<NativeTerminalCheckpoint, String> {
    let terminal_surface = terminal_surface.lock();
    let sequence = registry
        .lock()
        .get(runtime_generation)
        .map(TerminalSurface::latest_sequence)
        .ok_or_else(|| format!("Terminal Surface for PTY {runtime_generation} not found"))?;
    Ok(terminal_surface.snapshot(sequence))
}

fn checkpoint_write_failure(
    error: crate::infrastructure::terminal::terminal_emulator::CheckpointWriteError,
) -> WorkFailure {
    super::super::shared::background_worker::checkpoint_failure(error)
}

fn compact_checkpoint(
    store: &TerminalCheckpointFileStore,
    session_key: &str,
    registry: &Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: &Arc<Mutex<NativeTerminalEmulator>>,
    journal: &Arc<Mutex<IncrementalCheckpointJournal>>,
) -> Result<(), WorkFailure> {
    let checkpoint = materialize_checkpoint(registry, runtime_generation, terminal_surface)
        .map_err(checkpoint_target_missing)?;
    store
        .replace_base(session_key, &checkpoint)
        .map_err(checkpoint_write_failure)?;
    journal.lock().compacted(checkpoint.clone());
    registry
        .lock()
        .apply_checkpoint(runtime_generation, to_domain_checkpoint(&checkpoint));
    Ok(())
}

pub const CHECKPOINT_JOURNAL_COMPACTION_BYTES: u64 = 2 * 1024 * 1024;

fn flush_incremental_checkpoint(
    store: &TerminalCheckpointFileStore,
    session_key: &str,
    registry: &Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: &Arc<Mutex<NativeTerminalEmulator>>,
    journal: &Arc<Mutex<IncrementalCheckpointJournal>>,
) -> Result<(), WorkFailure> {
    let pending = journal.lock().take_pending();
    let persist_result = (|| {
        if let Some(base) = &pending.base {
            store
                .replace_base(session_key, base)
                .map_err(checkpoint_write_failure)?;
        }
        store
            .append_records(session_key, &pending.records)
            .map_err(checkpoint_write_failure)?;
        Ok(())
    })();
    if let Err(error) = persist_result {
        journal.lock().restore_failed(pending);
        return Err(error);
    }
    if store
        .journal_len(session_key)
        .map_err(checkpoint_write_failure)?
        >= CHECKPOINT_JOURNAL_COMPACTION_BYTES
    {
        compact_checkpoint(
            store,
            session_key,
            registry,
            runtime_generation,
            terminal_surface,
            journal,
        )?;
    }
    Ok(())
}

struct BackgroundCheckpoint {
    store: TerminalCheckpointFileStore,
    session_key: String,
    registry: Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: Arc<Mutex<NativeTerminalEmulator>>,
    journal: Arc<Mutex<IncrementalCheckpointJournal>>,
    io: Arc<Mutex<()>>,
}

struct PendingFlush {
    journal: Arc<Mutex<IncrementalCheckpointJournal>>,
    pending: Option<crate::infrastructure::terminal::checkpoint_journal::PendingCheckpointFlush>,
}
impl Drop for PendingFlush {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.journal.lock().restore_failed(pending);
        }
    }
}

type CheckpointFlush = Arc<dyn Fn() -> Result<(), WorkFailure> + Send + Sync>;

#[derive(Clone)]
pub(super) struct CheckpointScheduler {
    dirty: Arc<dyn Fn(&str) + Send + Sync>,
    session_key: String,
    flush: CheckpointFlush,
    background: Arc<BackgroundCheckpoint>,
}

impl CheckpointScheduler {
    fn mark_dirty(&self) {
        (self.dirty)(&self.session_key);
    }

    fn flush(&self) -> Result<(), WorkFailure> {
        (self.flush)()
    }
}

fn technical_failure(failure: WorkFailure) -> crate::domain::failure::TechnicalFailure {
    crate::domain::failure::TechnicalFailure {
        nature: match failure.kind {
            crate::usecase::failure::Failure::Technical(nature) => nature,
            crate::usecase::failure::Failure::Business(_) => {
                crate::domain::failure::TechnicalFailureNature::Other
            }
        },
        message: failure.message,
    }
}

impl BackgroundCheckpoint {
    async fn flush(&self) -> Result<(), WorkFailure> {
        use super::super::shared::background_worker::{execute, Request};
        let io = self.io.clone();
        let _io = crate::common::operation_context::spawn_blocking(move || io.lock_arc())
            .await
            .map_err(|error| {
                crate::domain::failure::WorkFailure::from(
                    crate::domain::failure::TechnicalFailure::from(error),
                )
            })?;
        let mut pending = PendingFlush {
            journal: self.journal.clone(),
            pending: Some(self.journal.lock().take_pending()),
        };
        let flush = pending.pending.as_ref().expect("pending checkpoint");
        let length: u64 = execute(&Request::CheckpointAppend {
            store: self.store.clone(),
            key: self.session_key.clone(),
            base: flush.base.clone(),
            records: flush.records.clone(),
        })
        .await?;
        pending.pending = None;
        if length >= CHECKPOINT_JOURNAL_COMPACTION_BYTES {
            let checkpoint = materialize_checkpoint(
                &self.registry,
                self.runtime_generation,
                &self.terminal_surface,
            )
            .map_err(checkpoint_target_missing)?;
            execute::<()>(&Request::CheckpointCompact {
                store: self.store.clone(),
                key: self.session_key.clone(),
                checkpoint: checkpoint.clone(),
            })
            .await?;
            self.journal.lock().compacted(checkpoint.clone());
            self.registry
                .lock()
                .apply_checkpoint(self.runtime_generation, into_domain_checkpoint(checkpoint));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct TerminalSurfaceEventOrder {
    serialization: Mutex<()>,
}

impl TerminalSurfaceEventOrder {
    fn advance_and_publish<T>(
        &self,
        event_sink: Option<&dyn TerminalSurfaceEventSink>,
        advance: impl FnOnce() -> Option<(T, TerminalSurfaceOutputEvent)>,
    ) -> Option<T> {
        let _serialization = self.serialization.lock();
        let (result, event) = advance()?;
        if let Some(event_sink) = event_sink {
            event_sink.publish(event);
        }
        Some(result)
    }
}

struct TerminalOutputReaderContext {
    native_pty: NativePtyRuntime,
    event_sink: Option<Arc<dyn TerminalSurfaceEventSink>>,
    event_order: Arc<TerminalSurfaceEventOrder>,
    registry: Arc<Mutex<TerminalSurfaceRegistry>>,
    runtime_generation: u64,
    terminal_surface: Arc<Mutex<NativeTerminalEmulator>>,
    checkpoint_scheduler: Option<CheckpointScheduler>,
    session_key: String,
    output_drained: Arc<(Mutex<bool>, Condvar)>,
    checkpoint_journal: Option<Arc<Mutex<IncrementalCheckpointJournal>>>,
    journal_enabled: bool,
    first_provider_byte_started_at: Instant,
    program_statuses: Arc<Mutex<TerminalProgramStatuses>>,
    osc7: crate::infrastructure::terminal::shell_observation::SharedOsc7Directory,
    shell_observation: Arc<Mutex<crate::domain::terminal_surface::entities::TerminalShellStatus>>,
}

enum TerminalOutputCommand {
    Data { data: String },
    Exit(Option<i32>),
}

const OUTPUT_READER_QUEUE_CAPACITY: usize = 256;

fn write_target_error(
    session_key: &str,
    error: TerminalSurfaceWriteTargetError,
) -> TerminalSurfaceGatewayError {
    match error {
        TerminalSurfaceWriteTargetError::NotFound => TerminalSurfaceGatewayError::NotFound(
            format!("Terminal Surface not found for owner {session_key}"),
        ),
        TerminalSurfaceWriteTargetError::NotWritable => {
            TerminalSurfaceGatewayError::InvalidOperation(format!(
                "Terminal Surface is not writable for owner {session_key}"
            ))
        }
    }
}

fn write_paste(
    native: &NativePtyRuntime,
    paste: TerminalSurfacePaste,
) -> Result<(), TerminalSurfaceGatewayError> {
    native
        .write(format!("\x1b[200~{}\x1b[201~\r", paste.into_text()).as_bytes())
        .map_err(pty_failure)
}

fn apply_paste_acceptance(context: &TerminalOutputReaderContext, accepting: bool) {
    let mut registry = context.registry.lock();
    let generation = context.runtime_generation;
    for paste in registry.observe_paste_acceptance(generation, accepting) {
        if let Err(error) = write_paste(&context.native_pty, paste) {
            log::error!("failed to write held paste to PTY {generation}: {error:?}");
        }
    }
}

fn publish_terminal_output(context: &TerminalOutputReaderContext, data: String) {
    let data: Arc<str> = Arc::from(data);
    context
        .event_order
        .advance_and_publish(context.event_sink.as_deref(), || {
            let sequence = {
                let mut terminal_surface = context.terminal_surface.lock();
                terminal_surface.apply(&data);
                context
                    .registry
                    .lock()
                    .record_output(context.runtime_generation, Instant::now())?
            };
            if let Some(checkpoint_scheduler) = context
                .checkpoint_scheduler
                .as_ref()
                .filter(|_| context.journal_enabled)
            {
                if let Some(journal) = &context.checkpoint_journal {
                    if let Err(error) =
                        journal
                            .lock()
                            .record(NativeTerminalCheckpointRecord::Output {
                                sequence,
                                data: Arc::clone(&data),
                            })
                    {
                        log::error!("failed to collect Terminal Surface output: {error}");
                    }
                }
                checkpoint_scheduler.mark_dirty();
            }
            Some((
                sequence,
                TerminalSurfaceOutputEvent::Output {
                    session_key: context.session_key.clone(),
                    data,
                    sequence,
                },
            ))
        });
}

fn publish_terminal_exit(context: &TerminalOutputReaderContext, exit_code: Option<i32>) {
    context
        .event_order
        .advance_and_publish(context.event_sink.as_deref(), || {
            let (sequence, state) = {
                let terminal_surface = context.terminal_surface.lock();
                let mut registry = context.registry.lock();
                let sequence = registry.mark_exited(context.runtime_generation, exit_code)?;
                let state = context.shell_observation.lock().mark_exited();
                if context.checkpoint_scheduler.is_none() {
                    let checkpoint = terminal_surface.snapshot(sequence);
                    registry.apply_checkpoint(
                        context.runtime_generation,
                        into_domain_checkpoint(checkpoint),
                    );
                }
                (sequence, state)
            };
            if let Some(checkpoint_scheduler) = &context.checkpoint_scheduler {
                if let Some(journal) = &context.checkpoint_journal {
                    if let Err(error) = journal
                        .lock()
                        .record(NativeTerminalCheckpointRecord::Barrier { sequence })
                    {
                        log::error!("failed to collect Terminal Surface exit: {error}");
                    }
                }
                if let Err(error) = checkpoint_scheduler.flush() {
                    log::error!("failed to persist final Terminal Surface: {error}");
                }
            }
            Some((
                sequence,
                TerminalSurfaceOutputEvent::Exit {
                    state,
                    session_key: context.session_key.clone(),
                    runtime_generation: context.runtime_generation,
                    exit_code,
                    sequence,
                },
            ))
        });
}

fn run_output_processor(
    receiver: mpsc::Receiver<TerminalOutputCommand>,
    context: &TerminalOutputReaderContext,
) {
    let mut batcher = TerminalOutputBatcher::default();
    loop {
        if let Some(sink) = &context.event_sink {
            sink.wait_output(&context.session_key);
        }
        let command = match batcher.remaining_window(Instant::now()) {
            Some(wait) => receiver.recv_timeout(wait).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => None,
                mpsc::RecvTimeoutError::Disconnected => Some(()),
            }),
            None => receiver.recv().map_err(|_| Some(())),
        };
        match command {
            Ok(TerminalOutputCommand::Data { data }) => {
                let now = Instant::now();
                for ready in batcher.push(now, data) {
                    publish_terminal_output(context, ready);
                }
            }
            Ok(TerminalOutputCommand::Exit(exit_code)) => {
                if let Some(ready) = batcher.flush() {
                    publish_terminal_output(context, ready);
                }
                publish_terminal_exit(context, exit_code);
                break;
            }
            Err(None) => {
                if let Some(ready) = batcher.flush_due(Instant::now()) {
                    publish_terminal_output(context, ready);
                }
            }
            Err(Some(())) => {
                if let Some(ready) = batcher.flush() {
                    publish_terminal_output(context, ready);
                }
                break;
            }
        }
    }
    let (drained, changed) = &*context.output_drained;
    *drained.lock() = true;
    changed.notify_all();
}

fn answer_program_status_query(context: &TerminalOutputReaderContext) {
    const RESPONSE: &[u8] =
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
    let accepts = context
        .registry
        .lock()
        .get(context.runtime_generation)
        .is_some_and(|surface| surface.owner.accepts_program_status());
    if accepts {
        if let Err(error) = context.native_pty.write(RESPONSE) {
            log::warn!("failed to answer program status query: {error:?}");
        }
    }
}

fn spawn_output_reader(mut output: NativePtyOutput, context: TerminalOutputReaderContext) {
    let (sender, receiver) = mpsc::sync_channel(OUTPUT_READER_QUEUE_CAPACITY);
    let context = Arc::new(context);
    let processor = context.clone();
    std::thread::spawn(move || run_output_processor(receiver, &processor));
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut pending = Vec::new();
        let mut reports = super::program_status::ProgramStatusDecoder::default();
        let mut modes = TerminalInputModes::default();
        let mut first_provider_byte_recorded = false;
        loop {
            if let Some(sink) = &context.event_sink {
                sink.wait_output(&context.session_key);
            }
            match output.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if !first_provider_byte_recorded {
                        first_provider_byte_recorded = true;
                        crate::infrastructure::telemetry::metrics::record_terminal_launch(
                            crate::infrastructure::telemetry::metrics::TerminalLaunch::FirstProviderByte,
                            context.first_provider_byte_started_at.elapsed(),
                        );
                    }
                    let queried = reports.feed(&buf[..n], |report| {
                        let mut statuses = context.program_statuses.lock();
                        if !statuses.apply(report) {
                            return;
                        }
                        let generation = statuses.runtime_generation().value();
                        drop(statuses);
                        if let Some(sink) = &context.event_sink {
                            sink.program_status_changed(&context.session_key, generation);
                        }
                    });
                    for _ in 0..queried {
                        answer_program_status_query(&context);
                    }
                    context.osc7.lock().feed(&buf[..n]);
                    if let Some(data) = process_pty_output(&buf[..n], &mut pending) {
                        if let Some(accepting) = modes.apply(&data) {
                            apply_paste_acceptance(&context, accepting);
                        }
                        if sender.send(TerminalOutputCommand::Data { data }).is_err() {
                            return;
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }

        let exit_code = output.wait().ok().flatten();
        let _ = sender.send(TerminalOutputCommand::Exit(exit_code));
    });
}

fn publish_shell_observation(
    observation: crate::infrastructure::terminal::native_pty::NativeShellObservation,
    state: &Mutex<crate::domain::terminal_surface::entities::TerminalShellStatus>,
    registry: &Mutex<TerminalSurfaceRegistry>,
    order: &TerminalSurfaceEventOrder,
    sink: Option<&dyn TerminalSurfaceEventSink>,
    generation: u64,
) {
    order.advance_and_publish(sink, || {
        let registry = registry.lock();
        let surface = registry.get(generation)?;
        let foreground =
            crate::domain::terminal_surface::TerminalShellState::has_foreground_process(
                observation.shell_group,
                observation.foreground_group,
                &observation.initial_program,
                &observation.current_program,
                &observation.child_groups,
            );
        let state = state.lock().observe(
            observation.osc7_cwd,
            observation.osc7_updated,
            observation.process_cwd,
            foreground,
        )?;
        Some((
            (),
            TerminalSurfaceOutputEvent::Status {
                session_key: surface.session_key.clone(),
                state,
                sequence: surface.latest_sequence(),
            },
        ))
    });
}

const OUTPUT_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

fn wait_for_output_drain(output_drained: &Arc<(Mutex<bool>, Condvar)>) -> bool {
    wait_for_output_drain_with(output_drained, |changed, drained, timeout| {
        changed.wait_while_for(drained, |done| !*done, timeout);
    })
}

fn wait_for_output_drain_with(
    output_drained: &(Mutex<bool>, Condvar),
    wait: impl FnOnce(&Condvar, &mut parking_lot::MutexGuard<'_, bool>, Duration),
) -> bool {
    let (drained, changed) = output_drained;
    let mut drained = drained.lock();
    if !*drained {
        wait(changed, &mut drained, OUTPUT_DRAIN_TIMEOUT);
    }
    *drained
}

impl TerminalSurfaceRuntimeGatewayFor {
    #[cfg(any(test, feature = "test-support"))]
    pub fn new(data_dir: std::path::PathBuf) -> Self {
        Self {
            checkpoint_dirty: Arc::new(|_| {}),
            data_dir: Some(data_dir),
            event_sink: None,
            registry: Arc::new(Mutex::new(TerminalSurfaceRegistry::default())),
            input_ingress: Mutex::new(TerminalSurfaceInputIngressRegistry::default()),
            spawn_resolved: Condvar::new(),
            runtimes: Mutex::new(HashMap::new()),
            native_pty: NativePtySystem,
            #[cfg(feature = "test-support")]
            test_bash_init_dir: None,
            journal_enabled: true,
            snapshot_materialization_count: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(any(test, feature = "test-support"))]
            before_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            during_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            after_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            test_output_orders: Mutex::new(HashMap::new()),
        }
    }

    pub fn new_with_event_sink(
        checkpoint_dirty: Arc<dyn Fn(&str) + Send + Sync>,
        data_dir: std::path::PathBuf,
        event_sink: Arc<dyn TerminalSurfaceEventSink>,
        journal_enabled: bool,
    ) -> Self {
        Self {
            checkpoint_dirty,
            data_dir: Some(data_dir),
            event_sink: Some(event_sink),
            registry: Arc::new(Mutex::new(TerminalSurfaceRegistry::default())),
            input_ingress: Mutex::new(TerminalSurfaceInputIngressRegistry::default()),
            spawn_resolved: Condvar::new(),
            runtimes: Mutex::new(HashMap::new()),
            native_pty: NativePtySystem,
            #[cfg(feature = "test-support")]
            test_bash_init_dir: None,
            journal_enabled,
            #[cfg(any(test, feature = "test-support"))]
            snapshot_materialization_count: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(any(test, feature = "test-support"))]
            before_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            during_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            after_output_order: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            test_output_orders: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn snapshot_materialization_count(&self) -> usize {
        self.snapshot_materialization_count
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    fn data_dir(&self) -> Result<&std::path::PathBuf, TerminalSurfaceGatewayError> {
        self.data_dir.as_ref().ok_or_else(|| {
            TerminalSurfaceGatewayError::InvalidOperation(
                "Terminal runtime host is not bound".into(),
            )
        })
    }

    fn runtime_generation_for_session_key(&self, session_key: &str) -> Option<u64> {
        self.registry
            .lock()
            .find_by_session_key(session_key)
            .map(|surface| surface.runtime_generation.value())
    }

    fn write_runtime(
        &self,
        session_key: &str,
        data: &str,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let runtime_generation = self
            .registry
            .lock()
            .write_target(session_key)
            .map_err(|error| write_target_error(session_key, error))?;
        let runtimes = self.runtimes.lock();
        let runtime = runtimes.get(&runtime_generation).ok_or_else(|| {
            TerminalSurfaceGatewayError::NotFound(format!("PTY {} not found", runtime_generation))
        })?;
        runtime
            .native_pty
            .write(data.as_bytes())
            .map_err(pty_failure)
    }

    fn materialize_surface(&self, runtime_generation: u64) -> Option<TerminalSurface> {
        let terminal_surface = self
            .runtimes
            .lock()
            .get(&runtime_generation)
            .map(|runtime| Arc::clone(&runtime.terminal_surface));
        let Some(terminal_surface) = terminal_surface else {
            return self.registry.lock().get(runtime_generation).cloned();
        };
        materialize_surface(&self.registry, runtime_generation, &terminal_surface)
    }

    fn read_program_statuses<T>(
        &self,
        runtime_generation: u64,
        read: impl FnOnce(&TerminalProgramStatuses) -> T,
    ) -> Option<T> {
        self.registry.lock().get(runtime_generation)?;
        let runtimes = self.runtimes.lock();
        let runtime = runtimes.get(&runtime_generation)?;
        let statuses = runtime.program_statuses.lock();
        Some(read(&statuses))
    }
}

impl TerminalSurfaceRepository for TerminalSurfaceRuntimeGatewayFor {
    fn find_summary_by_session_key(&self, session_key: &str) -> Option<TerminalSurfaceSummary> {
        self.registry
            .lock()
            .find_by_session_key(session_key)
            .map(TerminalSurface::summary)
    }

    fn list_summaries(&self) -> Vec<TerminalSurfaceSummary> {
        self.registry.lock().list_summaries()
    }
}

impl TerminalSurfaceGateway for TerminalSurfaceRuntimeGatewayFor {
    fn shell_state(
        &self,
        generation: u64,
    ) -> Option<crate::domain::terminal_surface::TerminalShellState> {
        self.runtimes
            .lock()
            .get(&generation)?
            .shell_observation
            .lock()
            .latest()
    }
    fn program_statuses(
        &self,
        runtime_generation: u64,
    ) -> Option<crate::domain::terminal_surface::entities::TerminalProgramStatuses> {
        self.read_program_statuses(runtime_generation, TerminalProgramStatuses::clone)
    }
    fn program_statuses_version(
        &self,
        runtime_generation: u64,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        self.read_program_statuses(runtime_generation, TerminalProgramStatuses::version)
    }
    fn next_runtime_generation(&self) -> u64 {
        self.registry.lock().next_runtime_generation()
    }

    fn load_terminal_checkpoint(
        &self,
        session_key: &str,
    ) -> Result<Option<DomainTerminalCheckpoint>, TerminalSurfaceGatewayError> {
        let Some(data_dir) = self.data_dir.as_ref() else {
            return Ok(None);
        };

        TerminalCheckpointFileStore::new(data_dir, TERMINAL_SURFACE_SCROLLBACK_ROWS)
            .load(session_key)
            .map(|checkpoint| checkpoint.map(into_domain_checkpoint))
            .map_err(io_failure)
    }

    fn delete_terminal_checkpoint(
        &self,
        session_key: &str,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let Some(data_dir) = self.data_dir.as_ref() else {
            return Ok(());
        };

        TerminalCheckpointFileStore::new(data_dir, TERMINAL_SURFACE_SCROLLBACK_ROWS)
            .delete(session_key)
            .map_err(io_failure)
    }

    fn spawn_runtime(
        &self,
        request: TerminalRuntimeSpawnRequest,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let data_dir = self.data_dir()?;
        let runtime_generation = request.runtime_generation;
        let integration_dir = if request.process.is_some() {
            None
        } else {
            crate::infrastructure::terminal::shell_integration::create_shell_integration_files(
                data_dir,
            )
            .ok()
        };
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string());

        #[cfg(feature = "test-support")]
        let (shell, integration_dir) = match &self.test_bash_init_dir {
            Some(dir) => ("/bin/bash".to_owned(), Some(dir.clone())),
            None => (shell, integration_dir),
        };

        use crate::domain::child_process_environment::ChildProcessEnvironment;
        let child_environment = Instant::now();
        let environment = match &request.process {
            Some(process) => ChildProcessEnvironment::for_terminal_process(
                process.environment(),
                runtime_generation,
            ),
            None => {
                let path =
                    crate::adaptor::gateway::shared::cli_search_path::prepare_cli_search_path(
                        data_dir,
                    )
                    .map_err(io_failure)?;
                ChildProcessEnvironment::for_terminal_shell(
                    &path,
                    request.owner.workspace_identity().as_str(),
                    runtime_generation,
                )
            }
        };
        crate::infrastructure::telemetry::metrics::record_terminal_launch(
            crate::infrastructure::telemetry::metrics::TerminalLaunch::ChildEnvironment,
            child_environment.elapsed(),
        );
        let pty_open_and_spawn = Instant::now();
        let backend_session = self
            .native_pty
            .spawn(NativePtySpawnConfig {
                rows: request.rows,
                cols: request.cols,
                cwd: request.cwd,
                shell,
                integration_dir,
                environment: environment.variables(),
                process: request.process.map(|process| NativePtyProcessConfig {
                    executable: process.executable().to_os_string(),
                    arguments: process.arguments().to_vec(),
                }),
            })
            .map_err(pty_failure)?;
        crate::infrastructure::telemetry::metrics::record_terminal_launch(
            crate::infrastructure::telemetry::metrics::TerminalLaunch::PtyOpenAndSpawn,
            pty_open_and_spawn.elapsed(),
        );

        let initial_checkpoint =
            request
                .initial_terminal_surface
                .as_ref()
                .map(|checkpoint| NativeTerminalCheckpoint {
                    replay: checkpoint.replay.clone(),
                    sequence: checkpoint.sequence,
                    cols: checkpoint.cols,
                    rows: checkpoint.rows,
                });
        let terminal_surface = initial_checkpoint.as_ref().map_or_else(
            || {
                NativeTerminalEmulator::new(
                    request.cols,
                    request.rows,
                    TERMINAL_SURFACE_SCROLLBACK_ROWS,
                )
            },
            |checkpoint| {
                NativeTerminalEmulator::restore(checkpoint, TERMINAL_SURFACE_SCROLLBACK_ROWS)
            },
        );
        let checkpoint_store =
            TerminalCheckpointFileStore::new(data_dir, TERMINAL_SURFACE_SCROLLBACK_ROWS);
        let terminal_surface = Arc::new(Mutex::new(terminal_surface));
        let checkpoint_journal = Arc::new(Mutex::new(IncrementalCheckpointJournal::new(
            initial_checkpoint
                .clone()
                .unwrap_or(NativeTerminalCheckpoint {
                    replay: String::new(),
                    sequence: 0,
                    cols: request.cols,
                    rows: request.rows,
                }),
            initial_checkpoint.is_some(),
        )));
        let checkpoint_io = Arc::new(Mutex::new(()));
        let session_key = request.owner.stable_key();
        let checkpoint_scheduler = Some({
            let store = checkpoint_store.clone();
            let registry = Arc::clone(&self.registry);
            let terminal_surface = Arc::clone(&terminal_surface);
            let checkpoint_journal = Arc::clone(&checkpoint_journal);
            let checkpoint_io = Arc::clone(&checkpoint_io);
            let session_key = session_key.clone();
            let background = Arc::new(BackgroundCheckpoint {
                store: store.clone(),
                session_key: session_key.clone(),
                registry: registry.clone(),
                runtime_generation,
                terminal_surface: terminal_surface.clone(),
                journal: checkpoint_journal.clone(),
                io: checkpoint_io.clone(),
            });
            CheckpointScheduler {
                dirty: self.checkpoint_dirty.clone(),
                session_key: session_key.clone(),
                flush: Arc::new(move || {
                    let _io = checkpoint_io.lock();
                    flush_incremental_checkpoint(
                        &store,
                        &session_key,
                        &registry,
                        runtime_generation,
                        &terminal_surface,
                        &checkpoint_journal,
                    )
                }),
                background,
            }
        });
        let runtime = AttachedTerminalRuntime {
            native_pty: backend_session.runtime,
            program_statuses: Arc::new(Mutex::new(TerminalProgramStatuses::new(
                runtime_generation.into(),
            ))),
            shell_observation: Default::default(),
            output: Some(backend_session.output),
            event_order: Arc::new(TerminalSurfaceEventOrder::default()),
            terminal_surface,
            checkpoint_scheduler,
            session_key,
            output_drained: Arc::new((Mutex::new(false), Condvar::new())),
            checkpoint_journal: Some(checkpoint_journal),
            checkpoint_store: Some(checkpoint_store),
            checkpoint_io: Some(checkpoint_io),
        };
        let mut runtimes = self.runtimes.lock();
        if runtimes.contains_key(&runtime_generation) {
            return Err(TerminalSurfaceGatewayError::InvalidOperation(format!(
                "PTY {runtime_generation} already exists"
            )));
        }
        runtimes.insert(runtime_generation, runtime);
        if let Some(checkpoint_scheduler) = runtimes
            .get(&runtime_generation)
            .and_then(|runtime| runtime.checkpoint_scheduler.clone())
        {
            checkpoint_scheduler.mark_dirty();
        }
        Ok(())
    }

    fn insert_surface(&self, surface: TerminalSurface) {
        #[cfg(any(test, feature = "test-support"))]
        self.test_output_orders
            .lock()
            .entry(surface.runtime_generation.value())
            .or_insert_with(|| Arc::new(TerminalSurfaceEventOrder::default()));
        let active_count = {
            let mut registry = self.registry.lock();
            registry.insert(surface);
            registry.len()
        };
        crate::infrastructure::telemetry::metrics::set_active_pty_count(active_count as u64);
    }

    fn start_output_reader(
        &self,
        runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let (
            output,
            event_order,
            terminal_surface,
            checkpoint_scheduler,
            session_key,
            output_drained,
            checkpoint_journal,
            native,
            shell_observation,
            program_statuses,
        ) = {
            let mut runtimes = self.runtimes.lock();
            let runtime = runtimes.get_mut(&runtime_generation).ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "PTY {} not found",
                    runtime_generation
                ))
            })?;
            let output = runtime.output.take().ok_or_else(|| {
                TerminalSurfaceGatewayError::InvalidOperation(format!(
                    "PTY {} output reader already started",
                    runtime_generation
                ))
            })?;
            (
                output,
                Arc::clone(&runtime.event_order),
                Arc::clone(&runtime.terminal_surface),
                runtime.checkpoint_scheduler.clone(),
                runtime.session_key.clone(),
                Arc::clone(&runtime.output_drained),
                runtime.checkpoint_journal.clone(),
                runtime.native_pty.clone(),
                runtime.shell_observation.clone(),
                runtime.program_statuses.clone(),
            )
        };
        let osc7 = native.osc7.clone();
        let observed_shell = Arc::clone(&shell_observation);
        let active_registry = self.registry.clone();
        let registry = self.registry.clone();
        let order = event_order.clone();
        let sink = self.event_sink.clone();
        crate::infrastructure::terminal::shell_observer::spawn(
            native.clone(),
            move || {
                active_registry
                    .lock()
                    .get(runtime_generation)
                    .is_some_and(|surface| !surface.process_state.is_exited())
            },
            move |observation| {
                publish_shell_observation(
                    observation,
                    &observed_shell,
                    &registry,
                    &order,
                    sink.as_deref(),
                    runtime_generation,
                )
            },
        );
        spawn_output_reader(
            output,
            TerminalOutputReaderContext {
                native_pty: native,
                event_sink: self.event_sink.clone(),
                event_order,
                registry: Arc::clone(&self.registry),
                runtime_generation,
                terminal_surface,
                checkpoint_scheduler,
                session_key,
                output_drained,
                checkpoint_journal,
                journal_enabled: self.journal_enabled,
                osc7,
                program_statuses,
                shell_observation,
                first_provider_byte_started_at: Instant::now(),
            },
        );
        Ok(())
    }

    fn snapshot(&self, runtime_generation: u64) -> Option<TerminalSurface> {
        #[cfg(any(test, feature = "test-support"))]
        self.snapshot_materialization_count
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.materialize_surface(runtime_generation)
    }

    fn with_output_order(&self, runtime_generation: u64, visit: &mut dyn FnMut()) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        {
            let before = self.before_output_order.lock().take();
            if let Some(before) = before {
                before();
            }
        }
        let order = self
            .runtimes
            .lock()
            .get(&runtime_generation)
            .map(|runtime| runtime.event_order.clone());
        #[cfg(any(test, feature = "test-support"))]
        let order = order.or_else(|| {
            self.test_output_orders
                .lock()
                .get(&runtime_generation)
                .cloned()
        });
        let Some(order) = order else {
            return false;
        };
        let _order = order.serialization.lock();
        #[cfg(any(test, feature = "test-support"))]
        if let Some(during) = self.during_output_order.lock().take() {
            during();
        }
        visit();
        drop(_order);
        #[cfg(any(test, feature = "test-support"))]
        {
            let after = self.after_output_order.lock().take();
            if let Some(after) = after {
                after();
            }
        }
        true
    }

    fn select_kill_targets_by_worktree(&self, worktree_path: &str) -> Vec<u64> {
        self.registry
            .lock()
            .select_kill_targets_by_worktree(worktree_path)
    }

    fn remove_surface(&self, runtime_generation: u64) -> Option<TerminalSurface> {
        self.runtimes.lock().remove(&runtime_generation);
        #[cfg(any(test, feature = "test-support"))]
        self.test_output_orders.lock().remove(&runtime_generation);
        let (removed, active_count, subscribed) = {
            let mut registry = self.registry.lock();
            let removed = registry.remove(runtime_generation);
            let subscribed = removed.as_ref().is_some_and(|_| {
                self.event_sink
                    .as_ref()
                    .is_some_and(|sink| sink.remove(runtime_generation))
            });
            (removed, registry.len(), subscribed)
        };
        if !subscribed {
            if let Some(surface) = &removed {
                self.input_ingress.lock().remove(&surface.session_key);
            }
        }
        crate::infrastructure::telemetry::metrics::set_active_pty_count(active_count as u64);
        removed
    }

    fn reserve_spawn_slot(
        &self,
        session_key: &str,
    ) -> Result<TerminalSurfaceSpawnReservation, TerminalSurfaceSpawnReservationError> {
        self.registry.lock().reserve_spawn_slot(session_key)
    }

    fn complete_spawn_slot(&self, reservation: &TerminalSurfaceSpawnReservation) {
        self.registry.lock().complete_spawn_slot(reservation);
        self.spawn_resolved.notify_all();
    }

    fn rollback_spawn_slot(&self, reservation: &TerminalSurfaceSpawnReservation) {
        self.registry.lock().rollback_spawn_slot(reservation);
        self.spawn_resolved.notify_all();
    }

    fn activate_input_attachment(&self, session_key: &str, attachment_id: &str) {
        self.input_ingress
            .lock()
            .activate(session_key, attachment_id);
    }

    fn deactivate_input_attachment(&self, session_key: &str, attachment_id: &str) {
        self.input_ingress
            .lock()
            .deactivate(session_key, attachment_id);
    }

    fn write_attached(
        &self,
        session_key: &str,
        attachment_id: &str,
        sequence: u64,
        data: &str,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let mut ingress = self.input_ingress.lock();
        let mut ready = match ingress.admit(session_key, attachment_id, sequence, data.to_string())
        {
            Ok(ready) => ready,
            Err(TerminalSurfaceInputIngressError::StaleAttachment) => {
                let cause = TerminalSurfaceInputUnavailableCause::StaleAttachment;
                let error = TerminalSurfaceGatewayError::InputUnavailable(cause);
                return Err(error);
            }
            Err(TerminalSurfaceInputIngressError::PendingCapacityExceeded) => {
                let cause = TerminalSurfaceInputUnavailableCause::PendingCapacityExceeded;
                let error = TerminalSurfaceGatewayError::InputUnavailable(cause);
                return Err(error);
            }
        };
        for index in 0..ready.len() {
            let result = self.write_runtime(session_key, &ready[index].data);
            if let Err(error) = result {
                let failed = ready.split_off(index);
                let _ = ingress.restore_failed(session_key, attachment_id, failed);
                return Err(error);
            }
        }
        Ok(())
    }

    fn wait_for_spawn_resolution(&self, session_key: &str) -> Option<TerminalSurfaceSummary> {
        let mut registry = self.registry.lock();
        loop {
            if let Some(surface) = registry.find_by_session_key(session_key) {
                return Some(surface.summary());
            }
            if !registry.is_spawn_reserved(session_key) {
                return None;
            }
            self.spawn_resolved.wait(&mut registry);
        }
    }

    fn write(&self, session_key: &str, data: &str) -> Result<(), TerminalSurfaceGatewayError> {
        self.write_runtime(session_key, data)
    }

    fn submit_paste(
        &self,
        session_key: &str,
        text: &str,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let text = text.to_owned();
        let runtimes = self.runtimes.lock();
        let mut registry = self.registry.lock();
        let paste = registry
            .submit_paste(session_key, text)
            .map_err(|error| match error {
                TerminalSurfacePasteError::WriteTarget(error) => {
                    write_target_error(session_key, error)
                }
                TerminalSurfacePasteError::HeldCapacityExceeded => {
                    TerminalSurfaceGatewayError::InputUnavailable(
                        TerminalSurfaceInputUnavailableCause::HeldPasteCapacityExceeded,
                    )
                }
            })?;
        if let Some(paste) = paste {
            let runtime = runtimes.get(&paste.runtime_generation()).ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "PTY {} not found",
                    paste.runtime_generation()
                ))
            })?;
            write_paste(&runtime.native_pty, paste)?;
        }
        Ok(())
    }

    fn resize(
        &self,
        session_key: &str,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalResizeOutcome, TerminalSurfaceGatewayError> {
        if rows == 0 || cols == 0 {
            return Ok(TerminalResizeOutcome::Unchanged);
        }
        let runtime_generation = self
            .runtime_generation_for_session_key(session_key)
            .ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "Terminal Surface not found for owner {session_key}"
                ))
            })?;
        let (
            native_pty,
            event_order,
            terminal_surface,
            checkpoint_scheduler,
            checkpoint_journal,
            session_key,
        ) = {
            let runtimes = self.runtimes.lock();
            let runtime = runtimes.get(&runtime_generation).ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "PTY {} not found",
                    runtime_generation
                ))
            })?;
            (
                runtime.native_pty.clone(),
                Arc::clone(&runtime.event_order),
                Arc::clone(&runtime.terminal_surface),
                runtime.checkpoint_scheduler.clone(),
                runtime.checkpoint_journal.clone(),
                runtime.session_key.clone(),
            )
        };
        let _serialization = event_order.serialization.lock();
        if terminal_surface.lock().size() == (cols, rows) {
            return Ok(TerminalResizeOutcome::Unchanged);
        }
        native_pty.resize(rows, cols).map_err(pty_failure)?;
        let sequence = {
            let mut terminal_surface = terminal_surface.lock();
            terminal_surface.resize(cols, rows);
            self.registry
                .lock()
                .record_resize(runtime_generation)
                .ok_or_else(|| {
                    TerminalSurfaceGatewayError::NotFound(format!(
                        "Terminal Surface for PTY {runtime_generation} not found"
                    ))
                })?
        };
        if let Some(checkpoint_scheduler) = checkpoint_scheduler {
            if let Some(journal) = checkpoint_journal {
                journal
                    .lock()
                    .record(NativeTerminalCheckpointRecord::Resize {
                        sequence,
                        cols,
                        rows,
                    })
                    .map_err(journal_failure)?;
            }
            checkpoint_scheduler.mark_dirty();
        }
        if let Some(event_sink) = self.event_sink.as_deref() {
            event_sink.publish(TerminalSurfaceOutputEvent::Resize {
                session_key,
                cols,
                rows,
                sequence,
            });
        }
        Ok(TerminalResizeOutcome::Resized)
    }

    fn request_runtime_stop(
        &self,
        runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        if let Some(summary) = self
            .registry
            .lock()
            .get(runtime_generation)
            .map(TerminalSurface::summary)
        {
            if let Some(sink) = &self.event_sink {
                sink.release_output(&summary.session_key);
            }
        }

        let native_pty = {
            let runtimes = self.runtimes.lock();
            let runtime = runtimes.get(&runtime_generation).ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "PTY {} not found",
                    runtime_generation
                ))
            })?;
            runtime.native_pty.clone()
        };
        native_pty.kill().map_err(pty_failure)
    }

    fn wait_runtime_output_drain(
        &self,
        runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        let (output_drained, native_pty) = self
            .runtimes
            .lock()
            .get(&runtime_generation)
            .map(|runtime| {
                (
                    Arc::clone(&runtime.output_drained),
                    runtime.native_pty.clone(),
                )
            })
            .ok_or_else(|| {
                TerminalSurfaceGatewayError::NotFound(format!(
                    "PTY {} not found",
                    runtime_generation
                ))
            })?;
        if wait_for_output_drain(&output_drained) {
            return Ok(());
        }
        let exited = self
            .registry
            .lock()
            .get(runtime_generation)
            .is_some_and(|surface| surface.process_state.is_exited());
        if exited {
            log::warn!(
                "PTY {runtime_generation} output drain timed out; the PTY is still held open"
            );
            return Ok(());
        }
        log::warn!("PTY {runtime_generation} did not exit after the stop request; force killing");
        native_pty.force_kill().map_err(pty_failure)?;
        if wait_for_output_drain(&output_drained) {
            return Ok(());
        }
        Err(io_failure(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("PTY {runtime_generation} did not exit after force kill"),
        )))
    }

    fn remove_runtime(&self, runtime_generation: u64) {
        self.runtimes.lock().remove(&runtime_generation);
    }

    fn flush_checkpoint(
        &self,
        session_key: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), crate::domain::failure::TechnicalFailure>>
                + Send
                + '_,
        >,
    > {
        let background = self
            .runtimes
            .lock()
            .values()
            .find(|runtime| runtime.session_key == session_key)
            .and_then(|runtime| runtime.checkpoint_scheduler.as_ref())
            .map(|scheduler| Arc::clone(&scheduler.background));
        Box::pin(async move {
            match background {
                Some(background) => background.flush().await.map_err(technical_failure),
                None => Ok(()),
            }
        })
    }

    fn flush_checkpoints(&self) -> Result<(), TerminalSurfaceGatewayError> {
        let targets = self
            .runtimes
            .lock()
            .values()
            .filter_map(|runtime| {
                Some((
                    runtime.checkpoint_scheduler.clone()?,
                    runtime.checkpoint_store.clone()?,
                    runtime.checkpoint_journal.clone()?,
                    runtime.checkpoint_io.clone()?,
                    Arc::clone(&runtime.terminal_surface),
                    runtime.session_key.clone(),
                ))
            })
            .collect::<Vec<_>>();
        for (scheduler, _, _, _, _, _) in &targets {
            scheduler.flush().map_err(checkpoint_work_failure)?;
        }
        for (_, store, journal, checkpoint_io, terminal_surface, session_key) in targets {
            let runtime_generation = self
                .runtime_generation_for_session_key(&session_key)
                .ok_or_else(|| {
                    TerminalSurfaceGatewayError::NotFound(format!(
                        "Terminal Surface not found for owner {session_key}"
                    ))
                })?;
            let _io = checkpoint_io.lock();
            compact_checkpoint(
                &store,
                &session_key,
                &self.registry,
                runtime_generation,
                &terminal_surface,
                &journal,
            )
            .map_err(checkpoint_work_failure)?;
        }
        Ok(())
    }
}

fn io_failure(error: std::io::Error) -> TerminalSurfaceGatewayError {
    TerminalSurfaceGatewayError::Technical(error.into())
}
fn pty_failure(
    error: crate::infrastructure::terminal::native_pty::NativePtyError,
) -> TerminalSurfaceGatewayError {
    io_failure(std::io::Error::new(error.kind, error.message))
}
fn journal_failure(message: String) -> TerminalSurfaceGatewayError {
    TerminalSurfaceGatewayError::Technical(crate::domain::failure::TechnicalFailure {
        nature: crate::domain::failure::TechnicalFailureNature::Other,
        message,
    })
}
fn checkpoint_target_missing(message: String) -> WorkFailure {
    WorkFailure {
        kind: crate::usecase::failure::Failure::Business(
            crate::usecase::failure::BusinessFailure::Other,
        ),
        message,
    }
}

fn checkpoint_work_failure(error: WorkFailure) -> TerminalSurfaceGatewayError {
    match error.kind {
        crate::usecase::failure::Failure::Business(_) => {
            TerminalSurfaceGatewayError::NotFound(error.message)
        }
        crate::usecase::failure::Failure::Technical(nature) => {
            TerminalSurfaceGatewayError::Technical(crate::domain::failure::TechnicalFailure {
                nature,
                message: error.message,
            })
        }
    }
}

#[cfg(test)]
#[path = "runtime_gateway_impl_test.rs"]
mod runtime_gateway_impl_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "runtime_gateway_test_support.rs"]
pub(crate) mod test_support;
