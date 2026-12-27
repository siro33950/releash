use super::*;

pub fn attach_checkpoint(
    gateway: &TerminalSurfaceRuntimeGatewayFor,
    runtime_generation: u64,
    store: TerminalCheckpointFileStore,
    journal: Arc<Mutex<IncrementalCheckpointJournal>>,
    background_flush: bool,
) {
    let io = Arc::new(Mutex::new(()));
    let mut runtimes = gateway.runtimes.lock();
    let runtime = runtimes.get_mut(&runtime_generation).unwrap();
    let background = Arc::new(BackgroundCheckpoint {
        store: store.clone(),
        session_key: runtime.session_key.clone(),
        registry: gateway.registry.clone(),
        runtime_generation,
        terminal_surface: runtime.terminal_surface.clone(),
        journal: journal.clone(),
        io: io.clone(),
    });
    let flush = background.clone();
    runtime.checkpoint_scheduler = Some(CheckpointScheduler {
        dirty: Arc::new(|_| {}),
        session_key: runtime.session_key.clone(),
        flush: Arc::new(move || {
            if background_flush {
                futures_executor::block_on(flush.flush())
            } else {
                Ok(())
            }
        }),
        background,
    });
    runtime.checkpoint_store = Some(store);
    runtime.checkpoint_journal = Some(journal);
    runtime.checkpoint_io = Some(io);
}

pub fn remove_checkpoint_target(
    gateway: &TerminalSurfaceRuntimeGatewayFor,
    runtime_generation: u64,
) {
    gateway.registry.lock().remove(runtime_generation);
}

#[cfg(feature = "test-support")]
#[derive(Clone)]
pub struct BackgroundCheckpointFixture(Arc<BackgroundCheckpoint>);

#[cfg(feature = "test-support")]
impl BackgroundCheckpointFixture {
    pub fn new(
        store: TerminalCheckpointFileStore,
        session_key: String,
        runtime_generation: u64,
        terminal_surface: Arc<Mutex<NativeTerminalEmulator>>,
        journal: Arc<Mutex<IncrementalCheckpointJournal>>,
    ) -> Self {
        Self(Arc::new(BackgroundCheckpoint {
            store,
            session_key,
            registry: Arc::new(Mutex::new(TerminalSurfaceRegistry::default())),
            runtime_generation,
            terminal_surface,
            journal,
            io: Arc::new(Mutex::new(())),
        }))
    }

    pub fn io_available(&self) -> bool {
        self.0.io.try_lock().is_some()
    }

    pub async fn flush(&self) -> Result<(), WorkFailure> {
        self.0.flush().await
    }
}
