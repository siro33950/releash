use super::*;

#[test]
fn test_起動成功_jsonは起動の有無を返し平文は維持する() {
    // Given / When / Then
    for (started, human) in [
        (true, "server started\n"),
        (false, "server is already running\n"),
    ] {
        let machine: serde_json::Value =
            serde_json::from_str(&start_output(started, true)).unwrap();
        assert_eq!(machine, json!({"started": started}));
        assert_eq!(start_output(started, false), human);
    }
}

#[test]
fn test_画面判定_実行ファイルの祖先にあるappを選ぶ() {
    // Given / When / Then
    assert_eq!(
        app_bundle(Path::new(
            "/Applications/Releash.app/Contents/MacOS/releash"
        )),
        Some(Path::new("/Applications/Releash.app"))
    );
    assert_eq!(app_bundle(Path::new("/tmp/releash")), None);
    assert_eq!(app_bundle(Path::new("/tmp/releash.app")), None);
    assert_eq!(app_bundle(Path::new("/tmp/not.app-dir/releash")), None);
}
