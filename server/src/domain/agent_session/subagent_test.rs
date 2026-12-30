use super::*;

#[test]
fn test_子の識別子_長さはバイトで数え前後の空白を残す() {
    // Given
    let limit = format!(" {} ", "あ".repeat(42));
    // When
    let parsed = SubagentId::parse(&limit).unwrap();
    // Then
    assert_eq!(parsed.as_str(), limit);
    for invalid in ["", "  ", &format!("{limit}x")] {
        assert_eq!(SubagentId::parse(invalid), Err(InvalidSubagentId));
    }
}

#[test]
fn test_背景の作業_claudeの子とworkflowだけを動作中とする() {
    use BackgroundTaskKind::*;
    // Given
    for (tasks, running) in [
        (vec![], false),
        (vec![Other], false),
        (vec![Other, Subagent], true),
        (vec![ProviderWorkflow], true),
    ] {
        // When
        let claude = BackgroundWorkAtStop::at_stop(ProviderKind::Claude, &tasks);
        let codex = BackgroundWorkAtStop::at_stop(ProviderKind::Codex, &tasks);
        // Then
        assert_eq!(claude, BackgroundWorkAtStop::Reported { running });
        assert_eq!(codex, BackgroundWorkAtStop::NotReported);
    }
}
