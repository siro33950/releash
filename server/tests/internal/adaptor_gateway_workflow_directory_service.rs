use releashd::test_support::integration::workflow::{
    WorkflowDirectoryFileService, WorkflowDirectoryService,
};

#[test]
fn test_定義フォルダ準備_存在しないフォルダを作って返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/workflows");
    let service = WorkflowDirectoryFileService::new(&path);
    // When
    let directory = service.prepare().unwrap();
    // Then
    assert!(path.is_dir());
    assert_eq!(directory.path(), path);
    assert_eq!(service.prepare().unwrap(), directory);
}

#[test]
fn test_定義フォルダ準備_作成失敗を返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    std::fs::write(&path, "blocks creation").unwrap();
    let service = WorkflowDirectoryFileService::new(path.join("workflows"));
    // When / Then
    assert!(service.prepare().is_err());
}

#[test]
fn test_定義移行_移せないときは元を保ち成功時は旧補完だけを除く() {
    use releashd::test_support::integration::workflow::*;
    use std::fs;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("old");
    let home = temp.path().join("home");
    fs::create_dir_all(old.join(".releash")).unwrap();
    fs::write(old.join(".releash/legacy.lua"), "old").unwrap();
    fs::write(old.join(".luarc.json"), "custom").unwrap();
    fs::create_dir(old.join("parts")).unwrap();
    fs::write(old.join("parts/a.lua"), "module").unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When / Then
    fs::write(&home, "blocked").unwrap();
    assert!(UserLayerMigration.apply(placement.clone()).is_err());
    assert!(old.join(".releash/legacy.lua").exists());
    fs::remove_file(&home).unwrap();
    let placed = UserLayerMigration.apply(placement).unwrap();
    assert_eq!(placed.leftover(), None);
    assert_eq!(placed.migrate_from(), None);
    assert!(!old.exists());
    assert!(!home.join(".releash").exists());
    assert_eq!(
        fs::read_to_string(home.join("parts/a.lua")).unwrap(),
        "module"
    );
    assert_eq!(
        fs::read_to_string(home.join(".luarc.json")).unwrap(),
        "custom"
    );
}

#[test]
fn test_移行_公開時の失敗で元の補完と定義を保つ() {
    use releashd::test_support::integration::workflow::*;
    // Given
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    std::fs::create_dir_all(old.join(".releash")).unwrap();
    std::fs::write(old.join(".releash/old"), "editor").unwrap();
    std::fs::write(old.join("flow.yml"), "workflow").unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: root.path().join("x".repeat(1024)),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When
    let result = UserLayerMigration.apply(placement);
    // Then
    assert!(result.is_err());
    assert_eq!(
        std::fs::read_to_string(old.join("flow.yml")).unwrap(),
        "workflow"
    );
    assert_eq!(
        std::fs::read_to_string(old.join(".releash/old")).unwrap(),
        "editor"
    );
}

#[tokio::test]
async fn test_移行_旧フォルダがリンクでもリンク先を変えず中のリンクを保つ() {
    use releashd::test_support::integration::workflow::*;
    use std::{fs, os::unix::fs::symlink};
    // Given
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let home = root.path().join("home");
    let real = root.path().join("real");
    fs::create_dir_all(real.join(".releash")).unwrap();
    symlink(&real, &old).unwrap();
    fs::write(real.join("a.yml"), "a").unwrap();
    symlink("a.yml", old.join("relative.yml")).unwrap();
    symlink(old.join("a.yml"), old.join("absolute.yml")).unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When
    let placed = UserLayerMigration.apply(placement).unwrap();
    // Then
    assert_eq!(placed.leftover(), None);
    assert_eq!(placed.migrate_from(), None);
    assert!(!old.exists());
    assert!(real.join(".releash").is_dir());
    assert!(!home.join(".releash").exists());
    assert_eq!(fs::read_to_string(home.join("relative.yml")).unwrap(), "a");
    assert_eq!(
        fs::read_link(home.join("absolute.yml")).unwrap(),
        old.join("a.yml")
    );
    assert!(!home.join("absolute.yml").exists());
    // Given
    let origins = DefinitionOrigins::new(WorkflowDirectory::new(home), root.path().join("builtin"));
    let repo = WorkflowDefinitionFileRepository;
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let definition = repo
        .get(&origins, catalog.get("absolute").unwrap())
        .await
        .unwrap();
    // Then
    assert!(
        matches!(definition.content(), Err(WorkflowError::Diagnostics(items)) if items[0].code()=="WFS001")
    );
}

#[test]
fn test_移行_旧フォルダ内の移行先を拒否する() {
    use releashd::test_support::integration::workflow::*;
    use std::fs;
    // Given
    let root = tempfile::tempdir().unwrap();
    let old = root.path();
    let home = old.join(".releash");
    fs::write(old.join("flow.yml"), "workflow").unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.into()),
    });
    // When
    let result = UserLayerMigration.apply(placement);
    // Then
    assert!(
        matches!(result, Err(WorkflowError::Technical(message)) if message.to_string().contains("destination is inside legacy workflows"))
    );
    assert!(!home.exists());
    assert_eq!(
        fs::read_to_string(old.join("flow.yml")).unwrap(),
        "workflow"
    );
}

#[test]
fn test_移行_複製できない項目があれば元の補完と定義を保つ() {
    use releashd::test_support::integration::workflow::*;
    use std::fs;
    // Given
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let home = root.path().join("home");
    fs::create_dir_all(old.join(".releash")).unwrap();
    fs::write(old.join(".releash/old"), "editor").unwrap();
    fs::write(old.join("flow.yml"), "workflow").unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(old.join("socket")).unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When
    let result = UserLayerMigration.apply(placement);
    // Then
    assert!(
        matches!(result, Err(WorkflowError::Technical(message)) if message.to_string().contains("unsupported workflow entry"))
    );
    assert!(!home.exists());
    assert_eq!(
        fs::read_to_string(old.join("flow.yml")).unwrap(),
        "workflow"
    );
    assert_eq!(
        fs::read_to_string(old.join(".releash/old")).unwrap(),
        "editor"
    );
}

#[test]
fn test_移行_権限を保ち読めないファイルと名前付きパイプも移す() {
    use releashd::test_support::integration::workflow::*;
    use std::{
        fs,
        os::unix::fs::{FileTypeExt, PermissionsExt},
    };
    // Given
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let home = root.path().join("home");
    fs::create_dir(&old).unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(old.join("flow.yml"), "workflow").unwrap();
    let notes = old.join("notes.txt");
    fs::write(&notes, "private").unwrap();
    fs::set_permissions(&notes, fs::Permissions::from_mode(0)).unwrap();
    let fifo = std::ffi::CString::new(old.join("pipe").as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When
    let placed = UserLayerMigration.apply(placement).unwrap();
    // Then
    assert_eq!(placed.leftover(), None);
    assert_eq!(placed.migrate_from(), None);
    assert!(!old.exists());
    assert_eq!(
        fs::metadata(&home).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(fs::metadata(home.join("pipe"))
        .unwrap()
        .file_type()
        .is_fifo());
    assert_eq!(
        fs::read_to_string(home.join("flow.yml")).unwrap(),
        "workflow"
    );
    let notes = home.join("notes.txt");
    assert_eq!(
        fs::metadata(&notes).unwrap().permissions().mode() & 0o777,
        0
    );
    fs::set_permissions(&notes, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read_to_string(notes).unwrap(), "private");
}

#[test]
fn test_移行_ほかの利用者に書き込みを許す移行元でも移行先は持ち主だけが使える() {
    use releashd::test_support::integration::workflow::*;
    use std::{fs, os::unix::fs::PermissionsExt};
    // Given
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("old");
    let home = temp.path().join("home");
    fs::create_dir(&old).unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o777)).unwrap();
    fs::write(old.join("flow.yml"), "workflow").unwrap();
    fs::set_permissions(old.join("flow.yml"), fs::Permissions::from_mode(0o640)).unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old),
    });
    // When
    let placed = UserLayerMigration.apply(placement).unwrap();
    // Then
    assert_eq!(placed.leftover(), None);
    assert_eq!(placed.migrate_from(), None);
    assert_eq!(
        fs::metadata(&home).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(home.join("flow.yml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
}

#[test]
fn test_移行_書き込めない空の移行元でも移行先に補完を作れる() {
    use releashd::test_support::integration::workflow::*;
    use std::{fs, os::unix::fs::PermissionsExt};
    // Given
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("old");
    let home = temp.path().join("home");
    fs::create_dir(&old).unwrap();
    fs::set_permissions(&old, fs::Permissions::from_mode(0o555)).unwrap();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old),
    });
    // When
    let placed = UserLayerMigration.apply(placement).unwrap();
    generate_editor_support(placed.directory().path()).unwrap();
    // Then
    assert_eq!(
        fs::metadata(&home).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(home.join(".types/releash.lua").is_file());
}

#[tokio::test]
async fn test_移行_公開後に移行元を消せなくても移行先を使い残った場所を返す() {
    use releashd::test_support::integration::workflow::*;
    use releashd::test_support::{captured_warning_messages, install_capturing_logger};
    use std::{fs, os::unix::fs::PermissionsExt};
    // Given
    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("old");
    let home = temp.path().join("home");
    let parts = old.join("parts");
    fs::create_dir_all(&parts).unwrap();
    fs::write(old.join("flow.yml"), "workflow").unwrap();
    fs::write(parts.join("helper.lua"), "helper").unwrap();
    let source = parts.join("source.yml");
    fs::write(
        &source,
        "description: linked\nnodes: {main: {command: {run: echo}}}",
    )
    .unwrap();
    std::os::unix::fs::symlink(&source, old.join("absolute.yml")).unwrap();
    fs::set_permissions(&parts, fs::Permissions::from_mode(0o555)).unwrap();
    let denied = fs::File::create(parts.join("probe")).unwrap_err();
    assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
    install_capturing_logger();
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Unspecified {
        home: home.clone(),
        home_exists: false,
        legacy: Some(old.clone()),
    });
    // When
    let placed = UserLayerMigration.apply(placement).unwrap();
    // Then
    assert_eq!(placed.directory().path(), home);
    assert_eq!(placed.leftover(), Some(old.as_path()));
    assert!(captured_warning_messages().iter().any(|message| {
        message.contains(&old.display().to_string()) && message.contains(&denied.to_string())
    }));
    assert_eq!(placed.migrate_from(), None);
    assert!(old.is_dir());
    assert_eq!(
        fs::read_to_string(home.join("flow.yml")).unwrap(),
        "workflow"
    );
    assert_eq!(
        fs::read_to_string(home.join("parts/helper.lua")).unwrap(),
        "helper"
    );
    assert_eq!(
        fs::metadata(home.join("parts"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o555
    );
    assert_eq!(
        fs::read_to_string(home.join("parts/source.yml")).unwrap(),
        fs::read_to_string(&source).unwrap()
    );
    // Given
    let origins = DefinitionOrigins::new(
        WorkflowDirectory::new(home.clone()),
        temp.path().join("builtin"),
    );
    let repo = WorkflowDefinitionFileRepository;
    // When
    let catalog = repo.catalog(&origins).await.unwrap();
    let definition = repo
        .get(&origins, catalog.get("absolute").unwrap())
        .await
        .unwrap();
    // Then
    assert_eq!(fs::read_link(home.join("absolute.yml")).unwrap(), source);
    assert_eq!(definition.content().unwrap().description, "linked");
    fs::set_permissions(parts, fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(home.join("parts"), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn test_移行_指定先は作成せず置き場所をそのまま返す() {
    use releashd::test_support::integration::workflow::*;
    // Given
    let temp = tempfile::tempdir().unwrap();
    let custom = temp.path().join("custom");
    let placement = UserLayerPlacement::decide(UserLayerCandidates::Specified(custom.clone()));
    // When
    let placed = UserLayerMigration.apply(placement.clone()).unwrap();
    // Then
    assert_eq!(placed, placement);
    assert!(!custom.exists());
}
