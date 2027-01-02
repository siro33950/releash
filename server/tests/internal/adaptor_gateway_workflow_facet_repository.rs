use releashd::test_support::integration::workflow::*;
#[tokio::test]
async fn test_ファセット検索_同じパスの出所をすべて返し外部へのリンクは読まない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let repo = WorkflowPromptFileRepository;
    let path = PromptPath::new("prompts/policies/coding.md").unwrap();
    std::fs::create_dir_all(dir.path().join("prompts/policies")).unwrap();
    std::fs::write(dir.path().join(path.as_str()), "user").unwrap();
    let other = tempfile::NamedTempFile::new().unwrap();
    std::os::unix::fs::symlink(other.path(), dir.path().join("outside")).unwrap();
    std::fs::write(other.path(), "external").unwrap();
    std::os::unix::fs::symlink(path.as_str(), dir.path().join("inside")).unwrap();
    let [user, builtin]: [_; 2] = origins.directories().try_into().unwrap();
    // When
    let files = repo.locate(&origins, &path).await.unwrap();
    // Then
    assert_eq!(
        files,
        [DefinitionOrigin::Builtin, DefinitionOrigin::User].into()
    );
    assert_eq!(
        repo.get(&user.prompt(&path)).await.unwrap().content(),
        "user"
    );
    assert!(repo
        .get(&builtin.prompt(&path))
        .await
        .unwrap()
        .editor_paths()
        .is_err());
    assert!(repo
        .locate(&origins, &PromptPath::new("coding").unwrap())
        .await
        .unwrap()
        .is_empty());
    let outside = PromptPath::new("outside").unwrap();
    assert_eq!(
        repo.locate(&origins, &outside).await.unwrap(),
        [DefinitionOrigin::User].into()
    );
    let outside = user.prompt(&outside);
    let Err(WorkflowError::Technical(message)) = repo.get(&outside).await else {
        panic!("expected technical error");
    };
    assert!(message
        .to_string()
        .contains("prompt outside workflow directory"));
    assert!(message
        .to_string()
        .contains(outside.location().to_str().unwrap()));
    let inside = user.prompt(&PromptPath::new("inside").unwrap());
    assert_eq!(repo.get(&inside).await.unwrap().content(), "user");
    assert!(repo
        .locate(
            &origins,
            &PromptPath::new("prompts/policies/coding.md/child").unwrap()
        )
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn test_ファセット読取_読めない利用者ファイルを同梱の本文で置き換えない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let path = PromptPath::new("prompts/policies/coding.md").unwrap();
    std::fs::create_dir_all(dir.path().join("prompts/policies")).unwrap();
    std::fs::write(dir.path().join(path.as_str()), [255]).unwrap();
    let repo = WorkflowPromptFileRepository;
    // When
    let found = repo.locate(&origins, &path).await.unwrap();
    let result = repo.get(&origins.directories()[0].prompt(&path)).await;
    // Then
    assert_eq!(
        found,
        [DefinitionOrigin::User, DefinitionOrigin::Builtin].into()
    );
    assert!(matches!(result, Err(WorkflowError::Technical(_))));
}

#[tokio::test]
async fn test_ファセット検索_利用者のリンクが循環すると同梱ファイルがあっても失敗する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let path = PromptPath::new("prompts/policies/coding.md").unwrap();
    std::fs::create_dir_all(dir.path().join("prompts/policies")).unwrap();
    std::os::unix::fs::symlink("coding.md", dir.path().join(path.as_str())).unwrap();
    // When
    let result = WorkflowPromptFileRepository.locate(&origins, &path).await;
    // Then
    assert!(matches!(result, Err(WorkflowError::Technical(_))));
}

#[tokio::test]
async fn test_ファセット読取_途中のリンクが出所内を指す場合だけ本文を読める() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let external = tempfile::tempdir().unwrap();
    let prompts = dir.path().join("prompts");
    std::fs::create_dir_all(prompts.join("local")).unwrap();
    std::fs::write(prompts.join("local/a.md"), "internal").unwrap();
    std::fs::write(external.path().join("a.md"), "external").unwrap();
    std::os::unix::fs::symlink(external.path(), prompts.join("ext")).unwrap();
    std::os::unix::fs::symlink("local", prompts.join("int")).unwrap();
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(dir.path().into()),
        builtin_directory(),
    );
    let [user, _]: [_; 2] = origins.directories().try_into().unwrap();
    let outside = user.prompt(&PromptPath::new("prompts/ext/a.md").unwrap());
    let inside = user.prompt(&PromptPath::new("prompts/int/a.md").unwrap());
    let repo = WorkflowPromptFileRepository;
    // When
    let rejected = repo.get(&outside).await;
    let accepted = repo.get(&inside).await;
    // Then
    let Err(WorkflowError::Technical(message)) = rejected else {
        panic!("expected technical error");
    };
    let message = message.to_string();
    assert!(message.contains("prompt outside workflow directory"));
    assert!(message.contains(outside.location().to_str().unwrap()));
    assert_eq!(accepted.unwrap().content(), "internal");
}
