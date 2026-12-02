#[tokio::test]
async fn test_引数なし起動_独自data_dirではアプリ起動を要求せず理由と状態を表示する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("Releash.app/Contents/MacOS/releash");
    // When
    let output = releash::server::launch_started(
        dir.path(),
        &releash::data_dir::DataDir {
            path: dir.path().to_owned(),
            default: false,
        },
        &executable,
        |app| {
            panic!("アプリ起動を要求してはいけない: {}", app.display());
        },
    )
    .await
    .unwrap();
    // Then
    assert_eq!(
        output,
        format!(
            "app was not opened: data dir differs from the desktop default\n{}",
            releash::server::status(dir.path(), false).await.unwrap(),
        ),
    );
}

#[tokio::test]
async fn test_引数なし起動_既定ではアプリを開く() {
    // Given
    let root = tempfile::tempdir().unwrap();
    let resolved = releash::data_dir::DataDir {
        path: root.path().join("current"),
        default: true,
    };
    let executable = root.path().join("Releash.app/Contents/MacOS/releash");
    for dir in [&resolved.path] {
        std::fs::create_dir_all(dir).unwrap();
        let mut opened = false;
        // When
        let result = releash::server::launch_started(dir, &resolved, &executable, |app| {
            assert_eq!(app, root.path().join("Releash.app"));
            opened = true;
            Ok(())
        })
        .await;
        // Then
        assert_eq!(result.unwrap(), "");
        assert!(opened);
    }
}

#[tokio::test]
async fn test_引数なし起動_アプリを開く失敗を返す() {
    // Given
    let root = tempfile::tempdir().unwrap();
    let resolved = releash::data_dir::DataDir {
        path: root.path().to_owned(),
        default: true,
    };
    // When
    let result = releash::server::launch_started(
        &resolved.path,
        &resolved,
        &root.path().join("Releash.app/Contents/MacOS/releash"),
        |_| Err(connectrpc::ConnectError::unavailable("open failed")),
    )
    .await;
    // Then
    assert_eq!(result.unwrap_err().code, connectrpc::ErrorCode::Unavailable);
}

#[tokio::test]
async fn test_引数なし起動_bundle外では状態だけを返す() {
    // Given
    let root = tempfile::tempdir().unwrap();
    let resolved = releash::data_dir::DataDir {
        path: root.path().to_owned(),
        default: false,
    };
    // When
    let output = releash::server::launch_started(
        root.path(),
        &resolved,
        &root.path().join("releash"),
        |_| panic!("bundle外"),
    )
    .await
    .unwrap();
    // Then
    assert_eq!(
        output,
        releash::server::status(root.path(), false).await.unwrap()
    );
}
