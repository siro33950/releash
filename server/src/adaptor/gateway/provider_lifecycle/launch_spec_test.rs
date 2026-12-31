use super::super::test_helpers::*;
use super::*;
use crate::domain::agent_session::test_helpers::launch_with_options;
use crate::domain::agent_session::{InitialSessionLaunch, ProviderLaunchOptions};

fn prepared_process(
    spec: &super::ProviderLaunchSpec,
    executable: &str,
    launch: crate::domain::agent_session::ProviderSessionLaunch,
) -> crate::domain::terminal_surface::TerminalProcessLaunch {
    use crate::domain::agent_session::PreparedProviderLaunch;
    use crate::domain::child_process_environment::CliSearchPath;
    use std::path::Path;

    use crate::domain::agent_session::{
        aggregates::AgentSession,
        test_helpers::{armed_for_session, session_location},
    };
    use crate::domain::workspace_tree::WorkspaceIdentity;
    let session = AgentSession::create(
        "agent-1",
        WorkspaceIdentity::new("/repo"),
        "/repo",
        spec.provider,
        Default::default(),
        session_location("agent-1"),
    )
    .unwrap();
    let directory = Path::new("/hooks");
    let hooks = spec.clone().into_hook_variables(directory).unwrap();
    PreparedProviderLaunch::new(
        executable,
        spec.launch_arguments(launch, session.worktree_path()),
        &hooks,
        &CliSearchPath::new(Path::new("/data/bin"), Some("/usr/bin")),
        &crate::domain::agent_session::ProviderLaunchTarget::new(
            &armed_for_session(session.id(), spec.provider),
            &session,
        )
        .unwrap(),
        Some("main"),
        Some(directory.into()),
        None,
    )
    .unwrap()
    .into_process()
}

#[test]
fn test_provider起動設定_codexはprocess_configを使いhook_trustを要求する() {
    // Given — Codexの起動要求
    // When
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Codex,
        context(),
        "releash",
        None,
        serde_json::Value::Null,
    )
    .unwrap();

    // Then
    assert_eq!(
        spec.arguments(),
        &[
            "-c".to_string(),
            "hooks.SessionStart=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
            "-c".to_string(),
            "hooks.Stop=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
            "-c".to_string(),
            "hooks.SubagentStart=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
        ]
    );
    assert!(spec.requires_hook_trust());
    assert!(spec.files().is_empty());
    assert!(!spec
        .arguments()
        .iter()
        .any(|argument| argument == "--dangerously-bypass-hook-trust"));
}

#[test]
fn test_provider起動設定_codexのnewとresumeをstructured_root_processへ変換する() {
    // Given
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Codex,
        context(),
        "releash",
        None,
        serde_json::Value::Null,
    )
    .unwrap();

    // When
    let new = prepared_process(
        &spec,
        "/opt/bin/codex",
        launch_with_options(InitialSessionLaunch::New, Default::default()),
    );
    // Then
    assert_eq!(new.executable(), "/opt/bin/codex");
    assert_eq!(new.arguments(), spec.arguments());
    let mut expected = spec.environment().to_vec();
    expected.extend([
        (
            "RELEASH_PROVIDER_LIFECYCLE_HEALTH_FILE".into(),
            "/hooks/hook-health.json".into(),
        ),
        ("PATH".into(), "/data/bin:/usr/bin".into()),
        ("RELEASH_WORKTREE_PATH".into(), "/repo".into()),
        ("RELEASH_BASE_BRANCH".into(), "main".into()),
        ("RELEASH_SESSION_ID".into(), "agent-1".into()),
    ]);
    assert_eq!(new.environment().variables(), expected);

    let resumed = prepared_process(
        &spec,
        "/opt/bin/codex",
        crate::domain::agent_session::test_helpers::resume_launch("codex-session-1").unwrap(),
    );
    assert_eq!(
        resumed.arguments(),
        &[
            "-c".to_string(),
            "hooks.SessionStart=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
            "-c".to_string(),
            "hooks.Stop=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
            "-c".to_string(),
            "hooks.SubagentStart=[{hooks=[{type=\"command\",command=\"releash hook receive --provider codex\"}]}]".to_string(),
            "resume".to_string(),
            "codex-session-1".to_string(), "-C".into(), "/repo".into(),
        ]
    );
}

#[test]
fn test_provider起動設定_codexの初回指示を起動時promptとして渡す() {
    // Given
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Codex,
        context(),
        "releash",
        None,
        serde_json::Value::Null,
    )
    .unwrap();

    // When
    let process = prepared_process(
        &spec,
        "/opt/bin/codex",
        launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("Implement the workflow node.")
                .unwrap(),
            Default::default(),
        ),
    );

    // Then
    assert_eq!(
        process.arguments().last().map(String::as_str),
        Some("Implement the workflow node.")
    );
}

#[test]
fn test_provider起動設定_binding入力の欠落を拒否する() {
    // Given — 紐付け情報を欠いた要求
    // When / Then
    assert_eq!(
        ProviderLaunchContext::new(slot_id(), "", "capability-1", scope(), "hook-token")
            .unwrap_err(),
        ProviderLaunchSpecError::EmptyField("binding_id")
    );
    assert_eq!(
        ProviderLaunchContext::new(slot_id(), "binding-1", "", scope(), "hook-token").unwrap_err(),
        ProviderLaunchSpecError::EmptyField("capability")
    );
    assert_eq!(
        ProviderLaunchContext::new(slot_id(), "binding-1", "capability-1", scope(), "")
            .unwrap_err(),
        ProviderLaunchSpecError::EmptyField("hook_token")
    );
    assert_eq!(
        ProviderLaunchSpec::for_provider(
            ProviderKind::Claude,
            context(),
            "releash",
            None,
            serde_json::Value::Null
        )
        .unwrap_err(),
        ProviderLaunchSpecError::ClaudePluginDirectoryRequired
    );
    assert_eq!(
        ProviderLaunchSpec::for_provider(
            ProviderKind::Codex,
            context(),
            "user-controlled-command",
            None,
            serde_json::Value::Null
        )
        .unwrap_err(),
        ProviderLaunchSpecError::UnsupportedCliAlias
    );
}

#[test]
fn test_provider起動設定_hook_tokenをagentの環境へ渡す() {
    // Given
    let token = "per-server-hook-token";
    // When / Then
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let context =
            ProviderLaunchContext::new(slot_id(), "binding", "capability", scope(), token).unwrap();
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context,
            "releash",
            Some(std::path::Path::new("/plugin")),
            serde_json::Value::Null,
        )
        .unwrap();
        let process = prepared_process(
            &spec,
            "/provider",
            launch_with_options(InitialSessionLaunch::New, Default::default()),
        );
        assert!(process
            .environment()
            .variables()
            .contains(&("RELEASH_PROVIDER_LIFECYCLE_TOKEN".into(), token.into())));
    }
}

#[test]
fn test_provider起動_statuslineを注入して元のcommandとpaddingを引き継ぐ() {
    // Given
    // When
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(std::path::Path::new("/plugin")),
        serde_json::json!({"type":"command","command":"printf '%s' custom","padding":2}),
    )
    .unwrap();
    // Then
    let args = spec.arguments();
    let index = args.iter().position(|arg| arg == "--settings").unwrap();
    let value: serde_json::Value = serde_json::from_str(&args[index + 1]).unwrap();
    assert_eq!(value["statusLine"]["command"], "releash hook statusline");
    assert_eq!(value["statusLine"]["padding"], 2);
    assert!(spec.environment().contains(&(
        "RELEASH_CLAUDE_STATUSLINE".into(),
        "printf '%s' custom".into()
    )));
}

#[test]
fn test_provider起動設定_モデルと自動承認の引数を再開引数の前に置く() {
    use crate::domain::agent_session::test_helpers::resume_with_options;
    // Given
    for (provider, executable, permission_arguments, resume_flag) in [
        (
            ProviderKind::Claude,
            "/opt/bin/claude",
            &["--permission-mode", "auto"][..],
            "--resume",
        ),
        (
            ProviderKind::Codex,
            "/opt/bin/codex",
            &["--approve-for-me"][..],
            "resume",
        ),
    ] {
        let launch = resume_with_options(
            "session-1",
            ProviderLaunchOptions::new(
                Some("model-x".to_string()),
                Some(SessionPermission::Auto),
                Some("one\n\"two\"".into()),
            ),
        );
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(Path::new("/plugin")),
            serde_json::Value::Null,
        )
        .unwrap();
        // When
        let process = prepared_process(&spec, executable, launch);
        // Then
        let arguments = process.arguments();
        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--model", "model-x"]),
            "{provider:?}: model must be injected verbatim: {arguments:?}"
        );
        assert!(
            arguments
                .windows(permission_arguments.len())
                .any(|window| window == permission_arguments),
            "{provider:?}: permission must be mapped: {arguments:?}"
        );
        let model_index = arguments
            .iter()
            .position(|argument| argument == "--model")
            .unwrap();
        let permission_index = arguments
            .iter()
            .position(|argument| argument == permission_arguments[0])
            .unwrap();
        let resume_index = arguments
            .iter()
            .position(|argument| argument == resume_flag)
            .unwrap();
        let system = match provider {
            ProviderKind::Claude => "--append-system-prompt",
            ProviderKind::Codex => "-c",
        };
        assert!(arguments[..resume_index].windows(2).any(|pair| {
            pair[0] == system
                && match provider {
                    ProviderKind::Claude => pair[1] == "one\n\"two\"",
                    ProviderKind::Codex => pair[1].parse::<toml::Table>().is_ok_and(|t| {
                        t.get("developer_instructions")
                            .and_then(toml::Value::as_str)
                            == Some("one\n\"two\"")
                    }),
                }
        }));
        assert!(model_index < resume_index);
        assert!(permission_index < resume_index);
    }
}

#[test]
fn test_provider起動設定_development_profileでは両providerにreleash_devを使う() {
    // Given
    let plugin_directory = Path::new("/plugin");
    // When
    let claude = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash-dev",
        Some(plugin_directory),
        serde_json::Value::Null,
    )
    .unwrap();
    let codex = ProviderLaunchSpec::for_provider(
        ProviderKind::Codex,
        context(),
        "releash-dev",
        None,
        serde_json::Value::Null,
    )
    .unwrap();

    let claude_hooks = claude
        .files()
        .iter()
        .find(|file| file.relative_path() == std::path::Path::new("hooks/hooks.json"))
        .unwrap();
    // Then
    assert!(std::str::from_utf8(claude_hooks.contents())
        .unwrap()
        .contains("releash-dev hook receive --provider claude"));
    assert!(codex
        .arguments()
        .iter()
        .any(|argument| { argument.contains("releash-dev hook receive --provider codex") }));
}

#[test]
fn test_provider起動設定_claudeはsession_pluginにmanifestと各hookを設定する() {
    // Given
    let directory = Path::new("/plugin");
    let plugin_directory = directory.join("launch-plugin");

    // When
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(&plugin_directory),
        serde_json::Value::Null,
    )
    .unwrap();

    // Then
    assert_eq!(
        spec.arguments(),
        &[
            "--plugin-dir".to_string(),
            plugin_directory.to_string_lossy().into_owned(),
            "--settings".to_string(),
            serde_json::json!({"statusLine":{"type":"command","command":"releash hook statusline"}}).to_string(),
        ]
    );
    assert!(!spec.requires_hook_trust());

    let manifest = spec
        .files()
        .iter()
        .find(|file| file.relative_path() == std::path::Path::new(".claude-plugin/plugin.json"))
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(manifest.contents()).unwrap(),
        serde_json::json!({
            "name":"releash-provider-lifecycle",
            "version":"1.0.0",
            "description":"Releash Provider lifecycle integration",
            "author":{"name":"Releash"}
        })
    );
    let hooks = spec
        .files()
        .iter()
        .find(|file| file.relative_path() == std::path::Path::new("hooks/hooks.json"))
        .unwrap();
    let hooks = serde_json::from_slice::<serde_json::Value>(hooks.contents()).unwrap();
    for event in [
        "SessionStart",
        "Stop",
        "StopFailure",
        "SubagentStop",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
    ] {
        assert_eq!(
            hooks["hooks"][event][0]["hooks"][0]["command"],
            "releash hook receive --provider claude"
        );
    }
}

#[test]
fn test_provider起動設定_claudeのnewとresumeをstructured_root_processへ変換する() {
    // Given
    let directory = Path::new("/plugin");
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(directory),
        serde_json::Value::Null,
    )
    .unwrap();

    // When
    let new = prepared_process(
        &spec,
        "/opt/bin/claude",
        launch_with_options(InitialSessionLaunch::New, Default::default()),
    );
    // Then
    assert_eq!(new.executable(), "/opt/bin/claude");
    assert_eq!(
        new.arguments(),
        &[
            "--plugin-dir".to_string(),
            directory.to_string_lossy().into_owned(),
            "--settings".to_string(),
            serde_json::json!({"statusLine":{"type":"command","command":"releash hook statusline"}}).to_string(),
        ]
    );
    let mut expected = spec.environment().to_vec();
    expected.extend([
        (
            "RELEASH_PROVIDER_LIFECYCLE_HEALTH_FILE".into(),
            "/hooks/hook-health.json".into(),
        ),
        ("PATH".into(), "/data/bin:/usr/bin".into()),
        ("RELEASH_WORKTREE_PATH".into(), "/repo".into()),
        ("RELEASH_BASE_BRANCH".into(), "main".into()),
        ("RELEASH_SESSION_ID".into(), "agent-1".into()),
    ]);
    assert_eq!(new.environment().variables(), expected);

    let resumed = prepared_process(
        &spec,
        "/opt/bin/claude",
        crate::domain::agent_session::test_helpers::resume_launch("claude-session-1").unwrap(),
    );
    assert_eq!(
        resumed.arguments(),
        &[
            "--plugin-dir".to_string(),
            directory.to_string_lossy().into_owned(),
            "--settings".to_string(),
            serde_json::json!({"statusLine":{"type":"command","command":"releash hook statusline"}}).to_string(),
            "--resume".to_string(),
            "claude-session-1".to_string(),
        ]
    );
}

#[test]
fn test_provider起動設定_claudeの初回指示を起動時promptとして渡す() {
    // Given
    let directory = Path::new("/plugin");
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(directory),
        serde_json::Value::Null,
    )
    .unwrap();

    // When
    let process = prepared_process(
        &spec,
        "/opt/bin/claude",
        launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("Implement the workflow node.")
                .unwrap(),
            Default::default(),
        ),
    );

    // Then
    assert_eq!(
        process.arguments().last().map(String::as_str),
        Some("Implement the workflow node.")
    );
}

#[test]
fn test_provider起動設定_permissionの4値をprovider別引数列へ写像する() {
    // Given
    let cases: [(ProviderKind, SessionPermission, &[&str]); 8] = [
        (
            ProviderKind::Claude,
            SessionPermission::Manual,
            &["--permission-mode", "default"],
        ),
        (
            ProviderKind::Claude,
            SessionPermission::Auto,
            &["--permission-mode", "auto"],
        ),
        (
            ProviderKind::Claude,
            SessionPermission::Bypass,
            &["--permission-mode", "bypassPermissions"],
        ),
        (
            ProviderKind::Claude,
            SessionPermission::ReadOnly,
            &["--permission-mode", "plan"],
        ),
        (
            ProviderKind::Codex,
            SessionPermission::Manual,
            &[
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request",
            ],
        ),
        (
            ProviderKind::Codex,
            SessionPermission::Auto,
            &["--approve-for-me"],
        ),
        (
            ProviderKind::Codex,
            SessionPermission::Bypass,
            &["--dangerously-bypass-approvals-and-sandbox"],
        ),
        (
            ProviderKind::Codex,
            SessionPermission::ReadOnly,
            &["--sandbox", "read-only", "--ask-for-approval", "never"],
        ),
    ];

    for (provider, permission, expected_permission_arguments) in cases {
        let plugin_directory = Path::new("/plugin");
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory),
            serde_json::Value::Null,
        )
        .unwrap();
        let launch = launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("complete-action").unwrap(),
            ProviderLaunchOptions::new(Some("model-x".to_string()), Some(permission), None),
        );

        // When
        let process = prepared_process(&spec, "provider", launch);
        let expected_suffix = ["--model", "model-x"]
            .into_iter()
            .chain(expected_permission_arguments.iter().copied())
            .chain(["complete-action"])
            .map(str::to_string)
            .collect::<Vec<_>>();

        // Then
        assert!(
            process.arguments().ends_with(&expected_suffix),
            "{provider:?} {permission}: {:?}",
            process.arguments()
        );
    }
}

#[test]
fn test_provider起動設定_permission省略時は権限引数なしでmodelを無変換に保つ() {
    // Given
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let plugin_directory = Path::new("/plugin");
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory),
            serde_json::Value::Null,
        )
        .unwrap();
        let launch = launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("complete-action").unwrap(),
            ProviderLaunchOptions::new(Some("provider-model-value".to_string()), None, None),
        );

        // When
        let process = prepared_process(&spec, "provider", launch);

        // Then
        assert!(process.arguments().ends_with(&[
            "--model".to_string(),
            "provider-model-value".to_string(),
            "complete-action".to_string(),
        ]));
        assert!(process.arguments().iter().all(|argument| !matches!(
            argument.as_str(),
            "--permission-mode"
                | "--sandbox"
                | "--ask-for-approval"
                | "--approve-for-me"
                | "--dangerously-bypass-approvals-and-sandbox"
        )));
    }
}

#[test]
fn test_provider起動設定_launch_contextをchild_environmentだけに保持する() {
    // Given
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let plugin_directory = Path::new("/plugin");
        // When
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory),
            serde_json::Value::Null,
        )
        .unwrap();
        // Then
        assert_eq!(
            spec.environment(),
            &[
                (
                    "RELEASH_PROVIDER_LIFECYCLE_TOKEN".to_string(),
                    "hook-token".to_string()
                ),
                (
                    "RELEASH_PROVIDER_LIFECYCLE_SLOT_ID".to_string(),
                    "slot-1".to_string(),
                ),
                (
                    "RELEASH_PROVIDER_LIFECYCLE_BINDING_ID".to_string(),
                    "binding-1".to_string(),
                ),
                (
                    "RELEASH_PROVIDER_LIFECYCLE_CAPABILITY".to_string(),
                    "capability-1".to_string(),
                ),
                (
                    "RELEASH_PROVIDER_LIFECYCLE_AGENT_SESSION_ID".to_string(),
                    "agent-1".to_string(),
                ),
            ]
        );

        let visible_configuration = spec
            .arguments()
            .iter()
            .map(String::as_str)
            .chain(
                spec.files()
                    .iter()
                    .map(|file| std::str::from_utf8(file.contents()).unwrap()),
            )
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!visible_configuration.contains("hook-token"));
        assert!(!visible_configuration.contains("binding-1"));
        assert!(!visible_configuration.contains("slot-1"));
        assert!(!visible_configuration.contains("capability-1"));
        assert!(!visible_configuration.contains("agent-1"));
        assert!(!visible_configuration.contains("workflow-1"));
        assert!(!visible_configuration.contains("node-1"));
    }
}

#[test]
fn test_provider起動設定_初回と再開で同じsystem本文を一つの引数として渡す() {
    // Given
    let text = "first \"quoted\"\n\nsecond {{ input }}";
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(std::path::Path::new("/plugin")),
            serde_json::Value::Null,
        )
        .unwrap();
        let options = || ProviderLaunchOptions::new(None, None, Some(text.into()));
        for launch in [
            launch_with_options(InitialSessionLaunch::New, options()),
            crate::domain::agent_session::test_helpers::resume_with_options("history", options()),
        ] {
            // When
            let arguments = spec.launch_arguments(launch, "/repo");
            let extra = &arguments[spec.arguments().len()..];
            // Then
            match provider {
                ProviderKind::Claude => assert_eq!(&extra[..2], ["--append-system-prompt", text]),
                ProviderKind::Codex => {
                    assert_eq!(extra[0], "-c");
                    let config = extra[1].parse::<toml::Table>().unwrap();
                    assert_eq!(config["developer_instructions"].as_str(), Some(text));
                }
            }
        }
    }
}
