use super::*;
use crate::domain::git::file_watcher::WatchChangeHandler;
#[derive(Default)]
struct Files(std::sync::Mutex<Vec<String>>);
impl FileWatchGateway for Files {
    fn start_tree(&self, path: &str, _on_change: WatchChangeHandler) -> Result<u64, String> {
        self.0.lock().unwrap().push(path.into());
        if path == "/missing" {
            Err("missing path".into())
        } else {
            Ok(42)
        }
    }
    fn stop(&self, watcher_id: u64) -> Result<(), String> {
        self.0.lock().unwrap().push(watcher_id.to_string());
        if watcher_id == 42 {
            Ok(())
        } else {
            Err("unknown watcher".into())
        }
    }
}

fn ignore() -> WatchChangeHandler {
    Arc::new(|_| {})
}

#[test]
fn test_監視_repository外ではfile_gatewayに引数と結果を委譲する() {
    // Given
    let files = Arc::new(Files::default());
    let usecase = WatcherUsecase::new(None, files.clone());
    // When / Then
    assert_eq!(usecase.start_files("/file", ignore()).unwrap(), 42);
    usecase.stop(42).unwrap();
    assert!(
        matches!(usecase.start_files("/missing", ignore()), Err(UsecaseError::File(message)) if message == "missing path")
    );
    assert!(
        matches!(usecase.stop(999), Err(UsecaseError::File(message)) if message == "unknown watcher")
    );
    assert_eq!(*files.0.lock().unwrap(), ["/file", "42", "/missing", "999"]);
    assert!(matches!(
        usecase.start_git_dir("/repo"),
        Err(UsecaseError::RepositoryUnavailable)
    ));
}

#[test]
fn test_監視_repositoryの再走査競合と下位エラーの分類を保持する() {
    use crate::usecase::failure::{BusinessFailure, Failure};
    use crate::usecase::repository_state::RepositoryStateError;
    // Given
    for (source, expected) in [
        (
            RepositoryStateError::ScanInvalidated,
            BusinessFailure::VersionConflict,
        ),
        (
            RepositoryStateError::Repository(crate::domain::git::GitError::rule("state").into()),
            BusinessFailure::Other,
        ),
    ] {
        let message = source.to_string();
        // When
        let error = UsecaseError::Repository(source);
        // Then
        assert_eq!(Failure::from(&error), Failure::Business(expected));
        assert_eq!(error.to_string(), message);
    }
}

#[tokio::test]
async fn test_監視_repositoryのgit監視の開始と停止ではfile_gatewayを呼ばない() {
    // Given
    use crate::usecase::repository_state::test_helpers::{counting_service, CountingScanner};
    use crate::usecase::repository_state::worktree::NoopRepositoryStateWatcher;
    let repository = Arc::new(counting_service(
        Arc::new(CountingScanner::default()),
        Arc::new(NoopRepositoryStateWatcher),
    ));
    let files = Arc::new(Files::default());
    let usecase = WatcherUsecase::new(Some(repository), files.clone());
    // When / Then
    let git = usecase.start_git_dir("/repo").unwrap();
    usecase.stop(git).unwrap();
    assert!(files.0.lock().unwrap().is_empty());
    assert!(
        matches!(usecase.stop(u64::MAX), Err(UsecaseError::File(message)) if message == "unknown watcher")
    );
}
