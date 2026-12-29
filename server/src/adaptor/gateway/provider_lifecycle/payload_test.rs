use super::super::test_helpers::scope;
use super::*;
use crate::domain::provider_lifecycle::ProviderLifecycleSignalKind;

#[test]
fn test_provider信号変換_claude_payloadを正確なdomain_signalへ変換する() {
    // Given — Claudeからの通知
    // When
    let session_start = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{
            "session_id":"claude-session-1",
            "transcript_path":"/provider/claude/transcript.jsonl",
            "cwd":"/workspace",
            "hook_event_name":"SessionStart",
            "source":"startup"
        }"#,
    )
    .unwrap();
    // Then
    assert_eq!(session_start.binding_id(), "binding-1");
    assert_eq!(session_start.provider(), ProviderKind::Claude);
    assert_eq!(session_start.scope(), &scope());
    assert_eq!(
        session_start.into_kind(),
        ProviderLifecycleSignalKind::SessionStarted {
            provider_session_id: "claude-session-1".to_string(),
            transcript_ref: Some("/provider/claude/transcript.jsonl".to_string()),
        }
    );

    let stop = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{
            "session_id":"claude-session-1",
            "transcript_path":"/provider/claude/transcript.jsonl",
            "cwd":"/workspace",
            "hook_event_name":"Stop",
            "stop_hook_active":false,
            "last_assistant_message":"done"
        }"#,
    )
    .unwrap();
    assert_eq!(
        stop.into_kind(),
        ProviderLifecycleSignalKind::StopObserved {
            provider_session_id: "claude-session-1".to_string(),
            transcript_ref: Some("/provider/claude/transcript.jsonl".to_string()),
        }
    );
}

#[test]
fn test_provider信号変換_claudeの子の停止とツール使用を親の信号にしない() {
    // Given
    for (payload, expected) in [
        (
            br#"{
            "session_id":"claude-session-1",
            "transcript_path":"/provider/claude/transcript.jsonl",
            "cwd":"/workspace",
            "hook_event_name":"Stop",
            "agent_id":"agent-child-1",
            "agent_type":"Explore"
        }"#
            .as_slice(),
            ProviderPayloadInterpretation::Subagent,
        ),
        (
            br#"{
            "session_id":"claude-session-1",
            "hook_event_name":"PreToolUse",
            "tool_name":"Bash",
            "agent_id":"agent-child-1"
        }"#
            .as_slice(),
            ProviderPayloadInterpretation::SubagentNoticed {
                subagent: crate::domain::agent_session::SubagentId::parse("agent-child-1").unwrap(),
                notice: SubagentNotice::Progressed,
            },
        ),
    ] {
        // When
        let result =
            parse_provider_payload(ProviderKind::Claude, "binding-1", scope(), payload).unwrap();
        // Then
        assert_eq!(result, expected);
    }
}

#[test]
fn test_provider信号変換_活動通知をclaudeだけ活動へ変換する() {
    // Given
    let cases = [
        ("UserPromptSubmit", None, AgentSessionActivity::Working),
        ("PreToolUse", Some("Bash"), AgentSessionActivity::Working),
        ("PostToolUse", Some("Bash"), AgentSessionActivity::Working),
        (
            "PermissionRequest",
            Some("Bash"),
            AgentSessionActivity::AwaitingAnswer,
        ),
    ];

    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        for (event, tool_name, expected) in cases {
            if provider == ProviderKind::Codex && event == "PermissionRequest" {
                continue;
            }
            let payload = serde_json::json!({
                "session_id": "provider-session-1",
                "transcript_path": "/provider/transcript.jsonl",
                "hook_event_name": event,
                "tool_name": tool_name,
                "prompt": "secret prompt",
                "tool_input": {"secret": true},
                "tool_response": "secret output"
            });

            // When
            let result = parse_provider_payload(
                provider,
                "binding-1",
                scope(),
                &serde_json::to_vec(&payload).unwrap(),
            )
            .unwrap();

            // Then
            if provider == ProviderKind::Codex {
                assert_eq!(result, ProviderPayloadInterpretation::HookActivityNotUsed);
                continue;
            }
            let ProviderPayloadInterpretation::Signal(signal) = result else {
                panic!("expected Claude activity");
            };
            assert_eq!(
                signal.into_kind(),
                ProviderLifecycleSignalKind::ActivityObserved {
                    provider_session_id: "provider-session-1".to_string(),
                    transcript_ref: Some("/provider/transcript.jsonl".to_string()),
                    activity: expected,
                }
            );
        }
    }
}

#[test]
fn test_provider信号変換_質問系pre_tool_useを正規化して回答待ちへ変換する() {
    // Given
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        for tool_name in [
            "AskUserQuestion",
            "ask-user_question",
            "request_user_input",
            "REQUEST.USER-INPUT",
        ] {
            let payload = serde_json::json!({
                "session_id": "provider-session-1",
                "hook_event_name": "PreToolUse",
                "tool_name": tool_name
            });

            // When
            let result = parse_provider_payload(
                provider,
                "binding-1",
                scope(),
                &serde_json::to_vec(&payload).unwrap(),
            )
            .unwrap();

            // Then
            if provider == ProviderKind::Codex {
                assert_eq!(result, ProviderPayloadInterpretation::HookActivityNotUsed);
                continue;
            }
            let ProviderPayloadInterpretation::Signal(signal) = result else {
                panic!("expected Claude activity");
            };
            assert!(matches!(
                signal.into_kind(),
                ProviderLifecycleSignalKind::ActivityObserved {
                    activity: AgentSessionActivity::AwaitingAnswer,
                    ..
                }
            ));
        }
    }
}

#[test]
fn test_provider信号変換_tool名なしのpre_tool_useをworkingとして扱う() {
    // Given — ツール名のない通知
    // When
    let signal = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{"session_id":"provider-session-1","hook_event_name":"PreToolUse"}"#,
    )
    .unwrap();

    // Then
    assert!(matches!(
        signal.into_kind(),
        ProviderLifecycleSignalKind::ActivityObserved {
            activity: AgentSessionActivity::Working,
            ..
        }
    ));
}

#[test]
fn test_provider信号変換_codexの承認要求を回答待ちへ変換しない() {
    // Given
    let payload = br#"{"session_id":"provider-session-1","hook_event_name":"PermissionRequest","tool_name":"Bash"}"#;
    // When
    let result = parse_provider_payload(ProviderKind::Codex, "binding-1", scope(), payload);
    // Then
    assert_eq!(
        result,
        Ok(ProviderPayloadInterpretation::HookActivityNotUsed)
    );
}

#[test]
fn test_provider信号変換_claude_stop_failureを診断にしてstopへ変換しない() {
    // Given — Claudeの停止失敗通知
    // When
    let signal = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{
            "session_id":"claude-session-1",
            "transcript_path":null,
            "cwd":"/workspace",
            "hook_event_name":"StopFailure",
            "error":"rate_limit",
            "error_details":"429 Too Many Requests",
            "last_assistant_message":"API Error: Rate limit reached"
        }"#,
    )
    .unwrap();

    // Then
    assert_eq!(
        signal.into_kind(),
        ProviderLifecycleSignalKind::StopFailed {
            provider_session_id: "claude-session-1".to_string(),
            transcript_ref: None,
            reason: "rate_limit: 429 Too Many Requests".to_string(),
        }
    );
}

#[test]
fn test_provider信号変換_codexのnullable_transcriptを変換し未知eventを拒否する() {
    // Given
    let payload = br#"{
            "session_id":"codex-session-1",
            "transcript_path":null,
            "cwd":"/workspace",
            "hook_event_name":"SessionStart",
            "model":"gpt-5",
            "source":"startup"
        }"#;

    // When
    let session_start =
        parse_provider_payload(ProviderKind::Codex, "binding-1", scope(), payload).unwrap();

    // Then
    assert_eq!(
        session_start,
        ProviderPayloadInterpretation::SessionStartWithoutTranscript
    );

    let stop = parse_signal(
        ProviderKind::Codex,
        "binding-1",
        scope(),
        br#"{
            "session_id":"codex-session-1",
            "transcript_path":"/provider/codex/rollout.jsonl",
            "cwd":"/workspace",
            "hook_event_name":"Stop",
            "model":"gpt-5",
            "turn_id":"turn-1"
        }"#,
    )
    .unwrap();
    assert_eq!(
        stop.into_kind(),
        ProviderLifecycleSignalKind::StopObserved {
            provider_session_id: "codex-session-1".to_string(),
            transcript_ref: Some("/provider/codex/rollout.jsonl".to_string()),
        }
    );

    let unknown = parse_signal(
        ProviderKind::Codex,
        "binding-1",
        scope(),
        br#"{"session_id":"codex-session-1","hook_event_name":"StopFailure"}"#,
    )
    .unwrap_err();
    assert_eq!(
        unknown.to_string(),
        "unsupported Provider lifecycle event: StopFailure"
    );
}

#[test]
fn test_provider信号変換_不正または不完全なpayloadをraw_input非表示で拒否する() {
    // Given — 不正な通知と欠損した通知
    // When
    let malformed = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{"secret":"must-not-appear""#,
    )
    .unwrap_err();
    // Then
    assert_eq!(
        malformed.to_string(),
        "Provider lifecycle payload is invalid"
    );
    assert!(!malformed.to_string().contains("must-not-appear"));

    let incomplete = parse_signal(
        ProviderKind::Claude,
        "binding-1",
        scope(),
        br#"{"hook_event_name":"SessionStart"}"#,
    )
    .unwrap_err();
    assert_eq!(
        incomplete.to_string(),
        "Provider lifecycle payload is invalid"
    );
}

fn parse_signal(
    provider: ProviderKind,
    binding_id: &str,
    scope: crate::domain::provider_lifecycle::ProviderLifecycleScope,
    payload: &[u8],
) -> Result<
    crate::domain::provider_lifecycle::ProviderLifecycleSignal,
    crate::domain::provider_lifecycle::ProviderPayloadError,
> {
    match parse_provider_payload(provider, binding_id, scope, payload)? {
        ProviderPayloadInterpretation::Signal(signal)
        | ProviderPayloadInterpretation::Stop { signal, .. } => Ok(signal),
        ProviderPayloadInterpretation::SubagentNoticed { .. }
        | ProviderPayloadInterpretation::Subagent
        | ProviderPayloadInterpretation::HookActivityNotUsed
        | ProviderPayloadInterpretation::SessionStartWithoutTranscript => {
            panic!("expected root signal")
        }
    }
}

#[test]
fn test_子の通知_許可と進行と終了と記録先を親の通知から分ける() {
    use SubagentNotice::*;
    // Given
    for (provider, event, expected) in [
        (ProviderKind::Claude, "PermissionRequest", AwaitsPermission),
        (ProviderKind::Claude, "PostToolUse", Progressed),
        (ProviderKind::Claude, "SubagentStop", Stopped),
        (
            ProviderKind::Codex,
            "SubagentStart",
            Started {
                transcript_ref: "path".into(),
            },
        ),
    ] {
        let payload = serde_json::json!({"hook_event_name":event,"agent_id":"child","session_id":"s","transcript_path":"path"});
        // When
        let result = parse_provider_payload(
            provider,
            "binding",
            scope(),
            &serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();
        // Then
        assert_eq!(
            result,
            ProviderPayloadInterpretation::SubagentNoticed {
                subagent: crate::domain::agent_session::SubagentId::parse("child").unwrap(),
                notice: expected
            }
        );
    }
}

#[test]
fn test_背景の通知_作業の種類を読み記録先のない子は除く() {
    // Given
    let stop=br#"{"session_id":"s","hook_event_name":"Stop","background_tasks":[{"type":"shell"},{"type":"workflow"}]}"#;
    let start = br#"{"session_id":"s","agent_id":"child","hook_event_name":"SubagentStart"}"#;
    // When
    let stopped = parse_provider_payload(ProviderKind::Claude, "binding", scope(), stop);
    let started = parse_provider_payload(ProviderKind::Codex, "binding", scope(), start);
    // Then
    assert!(matches!(
        stopped,
        Ok(ProviderPayloadInterpretation::Stop {
            background_work: crate::domain::agent_session::BackgroundWorkAtStop::Reported {
                running: true
            },
            ..
        })
    ));
    assert_eq!(started, Ok(ProviderPayloadInterpretation::Subagent));
}

#[test]
fn test_背景の通知_shellだけなら作業中にしない() {
    // Given
    let input =
        br#"{"session_id":"s","hook_event_name":"Stop","background_tasks":[{"type":"shell"}]}"#;
    // When
    let result = parse_provider_payload(ProviderKind::Claude, "binding", scope(), input);
    // Then
    assert!(matches!(
        result,
        Ok(ProviderPayloadInterpretation::Stop {
            background_work: crate::domain::agent_session::BackgroundWorkAtStop::Reported {
                running: false
            },
            ..
        })
    ));
}
