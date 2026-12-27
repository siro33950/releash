use releashd::test_support::integration::providers::LocalProviderHookHealthFailureQuery;
use releashd::test_support::integration::providers::ProviderHookHealthFailureQuery;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleUnavailableReason;
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
pub async fn test_hook警告読取_正常な記録と破損を一緒に返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for (agent, launch, provider) in [
        ("agent-a", "launch-a", "claude"),
        ("agent-b", "launch-b", "codex"),
    ] {
        let marker = directory
            .path()
            .join("provider-launches")
            .join(agent)
            .join(launch)
            .join("hook-health.json");
        releashd::test_support::integration::providers::write_hook_failure(
            &marker, provider, launch,
        )
        .unwrap();
    }
    let invalid = directory
        .path()
        .join("provider-launches/agent-c/launch-c/hook-health.json");
    std::fs::create_dir_all(invalid.parent().unwrap()).unwrap();
    std::fs::write(&invalid, br#"{"provider":"claude","secret":"ignored"}"#).unwrap();
    let query = LocalProviderHookHealthFailureQuery::new(directory.path().to_path_buf());

    // When
    let records = query.list(3).await.unwrap();
    // Then
    assert_eq!(records.len(), 3);
    assert!(records[0].is_ok());
    assert!(records[1].is_ok());
    assert!(matches!(
        records[2],
        Err(releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError::Corrupt)
    ));
}

#[tokio::test]
pub async fn test_hook警告読取_件数上限までの正常な記録を変換する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    for (agent, launch, provider) in [
        ("agent-a", "launch-a", "claude"),
        ("agent-b", "launch-b", "codex"),
    ] {
        let marker = directory
            .path()
            .join("provider-launches")
            .join(agent)
            .join(launch)
            .join("hook-health.json");
        releashd::test_support::integration::providers::write_hook_failure(
            &marker, provider, launch,
        )
        .unwrap();
    }
    let invalid = directory
        .path()
        .join("provider-launches/agent-c/launch-c/hook-health.json");
    std::fs::create_dir_all(invalid.parent().unwrap()).unwrap();
    std::fs::write(&invalid, br#"{"provider":"claude","secret":"ignored"}"#).unwrap();
    let query = LocalProviderHookHealthFailureQuery::new(directory.path().to_path_buf());

    // When
    let observations: Vec<_> = query
        .list(2)
        .await
        .unwrap()
        .into_iter()
        .map(Result::unwrap)
        .collect();

    // Then
    assert_eq!(observations.len(), 2);
    assert_eq!(observations[0].provider, ProviderKind::Claude);
    assert_eq!(observations[0].launch_id, "launch-a");
    assert_eq!(
        observations[0].reason,
        ProviderLifecycleUnavailableReason::LocalApiUnavailable
    );
    assert_eq!(observations[1].provider, ProviderKind::Codex);
    assert_eq!(observations[1].launch_id, "launch-b");
}

#[tokio::test]
pub async fn test_hook警告読取_置き場所が無ければ警告なしを返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let query = LocalProviderHookHealthFailureQuery::new(directory.path().into());
    // When
    let records = query.list(10).await.unwrap();
    // Then
    assert!(records.is_empty());
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_hook警告読取_sessionと記録情報と本文の権限エラーでも他の警告を返す() {
    for depth in 0..=2 {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let healthy = directory
            .path()
            .join("provider-launches/a/healthy/hook-health.json");
        let path = directory
            .path()
            .join("provider-launches/b/invalid/hook-health.json");
        for marker in [&healthy, &path] {
            releashd::test_support::integration::providers::write_hook_failure(
                marker, "claude", "launch",
            )
            .unwrap();
        }
        let denied = path.ancestors().nth(depth).unwrap();
        let original = std::fs::metadata(denied).unwrap().permissions();
        std::fs::set_permissions(denied, std::fs::Permissions::from_mode(0o000)).unwrap();
        let query = LocalProviderHookHealthFailureQuery::new(directory.path().into());
        // When
        let result = query.list(10).await;
        std::fs::set_permissions(denied, original).unwrap();
        // Then
        let records = result.unwrap();
        assert_eq!(records.len(), 2);
        assert!(records[0].is_ok());
        assert_eq!(
        records[1],
        Err(
            releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                    message: std::io::Error::from_raw_os_error(13).to_string()
                }
            )
        )
    );
    }
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_hook警告読取_通常ファイル以外と容量超過と解析失敗を破損として他の警告も返す() {
    use releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError;
    for contents in [None, Some(vec![b'x'; 4097]), Some(b"broken".to_vec())] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let healthy = directory
            .path()
            .join("provider-launches/a/healthy/hook-health.json");
        let path = directory
            .path()
            .join("provider-launches/b/invalid/hook-health.json");
        for marker in [&healthy, &path] {
            releashd::test_support::integration::providers::write_hook_failure(
                marker, "claude", "launch",
            )
            .unwrap();
        }
        if let Some(contents) = contents {
            std::fs::write(&path, contents).unwrap();
        } else {
            std::fs::remove_file(&path).unwrap();
            std::fs::create_dir(&path).unwrap();
        }
        let query = LocalProviderHookHealthFailureQuery::new(directory.path().into());
        // When
        let result = query.list(10).await;

        // Then
        let records = result.unwrap();
        assert_eq!(records.len(), 2);
        assert!(records[0].is_ok());
        assert_eq!(
            records[1],
            Err(ProviderHookHealthFailureQueryError::Corrupt)
        );
    }
}

#[cfg(unix)]
#[tokio::test]
pub async fn test_hook警告読取_置き場所を読めない場合は一覧全体の失敗を返す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("provider-launches");
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o000)).unwrap();
    let query = LocalProviderHookHealthFailureQuery::new(directory.path().into());
    // When
    let result = query.list(10).await;
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    // Then
    assert_eq!(
        result,
        Err(
            releashd::test_support::integration::providers::ProviderHookHealthFailureQueryError::Technical(
                releashd::test_support::integration::platform::TechnicalFailure {
                    nature: releashd::test_support::integration::platform::TechnicalFailureNature::Other,
                    message: std::io::Error::from_raw_os_error(13).to_string()
                }
            )
        )
    );
}
