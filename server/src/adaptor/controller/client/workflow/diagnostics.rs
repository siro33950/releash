use crate::adaptor::presenter::error::AppError;

use crate::adaptor::controller::state::AppState;

pub(crate) async fn diagnose_workflow_directory_shared(
    state: &AppState,
    dir: Option<String>,
) -> Result<crate::usecase::workflow::diagnostic_dto::DiagnosticReport, AppError> {
    let target = diagnostics_target(dir).map_err(AppError::from_failure)?;
    let usecase = state.workflow_usecase.clone();
    crate::adaptor::controller::client::worktree_mutation::spawn_blocking(move || {
        usecase.diagnose_all(target).map_err(AppError::from_failure)
    })
    .await
    .map_err(|error| {
        AppError::from_failure(crate::domain::failure::TechnicalFailure::from(error))
    })?
}

fn diagnostics_target(
    dir: Option<String>,
) -> Result<
    crate::usecase::workflow::WorkflowDiagnosticsTarget,
    crate::domain::workflow::WorkflowError,
> {
    use crate::domain::workflow::DiagnosticsDirectory;
    use crate::usecase::workflow::WorkflowDiagnosticsTarget;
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
