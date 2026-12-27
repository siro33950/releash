use releashd::test_support::terminal_subscription_acceptance::TerminalSubscriptionHarness;
use releashd::test_support::terminal_surface::{
    initialize_background_work_for_acceptance, TerminalProcessLaunchV1, TerminalSurfaceOwnerV1,
    TerminalSurfaceStreamItemV1,
};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn test_terminal購読の実配線でsnapshotと出力を届ける() {
    // Given
    let data = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    let path = cwd.path().to_string_lossy().into_owned();
    let owner = TerminalSurfaceOwnerV1::Workspace {
        workspace_path: path.clone(),
    };
    let runtime = TerminalSubscriptionHarness::new(
        initialize_background_work_for_acceptance(),
        data.path().to_path_buf(),
        releashd::test_support::terminal_config(""),
    );
    runtime
        .get_or_spawn_with_process(
            24,
            80,
            Some(path),
            owner.clone(),
            None,
            TerminalProcessLaunchV1 {
                executable: "/bin/cat".into(),
                arguments: vec![],
                environment: Default::default(),
            },
        )
        .unwrap();

    // When
    let mut subscription = runtime
        .subscribe("integration-input".into(), owner.clone())
        .await
        .unwrap();
    let first = tokio::time::timeout(Duration::from_secs(5), subscription.next())
        .await
        .expect("waiting for initial Snapshot, no event received")
        .expect("subscription ended before initial Snapshot");
    assert!(
        matches!(first, TerminalSurfaceStreamItemV1::Snapshot { .. }),
        "expected initial Snapshot, got {first:?}"
    );
    runtime
        .write(owner.clone(), "integration-output\r")
        .unwrap();
    let mut last = first;
    let mut last_output = None;
    let output = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let Some(item) = subscription.next().await else {
                panic!("subscription ended before integration-output, last={last:?}, last_output={last_output:?}");
            };
            if let TerminalSurfaceStreamItemV1::Output { ref data, .. } = item {
                if data.contains("integration-output") {
                    break data.clone();
                }
                last_output = Some(data.clone());
            }
            last = item;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for Output containing integration-output, last={last:?}, last_output={last_output:?}"));

    // Then
    assert!(output.contains("integration-output"));
    runtime.kill(owner).unwrap();
}
