use super::*;
use crate::domain::workflow::{DefinitionOrigins, PromptPath, WorkflowDirectory};

#[test]
fn test_外部編集_利用者の相対パスを維持し同梱ファイルは拒否する() {
    // Given
    let [user, builtin]: [_; 2] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories()
            .try_into()
            .unwrap();
    let path = PromptPath::new("notes/rules").unwrap();
    // When
    let editable = PromptFile::restore(user.prompt(&path), "user".into());
    let bundled = PromptFile::restore(builtin.prompt(&path), "builtin".into());
    // Then
    assert_eq!(
        editable.editor_paths().unwrap(),
        [PathBuf::from("/user"), PathBuf::from("/user/notes/rules")]
    );
    assert!(matches!(
        bundled.editor_paths(),
        Err(WorkflowError::Validation(_))
    ));
}
