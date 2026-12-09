use super::*;

#[test]
fn test_workflow変換は記録先の版競合を保持する() {
    let conflict = WorkflowError::Conflict("head advanced".into());
    for source in [
        crate::domain::failure::StorageFailure::from(conflict),
        crate::domain::failure::StorageFailure::from(
            crate::domain::local_event::CommitBatchError::TreeHeadConflict,
        ),
    ] {
        let error = workflow_storage_error(source, "creation failed");
        assert!(error.is_version_conflict());
    }
}
