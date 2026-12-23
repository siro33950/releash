use crate::adaptor::presenter::error::AppError;

use crate::adaptor::controller::state::AppState;

pub(crate) async fn diagnose_workflow_directory_shared(
    state: &AppState,
    dir: Option<String>,
) -> Result<crate::domain::workflow::value_objects::diagnostic::DiagnosticReport, AppError> {
    let target = diagnostics_target(dir).map_err(AppError::from_failure)?;
    state
        .workflow_usecase
        .diagnose_all(target)
        .await
        .map_err(AppError::from_failure)
}

fn diagnostics_target(
    dir: Option<String>,
) -> Result<
    crate::domain::workflow::WorkflowDiagnosticsTarget,
    crate::domain::workflow::WorkflowError,
> {
    use crate::domain::workflow::{DiagnosticsDirectory, WorkflowDiagnosticsTarget};
    match dir {
        None => Ok(WorkflowDiagnosticsTarget::AppliedConfigDirectory),
        Some(dir) => {
            DiagnosticsDirectory::new(dir.into()).map(WorkflowDiagnosticsTarget::Directory)
        }
    }
}

#[cfg(test)]
#[path = "diagnostics_test.rs"]
mod diagnostics_tests;
