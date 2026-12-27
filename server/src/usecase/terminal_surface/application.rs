use crate::domain::terminal_surface::gateway::TerminalResizeOutcome;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};

use crate::domain::terminal_surface::entities::{
    TerminalSurface, TerminalSurfaceMutationRejected, TerminalSurfaceRuntimeLifecycle,
    TerminalSurfaceSummary,
};
use crate::domain::terminal_surface::gateway::{
    TerminalSurfaceEventSource, TerminalSurfaceGateway,
};
use crate::domain::terminal_surface::{TerminalProcessLaunch, TerminalSurfaceOwner};
use crate::usecase::terminal_surface::error::UsecaseError;
use crate::usecase::terminal_surface::output::TerminalSurfaceOutputControl;
use crate::usecase::terminal_surface::spawn_usecase::GetOrSpawnTerminalOutcome;

#[derive(Clone)]
pub struct TerminalSurfaceApplication {
    config: Arc<dyn crate::domain::app_config::AppConfigRepository>,
    performance: Arc<dyn crate::usecase::telemetry::PerformanceOutput>,
    gateway: Arc<dyn TerminalSurfaceGateway + Send + Sync>,
    event_source: Arc<dyn TerminalSurfaceEventSource>,
    output: Arc<dyn TerminalSurfaceOutputControl>,
    runtime_lifecycle: Arc<RwLock<TerminalSurfaceRuntimeLifecycle>>,
    resize_tails: Arc<Mutex<HashMap<String, std::sync::mpsc::Receiver<()>>>>,
}

struct TerminalSurfaceResizeCompletion {
    application: TerminalSurfaceApplication,
    session_key: String,
    done: Option<std::sync::mpsc::Sender<()>>,
}

impl Drop for TerminalSurfaceResizeCompletion {
    fn drop(&mut self) {
        drop(self.done.take());
        let mut tails = self.application.resize_tails.lock().unwrap();
        if tails.get(&self.session_key).is_some_and(|tail| {
            matches!(
                tail.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Disconnected)
            )
        }) {
            tails.remove(&self.session_key);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OwnedTerminalSummaryLookup {
    Found(TerminalSurfaceSummary),
    Absent,
    OwnerMismatch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceStreamItem {
    Status {
        session_key: String,
        state: crate::domain::terminal_surface::TerminalShellState,
        sequence: u64,
    },
    Snapshot(TerminalSurfaceSnapshotDto),
    Output {
        session_key: String,
        data: Arc<str>,
        sequence: u64,
    },
    Resize {
        session_key: String,
        cols: u16,
        rows: u16,
        sequence: u64,
    },
    Exit {
        state: crate::domain::terminal_surface::TerminalShellState,
        session_key: String,
        exit_code: Option<i32>,
        sequence: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSurfaceSnapshotDto {
    pub shell_state: Option<crate::domain::terminal_surface::TerminalShellState>,
    pub session_key: String,
    pub replay: String,
    pub sequence: u64,
    pub cols: u16,
    pub rows: u16,
    pub is_exited: bool,
    pub exit_code: Option<i32>,
    pub label: Option<String>,
}

impl From<TerminalSurface> for TerminalSurfaceSnapshotDto {
    fn from(surface: TerminalSurface) -> Self {
        Self {
            shell_state: None,
            session_key: surface.session_key,
            replay: surface.checkpoint.replay,
            sequence: surface.checkpoint.sequence,
            cols: surface.checkpoint.cols,
            rows: surface.checkpoint.rows,
            is_exited: surface.process_state.is_exited(),
            exit_code: surface.process_state.exit_code(),
            label: surface.label,
        }
    }
}

impl TerminalSurfaceApplication {
    fn mutation_rejected(_: TerminalSurfaceMutationRejected) -> UsecaseError {
        UsecaseError::InvalidOperation("Terminal Surface runtime is shutting down".to_string())
    }

    pub fn new(
        performance: Arc<dyn crate::usecase::telemetry::PerformanceOutput>,
        gateway: Arc<dyn TerminalSurfaceGateway + Send + Sync>,
        event_source: Arc<dyn TerminalSurfaceEventSource>,
        output: Arc<dyn TerminalSurfaceOutputControl>,
        config: Arc<dyn crate::domain::app_config::AppConfigRepository>,
    ) -> Self {
        Self {
            config,
            performance,
            gateway,
            output,
            event_source,
            resize_tails: Arc::new(Mutex::new(HashMap::new())),
            runtime_lifecycle: Arc::new(RwLock::new(TerminalSurfaceRuntimeLifecycle::new(
                "application-process".to_string(),
            ))),
        }
    }

    fn admit_mutation(
        &self,
    ) -> Result<RwLockReadGuard<'_, TerminalSurfaceRuntimeLifecycle>, UsecaseError> {
        let lifecycle = self
            .runtime_lifecycle
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lifecycle
            .admit_mutation()
            .map_err(Self::mutation_rejected)?;
        Ok(lifecycle)
    }

    pub(crate) fn connect_state(
        &self,
        sink: Arc<dyn crate::usecase::terminal_surface::output::TerminalSurfaceStateSink>,
    ) -> Result<(), UsecaseError> {
        self.output.set_state_sink(sink)
    }

    pub(crate) fn with_output_order(
        &self,
        runtime_generation: u64,
        visit: &mut dyn FnMut(),
    ) -> bool {
        self.gateway.with_output_order(runtime_generation, visit)
    }

    pub(crate) fn visit_snapshot(
        &self,
        owner: &TerminalSurfaceOwner,
        visit: &mut dyn FnMut(TerminalSurface),
    ) -> Result<(), UsecaseError> {
        let summary = self.owned_summary(owner)?;
        if self
            .gateway
            .visit_snapshot(summary.runtime_generation.value(), visit)
        {
            Ok(())
        } else {
            Err(UsecaseError::NotFound(
                "Terminal snapshot unavailable".into(),
            ))
        }
    }

    pub(crate) fn subscribe_output(
        &self,
        owner: &TerminalSurfaceOwner,
        client: &str,
        input_id: &str,
        units: Option<usize>,
    ) {
        if let Some(units) = units {
            self.output
                .subscribe_output(&owner.stable_key(), client, units);
        }
        self.gateway
            .activate_input_attachment(&owner.stable_key(), input_id);
    }

    pub(crate) fn unsubscribe_output(
        &self,
        owner: &TerminalSurfaceOwner,
        client: &str,
        input_id: &str,
        last: bool,
    ) {
        if last {
            self.output.unsubscribe_output(&owner.stable_key(), client);
        }
        self.gateway
            .deactivate_input_attachment(&owner.stable_key(), input_id);
    }

    pub(crate) fn reset_output(&self, owner: &TerminalSurfaceOwner, client: &str) {
        self.output.subscribe_output(&owner.stable_key(), client, 0);
    }

    pub(crate) fn processed_output(
        &self,
        owner: &TerminalSurfaceOwner,
        client: &str,
        units: usize,
    ) {
        self.output
            .processed_output(&owner.stable_key(), client, units);
    }

    pub(crate) fn summaries(&self) -> Vec<TerminalSurfaceSummary> {
        self.gateway.list_summaries()
    }

    pub(crate) fn subscribe_events(
        &self,
    ) -> crate::domain::terminal_surface::gateway::TerminalSurfaceEventStream {
        self.event_source.subscribe()
    }

    /// registryのsummaryだけで答える読み取り。scrollback全量のreplay再構築
    /// （emulator/registryロック保持のsnapshot materialization）を伴わない。
    pub(crate) fn find_owned_summary(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> OwnedTerminalSummaryLookup {
        let Some(summary) = self
            .gateway
            .find_summary_by_session_key(&owner.stable_key())
        else {
            return OwnedTerminalSummaryLookup::Absent;
        };
        if &summary.owner != owner {
            return OwnedTerminalSummaryLookup::OwnerMismatch;
        }
        OwnedTerminalSummaryLookup::Found(summary)
    }

    fn owned_summary(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<TerminalSurfaceSummary, UsecaseError> {
        match self.find_owned_summary(owner) {
            OwnedTerminalSummaryLookup::Found(summary) => Ok(summary),
            OwnedTerminalSummaryLookup::Absent | OwnedTerminalSummaryLookup::OwnerMismatch => {
                Err(UsecaseError::NotFound(format!(
                    "Terminal Surface not found for owner {}",
                    owner.stable_key()
                )))
            }
        }
    }

    pub(crate) fn shell_state(
        &self,
        generation: u64,
    ) -> Option<crate::domain::terminal_surface::TerminalShellState> {
        self.gateway.shell_state(generation)
    }

    /// 世代 `generation` のプロセスが、いま Terminal に知らせている状態の記録を返す
    /// （`TerminalSurfaceGateway::program_statuses`）。
    pub(crate) fn program_statuses(
        &self,
        generation: u64,
    ) -> Option<crate::domain::terminal_surface::entities::TerminalProgramStatuses> {
        self.gateway.program_statuses(generation)
    }

    /// 世代 `generation` のプロセスが、いま Terminal に知らせている状態の記録の版を返す
    /// （`TerminalSurfaceGateway::program_statuses_version`）。記録の本体は複製しない。
    pub(crate) fn program_statuses_version(
        &self,
        generation: u64,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        self.gateway.program_statuses_version(generation)
    }

    pub(crate) fn get_summary(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<TerminalSurfaceSummary, UsecaseError> {
        self.owned_summary(owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn get(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<TerminalSurface, UsecaseError> {
        let session_key = owner.stable_key();
        let registered_surface = self.owned_summary(owner)?;
        self.gateway
            .snapshot(registered_surface.runtime_generation.value())
            .ok_or_else(|| {
                UsecaseError::NotFound(format!(
                    "Terminal Surface not found for owner {session_key}"
                ))
            })
    }

    pub(crate) fn get_or_spawn(
        &self,
        rows: u16,
        cols: u16,
        cwd: Option<String>,
        owner: TerminalSurfaceOwner,
        label: Option<String>,
    ) -> Result<GetOrSpawnTerminalOutcome, UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::spawn_usecase::get_or_spawn_with_config(
            self.performance.as_ref(),
            self.gateway.as_ref(),
            self.output.as_ref(),
            rows,
            cols,
            cwd,
            owner,
            label,
            self.config.as_ref(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn get_or_spawn_process(
        &self,
        rows: u16,
        cols: u16,
        cwd: Option<String>,
        owner: TerminalSurfaceOwner,
        label: Option<String>,
        process: TerminalProcessLaunch,
    ) -> Result<GetOrSpawnTerminalOutcome, UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::spawn_usecase::get_or_spawn_with_process(
            self.performance.as_ref(),
            self.gateway.as_ref(),
            self.output.as_ref(),
            rows,
            cols,
            cwd,
            owner,
            label,
            process,
        )
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn write(
        &self,
        owner: &TerminalSurfaceOwner,
        data: &str,
    ) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::io_usecase::write(self.gateway.as_ref(), owner, data)
    }

    /// `owner` の Terminal の中のプログラムへ、`text` を一つの貼り付けとして書き、Enter で確定する。
    ///
    /// プログラムが貼り付けを受け付けていれば、すぐに書く。まだなら預かり、受け付けた時点で書く
    /// （`TerminalSurfaceGateway::submit_paste`）。
    pub(crate) fn submit_paste(
        &self,
        owner: &TerminalSurfaceOwner,
        text: &str,
    ) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::io_usecase::submit_paste(self.gateway.as_ref(), owner, text)
    }

    pub(crate) fn write_attached(
        &self,
        owner: &TerminalSurfaceOwner,
        attachment_id: &str,
        sequence: u64,
        data: &str,
    ) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        self.gateway
            .write_attached(&owner.stable_key(), attachment_id, sequence, data)
            .map_err(UsecaseError::from)
    }

    pub(crate) fn write_paths(
        &self,
        owner: &TerminalSurfaceOwner,
        paths: &[String],
    ) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::io_usecase::write_paths(self.gateway.as_ref(), owner, paths)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn resize(
        &self,
        owner: &TerminalSurfaceOwner,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalResizeOutcome, UsecaseError> {
        self.prepare_resize(owner.clone(), rows, cols)()
    }

    pub(crate) fn prepare_resize(
        &self,
        owner: TerminalSurfaceOwner,
        rows: u16,
        cols: u16,
    ) -> impl FnOnce() -> Result<TerminalResizeOutcome, UsecaseError> + Send + 'static {
        let (done, next) = std::sync::mpsc::channel();
        let previous = self
            .resize_tails
            .lock()
            .unwrap()
            .insert(owner.stable_key(), next);
        let application = self.clone();
        let completion = TerminalSurfaceResizeCompletion {
            application: application.clone(),
            session_key: owner.stable_key(),
            done: Some(done),
        };
        move || {
            let _completion = completion;
            if let Some(previous) = previous {
                let _ = previous.recv();
            }
            let _admission = application.admit_mutation()?;
            super::io_usecase::resize(application.gateway.as_ref(), &owner, rows, cols)
        }
    }

    pub(crate) fn kill(&self, owner: &TerminalSurfaceOwner) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::lifecycle_usecase::kill(self.gateway.as_ref(), owner)
    }

    pub(crate) fn stop_preserving_checkpoint(
        &self,
        owner: &TerminalSurfaceOwner,
    ) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::lifecycle_usecase::stop_preserving_checkpoint(self.gateway.as_ref(), owner)
    }

    pub(crate) fn delete_surface(&self, owner: &TerminalSurfaceOwner) -> Result<(), UsecaseError> {
        let _admission = self.admit_mutation()?;
        super::lifecycle_usecase::delete(self.gateway.as_ref(), owner)
    }

    pub(crate) fn shutdown(&self) -> Result<(), UsecaseError> {
        let mut lifecycle = self
            .runtime_lifecycle
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        lifecycle.begin_shutdown();

        let surfaces = self.gateway.list_summaries();
        let mut drain_targets = Vec::with_capacity(surfaces.len());
        let mut first_error = None;
        for surface in surfaces {
            let runtime_generation = surface.runtime_generation.value();
            if surface.process_state.is_exited() {
                drain_targets.push(runtime_generation);
                continue;
            }
            match self.gateway.request_runtime_stop(runtime_generation) {
                Ok(()) => drain_targets.push(runtime_generation),
                Err(error) => {
                    log::error!(
                        "application shutdown: terminal {runtime_generation} stop failed: {error}"
                    );
                    first_error.get_or_insert(error);
                }
            }
        }
        for runtime_generation in drain_targets {
            if let Err(error) = self.gateway.wait_runtime_output_drain(runtime_generation) {
                log::error!(
                    "application shutdown: terminal {runtime_generation} drain failed: {error}"
                );
                first_error.get_or_insert(error);
            }
        }
        if let Err(error) = self.gateway.flush_checkpoints() {
            log::error!("application shutdown: terminal checkpoint flush failed: {error}");
            first_error.get_or_insert(error);
        }
        match first_error {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    pub(crate) async fn flush_checkpoint(
        &self,
        session_key: &str,
    ) -> Result<(), crate::usecase::failure::WorkFailure> {
        self.gateway
            .flush_checkpoint(session_key)
            .await
            .map_err(Into::into)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn flush_checkpoints(&self) -> Result<(), UsecaseError> {
        self.gateway.flush_checkpoints().map_err(UsecaseError::from)
    }

    pub(crate) fn kill_by_worktree(&self, worktree_path: &str) -> Vec<u64> {
        let Ok(_admission) = self.admit_mutation() else {
            return Vec::new();
        };
        super::lifecycle_usecase::kill_by_worktree(self.gateway.as_ref(), worktree_path)
    }
}

#[cfg(test)]
#[path = "application_test.rs"]
mod application_tests;
