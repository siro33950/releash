#[path = "agent_tui_fixture.rs"]
mod agent_tui_fixture;

use agent_tui_fixture::{
    parsed_signals, run_fixture, signal_events, FixtureLifecycleEmission, FixturePlan,
    FixtureRunOptions, FIXTURE_ATTEMPT_KEY, FIXTURE_SESSION_KEY, FIXTURE_TRANSCRIPT_REF,
};
use portable_pty::PtySize;

#[test]
fn test_atui_000_real_pty_io_and_lifecycle_use_independent_channels() {
    let run = run_fixture(
        FixturePlan::new(
            "arbitrary-visible-provider-wording",
            vec![
                FixtureLifecycleEmission::signal("submit", 1),
                FixtureLifecycleEmission::signal("stop", 2),
            ],
        ),
        FixtureRunOptions::default(),
    );

    assert_eq!(run.exit_code, 0);
    assert!(run.terminal_output.contains("\x1b[?1049h"));
    assert!(run.terminal_output.contains("\x1b[1;32m"));
    assert!(run.terminal_output.contains("日本語🙂"));
    assert!(run.terminal_output.contains("operator-input"));
    assert!(!run.terminal_output.contains("\"event\":\"stop\""));
    assert_eq!(signal_events(&run), vec!["submit", "stop"]);
    assert!(parsed_signals(&run).iter().all(|signal| {
        signal.session_key == FIXTURE_SESSION_KEY
            && signal.attempt_key == FIXTURE_ATTEMPT_KEY
            && signal.transcript_ref.as_deref() == Some(FIXTURE_TRANSCRIPT_REF)
    }));
}

#[test]
fn test_atui_000_backend_capture_continues_without_surface_consumer() {
    let run = run_fixture(
        FixturePlan {
            input_lines: 2,
            emit_input_completion_marker: true,
            ..FixturePlan::new("output-without-surface-consumer", vec![])
        },
        FixtureRunOptions {
            input_lines: vec!["first-input".to_string(), "second-input".to_string()],
            ..FixtureRunOptions::default()
        },
    );

    assert_eq!(run.exit_code, 0);
    assert!(run
        .terminal_output
        .contains("output-without-surface-consumer"));
    assert!(run.terminal_output.contains("received-0:first-input"));
    assert!(run.terminal_output.contains("received-1:second-input"));
    assert!(run
        .terminal_output
        .contains("releash-fixture-input-complete-1"));
}

#[cfg(unix)]
#[test]
fn test_atui_000_real_pty_resize_is_visible_to_provider() {
    let run = run_fixture(
        FixturePlan {
            report_terminal_size: true,
            ..FixturePlan::new("resize-provider", vec![])
        },
        FixtureRunOptions {
            resize_to: Some(PtySize {
                rows: 37,
                cols: 111,
                pixel_width: 0,
                pixel_height: 0,
            }),
            ..FixtureRunOptions::default()
        },
    );

    assert!(run.terminal_output.contains("terminal-size:37x111"));
}

#[test]
fn test_tui専用実行ファイル_版の問い合わせと計画必須を扱う() {
    // Given
    let executable = env!("CARGO_BIN_EXE_releash-agent-tui-fixture");
    // When
    let version = std::process::Command::new(executable)
        .arg("--version")
        .env_remove("RELEASH_AGENT_TUI_FIXTURE_PLAN")
        .output()
        .unwrap();
    let missing_plan = std::process::Command::new(executable)
        .env_remove("RELEASH_AGENT_TUI_FIXTURE_PLAN")
        .output()
        .unwrap();
    // Then
    assert!(version.status.success());
    assert!(String::from_utf8(version.stdout)
        .unwrap()
        .contains("releash-agent-tui-fixture"));
    assert!(!missing_plan.status.success());
    assert!(String::from_utf8(missing_plan.stderr)
        .unwrap()
        .contains("fixture plan is required"));
}
