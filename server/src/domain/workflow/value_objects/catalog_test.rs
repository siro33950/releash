use super::*;
use crate::domain::workflow::{DefinitionOrigins, DiagnosticsDirectory, WorkflowDirectory};
#[test]
fn test_目録_重複した利用者定義で同梱定義を隠し指定時は利用者分だけを診断する() {
    // Given
    let [user, builtin]: [_; 2] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories()
            .try_into()
            .unwrap();
    let catalog = WorkflowCatalog::new(vec![
        builtin.child("a.yml").unwrap(),
        builtin.child("b.lua").unwrap(),
        user.child("b.yml").unwrap(),
        user.child("b.lua").unwrap(),
    ]);
    // When
    let applied = catalog.diagnosed(&WorkflowDiagnosticsTarget::AppliedConfigDirectory);
    let specified = catalog.diagnosed(&WorkflowDiagnosticsTarget::Directory(
        DiagnosticsDirectory::new("/user".into()).unwrap(),
    ));
    // Then
    assert_eq!(
        applied.iter().map(|entry| entry.name()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(specified, [applied[1]]);
    assert_eq!(catalog.entries()[2].hidden_by(), specified[0].files());
    let duplicate = catalog.get("b").unwrap();
    assert!(duplicate.is_duplicated());
    assert!(!catalog.entries()[2].is_duplicated());
    assert_eq!(duplicate.format(), None);
    assert!(duplicate.readable_file().is_none());
    let errors = duplicate.diagnostics();
    assert_eq!(errors.len(), 2);
    for name in ["b.lua", "b.yml"] {
        let file = user.child(name).unwrap();
        assert!(duplicate
            .files()
            .iter()
            .any(|candidate| candidate.file() == &file));
        let error = errors
            .iter()
            .find(|error| error.file.as_ref() == Some(&file))
            .unwrap();
        assert_eq!(error.code(), "WFN003");
        assert_eq!(error.message, "workflow name 'b' is duplicated");
    }
}
#[test]
fn test_目録_先頭の記号を拒否し数字を許す() {
    // Given
    let [user, _]: [_; 2] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories()
            .try_into()
            .unwrap();
    // When
    let catalog = WorkflowCatalog::new(
        [
            "-dash.yml",
            "_underscore.yml",
            "a-valid-name.yml",
            "1-digit.lua",
        ]
        .map(|name| user.child(name).unwrap())
        .into(),
    );
    // Then
    for name in ["-dash", "_underscore"] {
        assert_eq!(catalog.get(name).unwrap().diagnostics()[0].code(), "WFN001");
    }
    for name in ["a-valid-name", "1-digit"] {
        assert!(catalog.get(name).unwrap().diagnostics().is_empty());
    }
}
