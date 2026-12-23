use crate::adaptor::controller::state::AppState;
use crate::adaptor::presenter::error::AppError;

pub(crate) async fn open_facet_in_editor_shared(
    state: &AppState,
    path: String,
) -> Result<(), AppError> {
    state
        .workflow_usecase
        .open_facet_in_editor(&path)
        .await
        .map_err(AppError::from_failure)
}
