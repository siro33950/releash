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
    let usecase = WorkflowStartupUsecase::new(startup.clone(), progress(startup.clone()));
    // When
    usecase.recover_tree(FIRST).await.unwrap();
    usecase.recover_tree(FIRST).await.unwrap();
    usecase.recover_tree(FIRST).await.unwrap();
    // Then
    assert_eq!(
        *startup.calls.lock().unwrap(),
        vec![format!("reconcile:{FIRST}"); 3]
    );
}

#[tokio::test]
async fn test_起動時前進_両方の木が恒久失敗したら列挙順で最初の失敗を返す() {
    // Given
    #[derive(Default)]
    struct Failures(Mutex<Vec<String>>);

    #[async_trait::async_trait]
    impl RecoveryRead for Failures {
        async fn read(&self, tree: &str) -> Result<(), WorkflowError> {
            if tree == FIRST {
                tokio::task::yield_now().await;
            }
            self.0.lock().unwrap().push(tree.to_owned());
            Err(WorkflowError::technical(tree))
        }
    }

    let startup = Arc::new(Startup {
        calls: Mutex::new(Vec::new()),
        failure: None,
        conflict: false,
        temporary: false,
    });
    let failures = Arc::new(Failures::default());
    let usecase = WorkflowStartupUsecase::new(startup, progress(failures.clone()));
    // When
    let result = usecase
        .recover(&crate::test_support::retry::test_retrying())
        .await;
    // Then
    assert_eq!(result, Err(WorkflowError::technical(FIRST)));
    assert_eq!(*failures.0.lock().unwrap(), [SECOND, FIRST]);
}
