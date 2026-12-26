use releashd::test_support::integration::platform::TechnicalFailure;

use releashd::test_support::integration::platform::TechnicalFailureNature;
use releashd::test_support::integration::sessions::ProviderAgentLaunchGatewayError;
use std::fs;

use tempfile::tempdir;

use releashd::test_support::integration::providers::ArmedProviderLifecycle;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLifecycleScope;
use releashd::test_support::integration::providers::ProviderLifecycleSlotId;
use releashd::test_support::integration::providers::ProviderLifecycleUnavailableReason;
use releashd::test_support::integration::sessions::LocalProviderAgentLaunchGateway;
use releashd::test_support::integration::sessions::ProviderAgentLaunchGateway;
use releashd::test_support::integration::sessions::ProviderLaunchOptions;
use releashd::test_support::integration::sessions::ResolvedProviderExecutable;
use releashd::test_support::integration::sessions::{launch_with_options, InitialSessionLaunch};
use releashd::test_support::integration::workflow::SessionPermission;

fn armed(provider: ProviderKind) -> ArmedProviderLifecycle {
    ArmedProviderLifecycle::new(
        ProviderLifecycleSlotId::new("slot-1").unwrap(),
        "binding-1".to_string(),
        "capability-1".to_string(),
        provider,
        ProviderLifecycleScope::new("agent-1").unwrap(),
    )
}

#[test]
pub fn test_provider_launch_gateway_claudeのpluginをlaunch単位で生成しcleanupする() {
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

    let prepared = gateway
        .prepare(
            &armed(ProviderKind::Claude),
            ResolvedProviderExecutable::new("/opt/bin/claude".into()).unwrap(),
            launch_with_options(InitialSessionLaunch::New, Default::default()),
            data_dir.path().to_str().unwrap(),
        )
        .unwrap();

    assert_eq!(prepared.process().executable(), "/opt/bin/claude");
    assert_eq!(prepared.initial_hook_warning(), None);
    assert_eq!(
        &prepared.process().arguments()[..2],
        &[
            "--plugin-dir".to_string(),
            prepared
                .resource_directory()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        ]
    );
    assert_eq!(prepared.process().arguments().len(), 4);
    assert_eq!(prepared.process().arguments()[2], "--settings");
    let settings: serde_json::Value =
        serde_json::from_str(&prepared.process().arguments()[3]).unwrap();
    assert_eq!(settings["statusLine"]["command"], "releash hook statusline");
    let resource_directory = prepared.resource_directory().unwrap();
    assert!(resource_directory.starts_with(data_dir.path()));
    assert!(resource_directory
        .join(".claude-plugin/plugin.json")
        .is_file());
    let hook = fs::read_to_string(resource_directory.join("hooks/hooks.json")).unwrap();
    assert!(hook.contains("releash hook receive --provider claude"));
    assert!(prepared
        .process()
        .environment()
        .variables()
        .iter()
        .any(
            |(key, value)| key == "RELEASH_PROVIDER_LIFECYCLE_CAPABILITY"
                && value == "capability-1"
        ));

    gateway.cleanup("agent-1").unwrap();
    assert!(!resource_directory.exists());
}

#[test]
pub fn test_provider_launch_gateway_codexのresumeを同じroot_process契約で生成する() {
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash-dev".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

    let prepared = gateway
        .prepare(
            &armed(ProviderKind::Codex),
            ResolvedProviderExecutable::new("/opt/bin/codex".into()).unwrap(),
            releashd::test_support::integration::sessions::resume_launch("codex-session-1")
                .unwrap(),
            data_dir.path().to_str().unwrap(),
        )
        .unwrap();

    assert_eq!(prepared.process().executable(), "/opt/bin/codex");
    assert_eq!(
        prepared.initial_hook_warning(),
        Some(ProviderLifecycleUnavailableReason::CodexHookDeliveryUnconfirmed)
    );
    assert!(prepared.resource_directory().unwrap().is_dir());
    assert!(prepared
        .process()
        .arguments()
        .windows(2)
        .any(|pair| pair == ["resume", "codex-session-1"]));
    assert!(prepared
        .process()
        .arguments()
        .iter()
        .any(|argument| { argument.contains("releash-dev hook receive --provider codex") }));
}

#[test]
pub fn test_provider_launch_gateway_modelとauto_permissionをresume引数より前にcli引数へ注入する() {
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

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
        let launch = releashd::test_support::integration::sessions::resume_with_options(
            "session-1",
            ProviderLaunchOptions::new(Some("model-x".to_string()), Some(SessionPermission::Auto)),
        );
        let prepared = gateway
            .prepare(
                &armed(provider),
                ResolvedProviderExecutable::new(executable.into()).unwrap(),
                launch,
                data_dir.path().to_str().unwrap(),
            )
            .unwrap();

        let arguments = prepared.process().arguments();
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
        assert!(model_index < resume_index);
        assert!(permission_index < resume_index);
    }
}

#[test]
pub fn test_provider_launch_gateway_両providerへhook実行環境を渡す() {
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let prepared = gateway
            .prepare(
                &armed(provider),
                ResolvedProviderExecutable::new(
                    match provider {
                        ProviderKind::Claude => "/opt/bin/claude",
                        ProviderKind::Codex => "/opt/bin/codex",
                    }
                    .into(),
                )
                .unwrap(),
                launch_with_options(InitialSessionLaunch::New, Default::default()),
                data_dir.path().to_str().unwrap(),
            )
            .unwrap();
        let launch_directory = prepared.resource_directory().unwrap();
        let marker = prepared
            .process()
            .environment()
            .variables()
            .iter()
            .find(|(key, _)| key == "RELEASH_PROVIDER_LIFECYCLE_HEALTH_FILE")
            .map(|(_, value)| value)
            .unwrap();
        assert_eq!(
            std::path::Path::new(marker),
            launch_directory.join("hook-health.json")
        );
        assert!(prepared
            .process()
            .environment()
            .variables()
            .iter()
            .any(|(key, value)| key == "RELEASH_SESSION_ID" && value == "agent-1"));
        let variables = prepared.process().environment().variables();
        assert!(variables.iter().all(|(key, _)| key != "RELEASH_DATA_DIR"));
        assert!(variables.iter().any(|(key, value)| key == "PATH"
            && std::env::split_paths(value).next() == Some(data_dir.path().join("bin"))));
        assert!(launch_directory.is_dir());
    }
}

#[test]
pub fn test_provider_launch_gateway_解決済みbase_branchを両providerへ渡す() {
    let data_dir = tempdir().unwrap();
    let (repo_dir, repo) = crate::test_support_git::create_test_repo();
    crate::test_support_git::create_initial_commit(&repo);
    let repo_path = repo_dir.path().to_str().unwrap();
    let base_branch = repo.head().unwrap().shorthand().unwrap().to_string();
    let base_commit = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch("feature", &base_commit, false).unwrap();
    repo.set_head("refs/heads/feature").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    releashd::test_support::integration::repository::set_branch_base_override(
        repo_path,
        "feature",
        Some(&base_branch),
    )
    .unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let prepared = gateway
            .prepare(
                &armed(provider),
                ResolvedProviderExecutable::new(
                    match provider {
                        ProviderKind::Claude => "/opt/bin/claude",
                        ProviderKind::Codex => "/opt/bin/codex",
                    }
                    .into(),
                )
                .unwrap(),
                launch_with_options(InitialSessionLaunch::New, Default::default()),
                repo_path,
            )
            .unwrap();

        assert!(prepared
            .process()
            .environment()
            .variables()
            .iter()
            .any(|(key, value)| { key == "RELEASH_BASE_BRANCH" && value == &base_branch }));
    }
}

#[test]
pub fn test_provider_launch_gateway_base_branch未解決なら環境変数を渡さない() {
    let data_dir = tempdir().unwrap();
    let (repo_dir, repo) = crate::test_support_git::create_test_repo();
    let head = crate::test_support_git::create_initial_commit(&repo);
    repo.set_head_detached(head).unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );

    let prepared = gateway
        .prepare(
            &armed(ProviderKind::Claude),
            ResolvedProviderExecutable::new("/opt/bin/claude".into()).unwrap(),
            launch_with_options(InitialSessionLaunch::New, Default::default()),
            repo_dir.path().to_str().unwrap(),
        )
        .unwrap();

    assert!(prepared
        .process()
        .environment()
        .variables()
        .iter()
        .all(|(key, _)| key != "RELEASH_BASE_BRANCH"));
}

#[cfg(unix)]
#[test]
pub fn test_provider_launch_gateway_non_utf8実行pathをterminal_processまで保持する() {
    use std::os::unix::ffi::OsStringExt;

    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".to_string(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );
    let executable = std::path::PathBuf::from(std::ffi::OsString::from_vec(
        b"/opt/bin/claude-\xff".to_vec(),
    ));

    let prepared = gateway
        .prepare(
            &armed(ProviderKind::Claude),
            ResolvedProviderExecutable::new(executable.clone()).unwrap(),
            launch_with_options(InitialSessionLaunch::New, Default::default()),
            data_dir.path().to_str().unwrap(),
        )
        .unwrap();

    assert_eq!(prepared.process().executable(), executable.as_os_str());
}

#[test]
pub fn test_provider起動準備_base解決の停止を欠損へ変換しない() {
    use releashd::test_support::integration::platform::Deadline;
    use releashd::test_support::integration::platform::OperationContext;
    use releashd::test_support::integration::platform::OperationStopped;
    use releashd::test_support::integration::sessions::ProviderAgentLaunchGatewayError;
    // Given
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().to_path_buf(),
        "releash".into(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );
    let (dir, repo) = crate::test_support_git::create_test_repo();
    crate::test_support_git::create_initial_commit(&repo);
    for expire in [false, true] {
        let token = tokio_util::sync::CancellationToken::new();
        if !expire {
            token.cancel();
        }
        let context = OperationContext::new(
            expire.then(|| Deadline::new(std::time::Instant::now())),
            std::sync::Arc::new(token),
        );
        // When
        let result = releashd::test_support::integration::platform::sync_scope(context, || {
            gateway.prepare(
                &armed(ProviderKind::Claude),
                ResolvedProviderExecutable::new("/opt/bin/claude".into()).unwrap(),
                launch_with_options(InitialSessionLaunch::New, Default::default()),
                dir.path().to_str().unwrap(),
            )
        });
        // Then
        assert!(
            matches!(result, Err(ProviderAgentLaunchGatewayError::Technical(value)) if value == if expire { OperationStopped::Expired.into() } else { OperationStopped::Cancelled.into() })
        );
    }
}

#[test]
pub fn test_provider起動準備_ファイル生成失敗の性質とメッセージを保持する() {
    use releashd::test_support::integration::platform::TechnicalFailure;
    use releashd::test_support::integration::platform::TechnicalFailureNature;
    // Given
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().into(),
        "releash".into(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );
    let armed = armed(ProviderKind::Claude);
    let path = gateway.session_directory("agent-1").join(
        releashd::test_support::integration::sessions::digest(armed.binding_id()),
    );
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"file").unwrap();
    let source = fs::create_dir_all(&path).unwrap_err();
    assert_eq!(source.kind(), std::io::ErrorKind::AlreadyExists);
    let expected = TechnicalFailure {
        nature: TechnicalFailureNature::Other,
        message: source.to_string(),
    };
    // When
    let result = gateway.prepare(
        &armed,
        ResolvedProviderExecutable::new("/opt/bin/claude".into()).unwrap(),
        launch_with_options(InitialSessionLaunch::New, Default::default()),
        data_dir.path().to_str().unwrap(),
    );
    // Then
    assert_eq!(
        result,
        Err(ProviderAgentLaunchGatewayError::Technical(expected))
    );
}

#[test]
pub fn test_provider起動資源削除_失敗の性質とメッセージを保持する() {
    // Given
    let data_dir = tempdir().unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        data_dir.path().into(),
        "releash".into(),
        std::sync::Arc::<str>::from("hook-token"),
        data_dir.path().join("claude"),
        git(),
    );
    let path = gateway.session_directory("agent-1");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"file").unwrap();
    let source = fs::remove_dir_all(&path).unwrap_err();
    assert_eq!(source.kind(), std::io::ErrorKind::NotADirectory);
    let expected = TechnicalFailure {
        nature: TechnicalFailureNature::Other,
        message: source.to_string(),
    };
    // When / Then
    assert_eq!(
        gateway.cleanup("agent-1"),
        Err(ProviderAgentLaunchGatewayError::Technical(expected))
    );
}

#[test]
fn test_statusline設定_userからprojectとlocalの順で引き継ぐ() {
    // Given
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("user");
    let worktree = root.path().join("repo");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(worktree.join(".claude")).unwrap();
    assert!(
        releashd::test_support::integration::provider_usage::inherited_status_line(
            &config, &worktree
        )
        .is_null()
    );
    std::fs::write(
        config.join("settings.json"),
        r#"{"statusLine":{"type":"command","command":"user","padding":2}}"#,
    )
    .unwrap();
    std::fs::write(
        worktree.join(".claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"project"}}"#,
    )
    .unwrap();
    // When / Then
    assert_eq!(
        releashd::test_support::integration::provider_usage::inherited_status_line(
            &config, &worktree
        )["command"],
        "project"
    );
    std::fs::write(
        worktree.join(".claude/settings.local.json"),
        r#"{"statusLine":{"type":"command","command":"local"}}"#,
    )
    .unwrap();
    assert_eq!(
        releashd::test_support::integration::provider_usage::inherited_status_line(
            &config, &worktree
        )["command"],
        "local"
    );
    std::fs::write(worktree.join(".claude/settings.local.json"), "invalid").unwrap();
    assert_eq!(
        releashd::test_support::integration::provider_usage::inherited_status_line(
            &config, &worktree
        )["command"],
        "project"
    );
    std::fs::remove_file(worktree.join(".claude/settings.local.json")).unwrap();
    std::fs::create_dir(worktree.join(".claude/settings.local.json")).unwrap();
    assert_eq!(
        releashd::test_support::integration::provider_usage::inherited_status_line(
            &config, &worktree
        )["command"],
        "project"
    );
}

#[test]
fn test_statusline設定_linked_worktreeはmainのlocalを引き継ぎ旧配置より優先する() {
    // Given
    let (main, repo) = crate::test_support_git::create_test_repo();
    crate::test_support_git::create_initial_commit(&repo);
    let root = tempfile::tempdir().unwrap();
    let linked = root.path().join("linked");
    repo.worktree("linked", &linked, None).unwrap();
    let config = root.path().join("user");
    fs::create_dir_all(main.path().join(".claude")).unwrap();
    fs::write(
        main.path().join(".claude/settings.local.json"),
        r#"{"statusLine":{"command":"main"}}"#,
    )
    .unwrap();
    // When / Then
    let inherit = || {
        releashd::test_support::integration::provider_usage::inherited_status_line(&config, &linked)
    };
    assert_eq!(inherit()["command"], "main");
    fs::create_dir_all(linked.join(".claude")).unwrap();
    fs::write(
        linked.join(".claude/settings.local.json"),
        r#"{"statusLine":{"command":"old"}}"#,
    )
    .unwrap();
    assert_eq!(inherit()["command"], "main");
}

fn git() -> std::sync::Arc<dyn releashd::test_support::integration::repository::GitService> {
    use releashd::test_support::integration::{
        repository::GitGateway,
        settings::{AppConfig, ReleashConfig},
    };
    std::sync::Arc::new(GitGateway::new(std::sync::Arc::new(AppConfig::new(
        ReleashConfig::default(),
        std::path::PathBuf::new(),
    ))))
}

#[test]
fn test_provider起動準備_wrapperの作成失敗を技術的な失敗として返す() {
    // Given
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("bin"), "").unwrap();
    let gateway = LocalProviderAgentLaunchGateway::new(
        dir.path().into(),
        "releash".into(),
        "hook-token".into(),
        dir.path().join("claude"),
        git(),
    );
    // When
    let result = gateway.prepare(
        &armed(ProviderKind::Codex),
        ResolvedProviderExecutable::new("/opt/bin/codex".into()).unwrap(),
        launch_with_options(InitialSessionLaunch::New, Default::default()),
        dir.path().to_str().unwrap(),
    );
    // Then
    assert!(
        matches!(result, Err(ProviderAgentLaunchGatewayError::Technical(error)) if error.message.contains("alias bin dir"))
    );
}
