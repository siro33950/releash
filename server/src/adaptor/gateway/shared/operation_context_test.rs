use crate::common::operation_context::OperationStopped;
use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};

#[test]
fn test_停止理由_技術的な失敗の性質とメッセージを保持する() {
    // Given
    for (stopped, nature) in [
        (OperationStopped::Expired, TechnicalFailureNature::TimedOut),
        (
            OperationStopped::Cancelled,
            TechnicalFailureNature::Cancelled,
        ),
    ] {
        // When
        let failure = TechnicalFailure::from(stopped);

        // Then
        assert_eq!(failure.nature, nature);
        assert_eq!(failure.message, stopped.to_string());
    }
}

#[test]
fn test_taskの失敗_取り消しとpanicの性質を区別する() {
    // Given
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let (release, wait) = std::sync::mpsc::channel();
    let occupying = crate::common::operation_context::spawn_blocking(move || wait.recv().unwrap());
    let task = crate::common::operation_context::spawn_blocking(|| ());
    task.abort();
    release.send(()).unwrap();
    runtime.block_on(occupying).unwrap();
    let cancelled = runtime.block_on(task).unwrap_err();
    let panicked = runtime
        .block_on(crate::common::operation_context::spawn_blocking(|| {
            std::panic::resume_unwind(Box::new("task failed"))
        }))
        .unwrap_err();
    // When / Then
    for (error, nature) in [
        (cancelled, TechnicalFailureNature::Cancelled),
        (panicked, TechnicalFailureNature::Other),
    ] {
        let message = error.to_string();
        let failure = TechnicalFailure::from(error);
        assert_eq!(failure.nature, nature);
        assert_eq!(failure.message, message);
    }
}

#[test]
fn test_managed_worktree停止_runtime境界で分類を保持する() {
    use crate::domain::workflow::{WorkflowError, WorkflowTechnicalFailure};
    // Given
    for stopped in [OperationStopped::Expired, OperationStopped::Cancelled] {
        // When
        let error = WorkflowError::from(stopped);
        // Then
        assert!(
            matches!(error, WorkflowError::Technical(WorkflowTechnicalFailure::Failure(ref actual)) if *actual == TechnicalFailure::from(stopped))
        );
        assert_eq!(error.to_string(), stopped.to_string());
    }
}
