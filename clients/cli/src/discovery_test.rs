use super::*;
fn discovery() -> LocalApiDiscovery {
    LocalApiDiscovery {
        port: 1234,
        token: "operator".into(),
        daemon_id: "daemon".into(),
        pid: 42,
        process_started_at: 100,
    }
}
#[test]
fn test_発見ファイル_プロセス不在と再利用を拒否する() {
    let file = discovery();
    for time in [None, Some(101)] {
        assert_eq!(
            file.verify_process(|_| ProcessStartTimeLookup {
                process_list_available: true,
                start_time: time
            })
            .unwrap_err(),
            ProcessVerificationError::Stale
        );
    }
    file.verify_process(|_| ProcessStartTimeLookup {
        process_list_available: true,
        start_time: Some(100),
    })
    .unwrap();
}
#[test]
fn test_発見ファイル_サーバの同一性を確認する() {
    let file = discovery();
    let mut info = GetServerInfoResponse {
        daemon_id: file.daemon_id.clone(),
        pid: file.pid,
        process_started_at: file.process_started_at,
        ..Default::default()
    };
    file.verify_server(&info).unwrap();
    info.daemon_id = "other".into();
    assert_eq!(
        file.verify_server(&info).unwrap_err().code,
        connectrpc::ErrorCode::Unavailable
    );
}

#[test]
fn test_発見ファイル_proto名で書き読み戻せる() {
    // Given
    let file = discovery();
    // When
    let mut json = serde_json::to_value(&file).unwrap();
    // Then
    assert_eq!(json["daemon_id"], "daemon");
    assert!(json.get("daemonId").is_none());
    assert_eq!(
        serde_json::from_value::<LocalApiDiscovery>(json.clone()).unwrap(),
        file
    );
    json["daemon_id"] = serde_json::json!("new-daemon");
    assert_eq!(
        serde_json::from_value::<LocalApiDiscovery>(json.clone())
            .unwrap()
            .daemon_id,
        "new-daemon"
    );
    json["daemon_id"] = serde_json::json!("");
    serde_json::from_value::<LocalApiDiscovery>(json)
        .unwrap()
        .verify_process(|_| panic!("empty identity must be rejected before lookup"))
        .unwrap_err();
}

#[test]
fn test_発見ファイル_範囲外のportを拒否する() {
    let mut file = discovery();
    file.port = u16::MAX as u32 + 1;
    assert_eq!(
        file.verify_process(|_| panic!("invalid port must not query processes"))
            .unwrap_err(),
        ProcessVerificationError::Invalid
    );
}

#[test]
fn test_発見ファイル_直列化で省略した既定値を読み戻せる() {
    // Given
    let file = LocalApiDiscovery::default();
    // When
    let json = serde_json::to_value(&file).unwrap();
    let decoded: LocalApiDiscovery = serde_json::from_value(json).unwrap();
    // Then
    assert_eq!(decoded, file);
    let error = decoded
        .verify_process(|_| panic!("invalid metadata must not query processes"))
        .unwrap_err();
    assert_eq!(error, ProcessVerificationError::Invalid);
}

#[test]
fn test_発見ファイル_検証失敗をunavailableへ変換する() {
    // Given
    for error in [
        ProcessVerificationError::Invalid,
        ProcessVerificationError::ProcessInformationUnavailable,
        ProcessVerificationError::Stale,
    ] {
        // When
        let converted = connectrpc::ConnectError::from(error);
        // Then
        assert_eq!(converted.code, connectrpc::ErrorCode::Unavailable);
        assert_eq!(
            converted.message.as_deref(),
            Some(error.to_string().as_str())
        );
    }
}
