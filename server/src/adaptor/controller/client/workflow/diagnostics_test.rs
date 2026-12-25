pub(crate) mod tests {
    use super::super::diagnostics_target;
    use crate::domain::workflow::WorkflowDiagnosticsTarget;
    use crate::domain::workflow::{DiagnosticsDirectory, WorkflowError};
    use std::path::PathBuf;

    #[test]
    fn test_診断対象_directory省略時は適用済みconfigになる() {
        // Given
        let directory = None;

        // When
        let target = diagnostics_target(directory, None).unwrap();

        // Then
        assert_eq!(target, WorkflowDiagnosticsTarget::AppliedConfigDirectory);
    }

    #[test]
    fn test_診断対象_空directoryを拒否する() {
        // Given
        let directories = [String::new(), "   ".to_string()];

        // When
        let targets = directories.map(|directory| diagnostics_target(Some(directory), None));

        // Then
        assert!(targets
            .into_iter()
            .all(|target| matches!(target, Err(WorkflowError::Validation(_)))));
    }

    #[test]
    fn test_診断対象_相対directoryを拒否する() {
        // Given
        let directory = "workflows".to_string();

        // When
        let target = diagnostics_target(Some(directory), None);

        // Then
        assert!(matches!(target, Err(WorkflowError::Validation(_))));
    }

    #[test]
    fn test_診断対象_先頭空白付き相対directoryを拒否する() {
        // Given
        let directory = " workflows".to_string();

        // When
        let target = diagnostics_target(Some(directory), None);

        // Then
        assert!(matches!(target, Err(WorkflowError::Validation(_))));
    }

    #[test]
    fn test_診断対象_絶対directoryを受理する() {
        // Given
        let directory = "/tmp/x".to_string();

        // When
        let target = diagnostics_target(Some(directory), None).unwrap();

        // Then
        assert_eq!(
            target,
            WorkflowDiagnosticsTarget::Directory(
                DiagnosticsDirectory::new(PathBuf::from("/tmp/x")).unwrap()
            )
        );
    }

    #[test]
    fn test_診断対象_絶対directoryの末尾空白を保持する() {
        // Given
        let directory = "/tmp/workflows ".to_string();

        // When
        let target = diagnostics_target(Some(directory), None).unwrap();

        // Then
        assert_eq!(
            target,
            WorkflowDiagnosticsTarget::Directory(
                DiagnosticsDirectory::new(PathBuf::from("/tmp/workflows ")).unwrap()
            )
        );
    }
}
