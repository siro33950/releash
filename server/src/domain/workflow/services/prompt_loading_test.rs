use super::super::test_helpers::prompts::{origins, workflow_with_shared_prompts};
use super::*;

#[test]
fn test_参照列挙_共有するpromptも各ノードの定義順と種類順に返す() {
    // Given
    let workflow = workflow_with_shared_prompts();
    // When
    let references = prompt_references(&workflow);
    // Then
    assert_eq!(
        references,
        [
            ("first", PromptKind::System, "p"),
            ("first", PromptKind::User, "ok"),
            ("first", PromptKind::User, "k"),
            ("first", PromptKind::User, "i"),
            ("second", PromptKind::System, "p"),
            ("second", PromptKind::User, "ok"),
            ("second", PromptKind::User, "k"),
            ("second", PromptKind::User, "i"),
        ]
    );
}

#[test]
fn test_本文の解決_隠れたファイルと欠損を拒否する() {
    // Given
    let path = PromptPath::new("a").unwrap();
    let [user, builtin]: [_; 2] = origins()
        .directories()
        .iter()
        .map(|dir| dir.prompt(&path))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let locations = PromptLocations::new(
        &origins(),
        vec![(path.clone(), [builtin.origin(), user.origin()].into())],
    );
    // When
    let missing = locations.clone().resolve(vec![]);
    let hidden = locations
        .clone()
        .resolve(vec![PromptFile::restore(builtin.clone(), "".into())]);
    let resolved = locations.resolve(vec![PromptFile::restore(user, "user".into())]);
    // Then
    assert!(matches!(missing, Err(WorkflowError::InvalidState(_))));
    assert!(matches!(hidden, Err(WorkflowError::InvalidState(_))));
    let resolved = resolved.unwrap();
    assert_eq!(resolved.hidden(&path), &[builtin]);
    assert_eq!(resolved.get(&path).unwrap().content(), "user");
}

#[test]
fn test_ファセット検索_別の組の同じパスでも利用者のファイルを優先する() {
    // Given
    let path = PromptPath::new("a").unwrap();
    let [user, builtin]: [_; 2] = origins()
        .directories()
        .iter()
        .map(|dir| dir.prompt(&path))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    // When
    let locations = PromptLocations::new(
        &origins(),
        vec![
            (path.clone(), [user.origin()].into()),
            (path.clone(), [user.origin()].into()),
            (path.clone(), [builtin.origin()].into()),
        ],
    );
    // Then
    assert_eq!(locations.used(), vec![&user]);
    let resolved = locations
        .resolve(vec![PromptFile::restore(user, "user".into())])
        .unwrap();
    assert_eq!(resolved.hidden(&path), &[builtin]);
}

#[test]
fn test_ファセット検索_三層で重なると近い順に隠れた二件を残す() {
    use crate::domain::workflow::{ManagedWorktree, RepositoryTrust};
    // Given
    let worktree = ManagedWorktree::new("/wt".into(), "/repo".into(), RepositoryTrust::Trusted);
    let origins = origins().for_worktree(&worktree);
    let path = PromptPath::new("a").unwrap();
    let files = origins
        .directories()
        .iter()
        .map(|dir| dir.prompt(&path))
        .collect::<Vec<_>>();
    let locations = PromptLocations::new(
        &origins,
        vec![(path.clone(), files.iter().map(|f| f.origin()).collect())],
    );
    // When
    let resolved = locations
        .resolve(vec![PromptFile::restore(files[0].clone(), "repo".into())])
        .unwrap();
    // Then
    assert_eq!(resolved.hidden(&path), &files[1..]);
}
