use crate::domain::workspace_state::value_objects::{WorkspaceLayoutState, WorkspaceTabsState};
use crate::domain::workspace_state::WorkspaceStateKey;
use crate::domain::workspace_state::{
    WorkspaceState, WorkspaceStateError, WorkspaceStateRepository,
};
use parking_lot::Mutex;

#[derive(Default)]
pub(super) struct Store {
    pub(super) conflict_returned: tokio::sync::Notify,
    pub(super) save_failure: Option<crate::domain::failure::TechnicalFailure>,
    pub(super) fail: bool,
    pub(super) readable: bool,
    pub(super) missing_files: Vec<String>,
    pub(super) conflict: bool,
    pub(super) conflicts_remaining: Mutex<usize>,
    pub(super) reads: std::sync::atomic::AtomicUsize,
    pub(super) retry_previous: Option<WorkspaceState>,
    pub(super) previous: Option<WorkspaceState>,
    pub(super) saved: Mutex<Vec<WorkspaceState>>,
    pub(super) calls: Mutex<Vec<String>>,
}
impl Store {
    fn should_conflict(&self) -> bool {
        let mut remaining = self.conflicts_remaining.lock();
        let conflict = if *remaining > 0 {
            *remaining -= 1;
            true
        } else {
            self.conflict
        };
        if conflict {
            self.conflict_returned.notify_one();
        }
        conflict
    }
}
#[async_trait::async_trait]
impl WorkspaceStateRepository for Store {
    async fn load_repository_group(&self, _: &str) -> Result<bool, WorkspaceStateError> {
        Ok(false)
    }
    async fn read_repository_group(
        &self,
        _: &str,
    ) -> Result<(crate::domain::local_event::StreamVersion, bool), WorkspaceStateError> {
        crate::common::operation_context::check()?;
        let read = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok((
            crate::domain::local_event::StreamVersion::new(read as i64).unwrap(),
            false,
        ))
    }
    async fn save_repository_group(
        &self,
        path: &str,
        collapsed: bool,
        expected: crate::domain::local_event::StreamVersion,
    ) -> Result<(), WorkspaceStateError> {
        assert_eq!(
            expected.value() + 1,
            self.reads.load(std::sync::atomic::Ordering::SeqCst) as i64
        );
        self.calls.lock().push(format!("group:{path}:{collapsed}"));
        if self.should_conflict() {
            return Err(WorkspaceStateError::VersionConflict);
        }
        if let Some(failure) = &self.save_failure {
            return Err(WorkspaceStateError::Technical(failure.clone()));
        }
        if self.fail {
            Err(WorkspaceStateError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "failed".into(),
                },
            ))
        } else {
            Ok(())
        }
    }

    async fn read(
        &self,
        _: &str,
    ) -> Result<
        (
            crate::domain::local_event::StreamVersion,
            Option<WorkspaceState>,
        ),
        WorkspaceStateError,
    > {
        crate::common::operation_context::check()?;
        if self.readable {
            Ok((
                crate::domain::local_event::StreamVersion::new(
                    self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) as i64,
                )
                .unwrap(),
                if self.saved.lock().is_empty() {
                    self.previous.clone()
                } else {
                    self.retry_previous
                        .clone()
                        .or_else(|| self.saved.lock().last().cloned())
                },
            ))
        } else {
            Err(WorkspaceStateError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "unreadable".into(),
                },
            ))
        }
    }
    async fn filter_missing_files(
        &self,
        state: WorkspaceState,
        _: &str,
    ) -> Result<WorkspaceState, WorkspaceStateError> {
        Ok(
            crate::domain::workspace_state::services::filter_missing_files(state, |path| {
                !self.missing_files.iter().any(|missing| missing == path)
            }),
        )
    }
    async fn save(
        &self,
        name: &str,
        state: WorkspaceState,
        expected: crate::domain::local_event::StreamVersion,
    ) -> Result<crate::domain::local_event::StreamVersion, WorkspaceStateError> {
        assert_eq!(
            expected.value() + 1,
            self.reads.load(std::sync::atomic::Ordering::SeqCst) as i64
        );
        self.calls.lock().push(format!("save:{name}"));
        self.saved.lock().push(state);
        if self.should_conflict() {
            return Err(WorkspaceStateError::VersionConflict);
        }
        if let Some(failure) = &self.save_failure {
            return Err(WorkspaceStateError::Technical(failure.clone()));
        }
        if self.fail {
            Err(WorkspaceStateError::Technical(
                crate::domain::failure::TechnicalFailure {
                    nature: crate::domain::failure::TechnicalFailureNature::Other,
                    message: "failed".into(),
                },
            ))
        } else {
            Ok(crate::domain::local_event::StreamVersion::new(expected.value() + 1).unwrap())
        }
    }
    async fn states(
        &self,
    ) -> Result<
        Vec<(WorkspaceStateKey, crate::domain::local_event::StreamVersion)>,
        WorkspaceStateError,
    > {
        unreachable!()
    }
    async fn invalidate(
        &self,
        _: &WorkspaceStateKey,
        _: crate::domain::local_event::StreamVersion,
    ) -> Result<bool, WorkspaceStateError> {
        unreachable!()
    }
}

pub(super) fn state_with_panes() -> WorkspaceState {
    WorkspaceState {
        panes: Some(
            crate::domain::workspace_state::value_objects::pane_layout::PaneLayout::pane(
                "previous".into(),
                vec![],
                None,
            )
            .unwrap(),
        ),
        version: 1,
        tabs: Some(WorkspaceTabsState { editors: vec![] }),
        layout: Some(WorkspaceLayoutState {
            center_tab: "editor".into(),
            active_view: "git".into(),
            left_nav_collapsed: false,
            right_collapsed: false,
            right_bottom_collapsed: false,
        }),
    }
}
