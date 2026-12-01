use super::*;
use crate::usecase::workflow::test_helpers::startup::*;
use std::sync::{Arc, Mutex};
#[tokio::test]
async fn test_実行木の再開_呼び出しごとに対象の木を再開する() {
    // Given
    let startup = Arc::new(Startup {
        calls: Mutex::new(Vec::new()),
        failure: None,
        conflict: false,
        temporary: false,
    });
    let usecase = WorkflowStartupUsecase::new(startup.clone(), startup.clone());
    // When
    usecase.recover_tree("first").await.unwrap();
    usecase.recover_tree("first").await.unwrap();
    usecase.recover_tree("first").await.unwrap();
    // Then
    assert_eq!(
        *startup.calls.lock().unwrap(),
        ["reconcile:first", "reconcile:first", "reconcile:first",]
    );
}
