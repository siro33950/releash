use super::*;
use crate::domain::workflow::WorkflowError;
use std::sync::atomic::{AtomicUsize, Ordering};
#[tokio::test]
async fn control_plane_conflict_is_retried_until_the_operation_converges() {
    let attempts = AtomicUsize::new(0);

    let result = retry_control_plane_conflicts(
        &crate::usecase::test_helpers::retry::test_retrying(),
        "test",
        || async {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(WorkflowError::Conflict("stale workflow head".to_string()))
            } else {
                Ok("committed")
            }
        },
    )
    .await;

    assert_eq!(result.unwrap(), "committed");
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_競合再試行_4回を超えて収束する() {
    let attempts = AtomicUsize::new(0);

    let result = retry_control_plane_conflicts(
        &crate::usecase::test_helpers::retry::test_retrying(),
        "test",
        || async {
            if attempts.fetch_add(1, Ordering::SeqCst) < 5 {
                Err(WorkflowError::Conflict("stale workflow head".to_string()))
            } else {
                Ok(())
            }
        },
    )
    .await;

    assert!(result.is_ok());
    assert_eq!(attempts.load(Ordering::SeqCst), 6);
}

#[tokio::test]
async fn test_実行指示_有効な定義を開始し不正な名前やcontractを拒否する() {
    // Given
    let runtime =
        crate::usecase::workflow::runtime_command::runtime_command_tests::tests::test_runtime();
    let repo = tempfile::tempdir().unwrap();
    git2::Repository::init(repo.path()).unwrap();
    let mut command = StartExecutionCommand {
        workflow_name: "wf".into(),
        worktree_path: repo.path().to_str().unwrap().into(),
        request: None,
    };
    // When / Then
    runtime.start_execution(command.clone()).await.unwrap();
    command.workflow_name = "bad name!".into();
    assert!(matches!(
        runtime.start_execution(command).await,
        Err(WorkflowError::Validation(_))
    ));
    let submit = SubmitOutputCommand {
        node_execution_id: "node-execution-1".into(),
        artifact: Some(SubmitOutputArtifact {
            contract: " ".into(),
            value: crate::domain::workflow::WorkflowValue::Object(Default::default()),
        }),
    };
    assert!(matches!(
        runtime.submit_output(submit).await,
        Err(WorkflowError::Validation(_))
    ));
}

#[tokio::test]
pub async fn test_runtime再試行_競合だけを上限まで再実行する() {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;
    for (conflicts, storage_error) in [(0, false), (1, false), (4, false), (0, true)] {
        // Given
        let calls = AtomicUsize::new(0);
        // When
        let result = crate::usecase::workflow::command::retry_control_plane_conflicts(
            crate::test_support::retry::shared(),
            "test",
            || async {
                let attempt = calls.fetch_add(1, Ordering::SeqCst);
                if storage_error {
                    Err(crate::domain::workflow::WorkflowError::technical(
                        "unavailable",
                    ))
                } else if attempt < conflicts {
                    Err(crate::domain::workflow::WorkflowError::Conflict(
                        "advanced".into(),
                    ))
                } else {
                    Ok(())
                }
            },
        )
        .await;
        // Then
        assert_eq!(calls.load(Ordering::SeqCst), (conflicts + 1));
        assert_eq!(result.is_ok(), !storage_error);
    }
}
