use releash::discovery::{
    discovery_file, read, read_optional, DiscoveryReadError, LocalApiDiscovery,
    ProcessStartTimeLookup, ProcessVerificationError,
};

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
fn test_発見ファイル_欠損と破損をunavailableにする() {
    let directory = tempfile::tempdir().unwrap();
    assert!(read_optional(directory.path()).unwrap().is_none());
    assert_eq!(
        read(directory.path()).unwrap_err().code,
        connectrpc::ErrorCode::Unavailable
    );
    std::fs::write(directory.path().join("client-api.json"), b"invalid json").unwrap();
    assert!(matches!(
        read_optional(directory.path()),
        Err(DiscoveryReadError::Decode(_))
    ));
    assert_eq!(
        read(directory.path()).unwrap_err().code,
        connectrpc::ErrorCode::Unavailable
    );
    std::fs::write(
        directory.path().join("client-api.json"),
        serde_json::to_vec(&discovery()).unwrap(),
    )
    .unwrap();
    assert_eq!(read(directory.path()).unwrap(), discovery());
}

#[test]
fn test_発見ファイル_不正なmetadataと取得不能なprocess情報を拒否する() {
    for field in ["port", "token", "daemon_id", "pid", "process_started_at"] {
        for value in [
            None,
            Some(serde_json::Value::Null),
            Some(if field == "token" || field == "daemon_id" {
                serde_json::json!(" ")
            } else {
                serde_json::json!(0)
            }),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let mut json = serde_json::to_value(discovery()).unwrap();
            match value {
                Some(value) => json[field] = value,
                None => {
                    json.as_object_mut().unwrap().remove(field);
                }
            }
            std::fs::write(
                discovery_file(directory.path()),
                serde_json::to_vec(&json).unwrap(),
            )
            .unwrap();
            let file = read(directory.path()).unwrap();
            let error = file
                .verify_process(|_| panic!("invalid metadata must not query processes"))
                .unwrap_err();
            assert_eq!(error, ProcessVerificationError::Invalid);
        }
    }
    assert_eq!(
        discovery()
            .verify_process(|_| ProcessStartTimeLookup {
                process_list_available: false,
                start_time: None
            })
            .unwrap_err(),
        ProcessVerificationError::ProcessInformationUnavailable
    );
}
