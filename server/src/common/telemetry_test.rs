use super::*;

#[test]
fn test_計測の包み_有効時だけ成功と失敗を記録し結果を保持する() {
    for enabled in [false, true] {
        for result in [Ok(42), Err("failure")] {
            let mut observed = None;
            assert_eq!(
                measure_result(
                    enabled,
                    "test",
                    "test",
                    || result,
                    |success, _| observed = Some(success)
                ),
                result
            );
            assert_eq!(observed, enabled.then_some(result.is_ok()));
            assert_eq!(
                observe_result(|| result, |value, _| assert_eq!(*value, result)),
                result
            );
        }
    }
}

#[tokio::test]
async fn test_非同期計測_完了結果を一度だけ観測する() {
    let mut count = 0;
    let result: Result<(), &str> = observe_result_async(async { Err("failure") }, |result, _| {
        assert_eq!(*result, Err("failure"));
        count += 1;
    })
    .await;
    assert_eq!(result, Err("failure"));
    assert_eq!(count, 1);
}

#[tokio::test]
async fn test_診断の包み_未解決の理由と処理失敗を一緒に観測し結果を保持する() {
    // Given
    let outcome = (
        vec![("/repo", "worktrees unavailable")],
        Err::<(), _>("migration failed"),
    );
    let mut observed = None;
    // When
    let result = observe_result_async(async { outcome.clone() }, |result, _| {
        observed = Some(result.clone());
    })
    .await;
    // Then
    assert_eq!(result, outcome);
    assert_eq!(observed, Some(outcome));
}

#[tokio::test]
async fn test_警告の包み_対象の失敗だけ識別子と原因を一度記録し結果をそのまま返す() {
    // Given
    crate::test_support::install_capturing_logger();
    let id = "telemetry-warning-test";
    let should_warn = |cause: &&str| *cause == "cause";
    let failure = Err::<(), _>("cause");
    let skipped = Err::<(), _>("skipped");
    // When
    let ok = warn_on_failure(async { Ok::<_, &str>(42) }, "open", id, should_warn).await;
    let ignored = warn_on_failure(async { skipped }, "open", id, should_warn).await;
    let error = warn_on_failure(async { failure }, "open", id, should_warn).await;
    // Then
    assert_eq!(ok, Ok(42));
    assert_eq!(ignored, skipped);
    assert_eq!(error, failure);
    let warnings: Vec<_> = crate::test_support::captured_warning_messages()
        .into_iter()
        .filter(|message| message.contains(id))
        .collect();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("cause"));
}
