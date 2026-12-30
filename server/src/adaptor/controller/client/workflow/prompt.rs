use crate::adaptor::controller::state::AppState;
use crate::adaptor::presenter::error::AppError;

pub(crate) async fn open_prompt_in_editor_shared(
    state: &AppState,
    worktree: Option<String>,
    path: String,
) -> Result<(), AppError> {
    state
        .workflow_usecase
        .open_prompt_in_editor(worktree.as_deref(), &path)
        .await
        .map_err(AppError::from_failure)
}
