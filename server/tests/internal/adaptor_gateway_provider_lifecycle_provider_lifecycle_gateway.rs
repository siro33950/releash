use releashd::test_support::integration::fixtures::fixtures_adaptor_gateway_provider_lifecycle_mod_context as context;
use releashd::test_support::integration::fixtures::fixtures_adaptor_gateway_provider_lifecycle_mod_slot_id as slot_id;
use releashd::test_support::integration::fixtures::prepared_process;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tempfile::tempdir;
use tempfile::TempDir;

use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::platform::CommitBatchError;
use releashd::test_support::integration::platform::CommitBatchResult;
use releashd::test_support::integration::platform::CommitIdentity;
use releashd::test_support::integration::platform::CommitResolution;
use releashd::test_support::integration::platform::DomainEventPage;
use releashd::test_support::integration::platform::LoadStreamRequest;
use releashd::test_support::integration::platform::LocalAtomicBatch;
use releashd::test_support::integration::platform::LocalDomainEvent;
use releashd::test_support::integration::platform::LocalEventQuery;
use releashd::test_support::integration::platform::LocalEventQueryError;
use releashd::test_support::integration::platform::LocalEventQueryResult;
use releashd::test_support::integration::platform::LocalStateMutation;
use releashd::test_support::integration::platform::StreamId;
use releashd::test_support::integration::platform::UncommittedDomainEvent;
use releashd::test_support::integration::providers::LocalProviderLifecycleCredentialGateway;
use releashd::test_support::integration::providers::LocalProviderLifecycleEventRepository;
use releashd::test_support::integration::providers::ProviderKind;
use releashd::test_support::integration::providers::ProviderLaunchSpec;
use releashd::test_support::integration::providers::ProviderLifecycleIngressResult;
use releashd::test_support::integration::providers::ProviderLifecycleRejection;
use releashd::test_support::integration::providers::ProviderLifecycleScope;
use releashd::test_support::integration::providers::ProviderLifecycleSignal;
use releashd::test_support::integration::providers::ProviderLifecycleUsecase;
use releashd::test_support::integration::repository::LocalEventTransactionRepository;
use releashd::test_support::integration::sessions::ProviderLaunchOptions;
use releashd::test_support::integration::sessions::{launch_with_options, InitialSessionLaunch};
use releashd::test_support::integration::workflow::SessionPermission;

#[test]
pub fn test_provider起動設定_development_profileでは両providerにreleash_devを使う() {
    let plugin_directory = tempdir().unwrap();
    let claude = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash-dev",
        Some(plugin_directory.path()),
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
    assert!(std::str::from_utf8(claude_hooks.contents())
        .unwrap()
        .contains("releash-dev hook receive --provider claude"));
    assert!(codex
        .arguments()
        .iter()
        .any(|argument| { argument.contains("releash-dev hook receive --provider codex") }));
}

#[test]
pub fn test_provider起動設定_claudeはsession_pluginを使いuser_settingsを変更しない() {
    let directory = tempdir().unwrap();
    let settings_path = directory.path().join("settings.json");
    let original = br#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"user-hook"}]}]}}"#;
    fs::write(&settings_path, original).unwrap();
    let plugin_directory = directory.path().join("launch-plugin");

    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(&plugin_directory),
        serde_json::Value::Null,
    )
    .unwrap();

    assert_eq!(
        spec.arguments(),
        &[
            "--plugin-dir".to_string(),
            plugin_directory.to_string_lossy().into_owned(),
            "--settings".to_string(),
            serde_json::json!({"statusLine":{"type":"command","command":"releash hook statusline"}}).to_string(),
        ]
    );
    assert_eq!(fs::read(&settings_path).unwrap(), original);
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
pub fn test_provider起動設定_claudeのnewとresumeをstructured_root_processへ変換する() {
    let directory = tempdir().unwrap();
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(directory.path()),
        serde_json::Value::Null,
    )
    .unwrap();

    let new = prepared_process(
        &spec,
        "/opt/bin/claude",
        launch_with_options(InitialSessionLaunch::New, Default::default()),
    );
    assert_eq!(new.executable(), "/opt/bin/claude");
    assert_eq!(
        new.arguments(),
        &[
            "--plugin-dir".to_string(),
            directory.path().to_string_lossy().into_owned(),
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
        ("RELEASH_SESSION_ID".into(), "agent-1".into()),
        ("RELEASH_BASE_BRANCH".into(), "main".into()),
    ]);
    assert_eq!(new.environment().variables(), expected);

    let resumed = prepared_process(
        &spec,
        "/opt/bin/claude",
        releashd::test_support::integration::sessions::resume_launch("claude-session-1").unwrap(),
    );
    assert_eq!(
        resumed.arguments(),
        &[
            "--plugin-dir".to_string(),
            directory.path().to_string_lossy().into_owned(),
            "--settings".to_string(),
            serde_json::json!({"statusLine":{"type":"command","command":"releash hook statusline"}}).to_string(),
            "--resume".to_string(),
            "claude-session-1".to_string(),
        ]
    );
}

#[test]
pub fn test_provider起動設定_claudeの初回指示を起動時promptとして渡す() {
    let directory = tempdir().unwrap();
    let spec = ProviderLaunchSpec::for_provider(
        ProviderKind::Claude,
        context(),
        "releash",
        Some(directory.path()),
        serde_json::Value::Null,
    )
    .unwrap();

    let process = prepared_process(
        &spec,
        "/opt/bin/claude",
        launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("Implement the workflow node.")
                .unwrap(),
            Default::default(),
        ),
    );

    assert_eq!(
        process.arguments().last().map(String::as_str),
        Some("Implement the workflow node.")
    );
}

#[test]
pub fn test_provider起動設定_permissionの4値をprovider別引数列へ写像する() {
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
        let plugin_directory = tempdir().unwrap();
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory.path()),
            serde_json::Value::Null,
        )
        .unwrap();
        let launch = releashd::test_support::integration::sessions::launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("complete-action").unwrap(),
            ProviderLaunchOptions::new(Some("model-x".to_string()), Some(permission)),
        );

        let process = prepared_process(&spec, "provider", launch);
        let expected_suffix = ["--model", "model-x"]
            .into_iter()
            .chain(expected_permission_arguments.iter().copied())
            .chain(["complete-action"])
            .map(str::to_string)
            .collect::<Vec<_>>();

        assert!(
            process.arguments().ends_with(&expected_suffix),
            "{provider:?} {permission}: {:?}",
            process.arguments()
        );
    }
}

#[test]
pub fn test_provider起動設定_permission省略時は権限引数なしでmodelを無変換に保つ() {
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let plugin_directory = tempdir().unwrap();
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory.path()),
            serde_json::Value::Null,
        )
        .unwrap();
        let launch = releashd::test_support::integration::sessions::launch_with_options(
            InitialSessionLaunch::new_with_initial_instruction("complete-action").unwrap(),
            ProviderLaunchOptions::new(Some("provider-model-value".to_string()), None),
        );

        let process = prepared_process(&spec, "provider", launch);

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
pub fn test_provider起動設定_launch_contextをchild_environmentだけに保持する() {
    for provider in [ProviderKind::Claude, ProviderKind::Codex] {
        let plugin_directory = tempdir().unwrap();
        let spec = ProviderLaunchSpec::for_provider(
            provider,
            context(),
            "releash",
            (provider == ProviderKind::Claude).then_some(plugin_directory.path()),
            serde_json::Value::Null,
        )
        .unwrap();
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
        assert!(!visible_configuration.contains("binding-1"));
        assert!(!visible_configuration.contains("slot-1"));
        assert!(!visible_configuration.contains("capability-1"));
        assert!(!visible_configuration.contains("agent-1"));
        assert!(!visible_configuration.contains("workflow-1"));
        assert!(!visible_configuration.contains("node-1"));
    }
}

fn persistence_scope() -> ProviderLifecycleScope {
    ProviderLifecycleScope::new("agent-1").unwrap()
}

fn setup_persistence_usecase() -> (TempDir, Arc<LocalEventStore>, ProviderLifecycleUsecase) {
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        store.clone() as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    (directory, store, usecase)
}

async fn provider_event_count(store: &LocalEventStore, agent_session_id: &str) -> usize {
    store
        .load_stream(LoadStreamRequest {
            stream_id: StreamId::provider_lifecycle(agent_session_id).unwrap(),
            after: None,
            limit: 64,
        })
        .await
        .unwrap()
        .events
        .into_iter()
        .filter(|event| {
            matches!(
                &event.event,
                releashd::test_support::integration::platform::LoadedDomainEvent::Known(inner)
                    if matches!(inner.as_ref(), LocalDomainEvent::ProviderLifecycle(_))
            )
        })
        .count()
}

struct ResolveFailureOnceRepository {
    inner: Arc<LocalEventStore>,
    fail_resolve_once: AtomicBool,
}

struct ResolveFailureRepository {
    inner: Arc<LocalEventStore>,
    fail_resolve: AtomicBool,
}

impl ResolveFailureRepository {
    fn new(inner: Arc<LocalEventStore>) -> Self {
        Self {
            inner,
            fail_resolve: AtomicBool::new(false),
        }
    }

    fn set_resolve_failure(&self, fail: bool) {
        self.fail_resolve.store(fail, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl LocalEventTransactionRepository for ResolveFailureRepository {
    fn canonical_mutation_identity_v1(
        &self,
        mutation: &LocalStateMutation,
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_mutation_identity_v1(mutation)
    }

    fn canonical_event_batch_identity_v1(
        &self,
        events: &[UncommittedDomainEvent],
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_event_batch_identity_v1(events)
    }

    async fn commit_batch(
        &self,
        batch: LocalAtomicBatch,
    ) -> Result<CommitBatchResult, CommitBatchError> {
        self.inner.commit_batch(batch).await
    }

    async fn resolve_commit(
        &self,
        identity: CommitIdentity,
    ) -> Result<CommitResolution, LocalEventQueryError> {
        if self.fail_resolve.load(Ordering::SeqCst) {
            return Err(LocalEventQueryError::QueryBusy);
        }
        self.inner.resolve_commit(identity).await
    }

    async fn load_stream(
        &self,
        request: LoadStreamRequest,
    ) -> Result<DomainEventPage, LocalEventQueryError> {
        self.inner.load_stream(request).await
    }

    async fn query(
        &self,
        request: LocalEventQuery,
    ) -> Result<LocalEventQueryResult, LocalEventQueryError> {
        self.inner.query(request).await
    }
}

impl ResolveFailureOnceRepository {
    fn new(inner: Arc<LocalEventStore>) -> Self {
        Self {
            inner,
            fail_resolve_once: AtomicBool::new(true),
        }
    }
}

#[async_trait::async_trait]
impl LocalEventTransactionRepository for ResolveFailureOnceRepository {
    fn canonical_mutation_identity_v1(
        &self,
        mutation: &LocalStateMutation,
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_mutation_identity_v1(mutation)
    }

    fn canonical_event_batch_identity_v1(
        &self,
        events: &[UncommittedDomainEvent],
    ) -> Result<Vec<u8>, String> {
        self.inner.canonical_event_batch_identity_v1(events)
    }

    async fn commit_batch(
        &self,
        batch: LocalAtomicBatch,
    ) -> Result<CommitBatchResult, CommitBatchError> {
        self.inner.commit_batch(batch).await
    }

    async fn resolve_commit(
        &self,
        identity: CommitIdentity,
    ) -> Result<CommitResolution, LocalEventQueryError> {
        if self.fail_resolve_once.swap(false, Ordering::SeqCst) {
            return Err(LocalEventQueryError::QueryBusy);
        }
        self.inner.resolve_commit(identity).await
    }

    async fn load_stream(
        &self,
        request: LoadStreamRequest,
    ) -> Result<DomainEventPage, LocalEventQueryError> {
        self.inner.load_stream(request).await
    }

    async fn query(
        &self,
        request: LocalEventQuery,
    ) -> Result<LocalEventQueryResult, LocalEventQueryError> {
        self.inner.query(request).await
    }
}

#[tokio::test]
pub async fn test_providerライフサイクル永続化_session_start再送とstopをdurableに保存する() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    assert_eq!(armed.provider(), ProviderKind::Claude);
    assert_eq!(armed.scope(), &persistence_scope());
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let started = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), started)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    let duplicate = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), duplicate)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Duplicate
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    let stopped = ProviderLifecycleSignal::stop_observed(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-1",
        Some("provider://claude/transcript"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stopped)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 3);
}

#[tokio::test]
pub async fn test_providerライフサイクル永続化_invalid_capabilityとdomain拒否ではledgerを変更しない(
) {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Codex, persistence_scope())
        .await
        .unwrap();

    let started = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), "wrong-capability", started)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::InvalidCapability)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let stale = ProviderLifecycleSignal::session_started(
        "other-binding",
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stale)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingExpired)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);

    let stop_before_start = ProviderLifecycleSignal::stop_observed(
        armed.binding_id(),
        ProviderKind::Codex,
        persistence_scope(),
        "codex-session-1",
        None,
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), stop_before_start)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::SessionNotAssociated)
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 1);
}

#[tokio::test]
pub async fn test_providerライフサイクル再設定_同一slotの旧bindingをdurableに失効させる() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let previous_scope = ProviderLifecycleScope::new("agent-previous").unwrap();
    let current_scope = ProviderLifecycleScope::new("agent-current").unwrap();
    let previous = usecase
        .arm(slot_id(), ProviderKind::Codex, previous_scope.clone())
        .await
        .unwrap();

    let current = usecase
        .arm(slot_id(), ProviderKind::Codex, current_scope)
        .await
        .unwrap();

    assert_ne!(previous.binding_id(), current.binding_id());
    assert_eq!(provider_event_count(&store, "agent-previous").await, 2);
    assert_eq!(provider_event_count(&store, "agent-current").await, 1);
    let stale_signal = ProviderLifecycleSignal::session_started(
        previous.binding_id(),
        ProviderKind::Codex,
        previous_scope,
        "codex-session-stale",
        Some("/provider/rollout.jsonl"),
    )
    .unwrap();
    assert_eq!(
        usecase
            .receive(previous.slot_id(), previous.capability(), stale_signal)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Rejected(ProviderLifecycleRejection::BindingExpired)
    );
    assert_eq!(provider_event_count(&store, "agent-previous").await, 2);
    assert_eq!(provider_event_count(&store, "agent-current").await, 1);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_outcome_unknown後もdurable_factを重複させない() {
    let (_directory, store, usecase) = setup_persistence_usecase();
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = || {
        ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Claude,
            persistence_scope(),
            "claude-session-unknown",
            Some("provider://claude/unknown"),
        )
        .unwrap()
    };
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);

    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Duplicate
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_outcome_unknownの照会失敗後も同一commitを確定する() {
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(ResolveFailureOnceRepository::new(store.clone()));
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        repository as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = ProviderLifecycleSignal::session_started(
        armed.binding_id(),
        ProviderKind::Claude,
        persistence_scope(),
        "claude-session-resolve-retry",
        Some("provider://claude/resolve-retry"),
    )
    .unwrap();
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start)
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
pub async fn test_providerライフサイクル再試行_中断後も同一commitを確定して重複を防ぐ() {
    let directory = TempDir::new().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().to_path_buf(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let repository = Arc::new(ResolveFailureRepository::new(store.clone()));
    let events = LocalProviderLifecycleEventRepository::new(
        releashd::test_support::integration::platform::shared().clone(),
        repository.clone() as Arc<dyn LocalEventTransactionRepository>,
        store.installation_id().to_string(),
    );
    let usecase = ProviderLifecycleUsecase::new(
        Arc::new(LocalProviderLifecycleCredentialGateway),
        Arc::new(events),
    );
    let armed = usecase
        .arm(slot_id(), ProviderKind::Claude, persistence_scope())
        .await
        .unwrap();
    let session_start = || {
        ProviderLifecycleSignal::session_started(
            armed.binding_id(),
            ProviderKind::Claude,
            persistence_scope(),
            "claude-session-persistent-resolve-failure",
            Some("provider://claude/persistent-resolve-failure"),
        )
        .unwrap()
    };
    repository.set_resolve_failure(true);
    store
        .fault_injector()
        .arm_crash_after_commit_before_readback();

    let first = tokio::time::timeout(
        std::time::Duration::from_millis(100),
        usecase.receive(armed.slot_id(), armed.capability(), session_start()),
    )
    .await;
    assert!(
        first.is_err(),
        "temporary resolution failures remain retryable"
    );

    repository.set_resolve_failure(false);
    assert_eq!(
        usecase
            .receive(armed.slot_id(), armed.capability(), session_start())
            .await
            .unwrap(),
        ProviderLifecycleIngressResult::Applied
    );
    assert_eq!(provider_event_count(&store, "agent-1").await, 2);
}

#[tokio::test]
async fn test_provider停止_永続化後の処理が同じsessionの操作lockを取得できる() {
    use providers::ProviderLifecycleEventRepository;
    use releashd::test_support::integration::{
        platform, providers, sessions, subscriptions, workspace,
    };

    struct StopTransaction {
        sessions: Arc<sessions::AgentSessionUsecase>,
        events: Arc<LocalProviderLifecycleEventRepository>,
        operations: platform::WorktreeOperations,
    }
    #[async_trait::async_trait]
    impl providers::ProviderExecutionTreeStopTransaction for StopTransaction {
        fn begin_worktree_mutation(
            &self,
            path: &str,
        ) -> Result<platform::WorktreeMutationGuard, providers::ProviderLifecycleIngressUsecaseError>
        {
            self.operations
                .mutate(path)
                .map_err(|_| providers::ProviderLifecycleIngressUsecaseError::Conflict)
        }
        async fn commit_provider_stop(
            &self,
            command: providers::ProviderExecutionTreeStopCommand,
            events: Vec<providers::ScopedProviderLifecycleEvent>,
        ) -> Result<
            std::pin::Pin<
                Box<
                    dyn std::future::Future<
                            Output = Result<(), providers::ProviderLifecycleIngressUsecaseError>,
                        > + Send,
                >,
            >,
            providers::ProviderLifecycleIngressUsecaseError,
        > {
            self.events.append(events).await.unwrap();
            let sessions = self.sessions.clone();
            let events = self.events.clone();
            Ok(Box::pin(async move {
                let _operation = sessions
                    .lock_operation(&command.agent_session_id)
                    .await
                    .unwrap();
                let session = sessions
                    .find(&command.agent_session_id)
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    session.session().provider_session_id(),
                    Some("provider-session")
                );
                let saved = events
                    .load_scope(&ProviderLifecycleScope::new(&command.agent_session_id).unwrap())
                    .await
                    .unwrap();
                assert!(saved.into_iter().any(|event| matches!(
                    event.into_parts().1,
                    providers::ProviderLifecycleEvent::StopObserved { .. }
                )));
                Ok(())
            }))
        }
    }

    // Given
    let (_directory, store, lifecycle) = setup_persistence_usecase();
    let lifecycle = Arc::new(lifecycle);
    let repository = Arc::new(sessions::LocalAgentSessionRepository::new(store.clone()));
    let sessions = Arc::new(sessions::test_sessions(
        repository.clone(),
        Arc::default(),
        Arc::default(),
        Arc::default(),
    ));
    sessions
        .create(
            "parent",
            workspace::WorkspaceIdentity::new("/repo"),
            "/repo/worktree",
            ProviderKind::Codex,
            sessions::session_location("parent"),
            "create",
        )
        .await
        .unwrap();
    let transaction = Arc::new(StopTransaction {
        sessions: sessions.clone(),
        events: Arc::new(LocalProviderLifecycleEventRepository::new(
            platform::shared().clone(),
            store.clone(),
            store.installation_id().to_string(),
        )),
        operations: platform::WorktreeOperations::default(),
    });
    let ingress = providers::ProviderLifecycleIngressUsecase::new(
        Arc::new(providers::LocalProviderPayloadInterpreter),
        Arc::new(platform::RandomIdentityIssuer),
        lifecycle.clone(),
        sessions,
        Arc::new(providers::ProviderHookHealthUsecase::new(Arc::new(
            sessions::MemoryHookHealthRepository::default(),
        ))),
        (repository, transaction),
        subscriptions::test_subscriptions(),
    );
    let slot = providers::ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new("parent").unwrap();
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    ingress
        .receive(
            &slot,
            armed.capability(),
            ProviderLifecycleSignal::session_started(
                armed.binding_id(),
                ProviderKind::Codex,
                scope.clone(),
                "provider-session",
                Some("/provider/rollout.jsonl"),
            )
            .unwrap(),
        )
        .await
        .unwrap();

    // When
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        ingress.receive(
            &slot,
            armed.capability(),
            ProviderLifecycleSignal::stop_observed(
                armed.binding_id(),
                ProviderKind::Codex,
                scope,
                "provider-session",
                None,
            )
            .unwrap(),
        ),
    )
    .await;

    // Then
    assert_eq!(
        result.expect("永続化後の処理がSession操作lockを再取得して完了する"),
        Ok(ProviderLifecycleIngressResult::Applied)
    );
}

#[tokio::test]
async fn test_codex開始通知_会話ファイルのパスなしの通知が先に届いても本来の会話が紐付きstopを受け入れる(
) {
    use releashd::test_support::{
        agent_session_tui_acceptance::AcceptanceProvider,
        integration::providers::{self, ProviderPayloadReceiver},
        workflow_control_plane_acceptance::WorkflowControlPlaneAcceptanceHost,
    };
    use std::os::unix::fs::PermissionsExt;

    // Given
    let root = tempdir().unwrap();
    git2::Repository::init(root.path()).unwrap();
    let executable = root.path().join("codex");
    fs::write(&executable, "#!/bin/sh\nexec cat\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
    let host = WorkflowControlPlaneAcceptanceHost::start_codex(root.path(), executable).unwrap();
    let tree = host
        .start_auto_workflow(root.path().to_str().unwrap(), AcceptanceProvider::Codex)
        .await
        .unwrap();
    let execution = host.execution_direct(&tree).await.unwrap().unwrap();
    let session = execution.node_executions[0]
        .agent_session_id
        .as_deref()
        .unwrap();
    let ingress = &host.provider_ingress;
    let lifecycle = &host.provider_launch_bindings;
    let slot = providers::ProviderLifecycleSlotId::new("slot").unwrap();
    let scope = ProviderLifecycleScope::new(session).unwrap();
    let armed = lifecycle
        .arm(slot.clone(), ProviderKind::Codex, scope.clone())
        .await
        .unwrap();
    let input = |payload: &'static [u8]| providers::ProviderPayloadInput {
        provider: ProviderKind::Codex,
        binding_id: armed.binding_id(),
        scope: scope.clone(),
        payload,
    };
    let bound = || host.provider_session_id(session);

    // When
    let pathless_start = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"other-thread",
                    "transcript_path":null,
                    "cwd":"/codex/memories",
                    "hook_event_name":"SessionStart",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "source":"startup"
                }"#,
            ),
        )
        .await;
    let bound_after_pathless_start = bound().await;
    let conversation_start = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"conversation",
                    "transcript_path":"/codex/sessions/rollout-conversation.jsonl",
                    "cwd":"/repo/worktree",
                    "hook_event_name":"SessionStart",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "source":"startup"
                }"#,
            ),
        )
        .await
        .map(|(result, _)| result);
    let bound_after_conversation_start = bound().await;
    let stop = ingress
        .receive_payload(
            &slot,
            armed.capability(),
            input(
                br#"{
                    "session_id":"conversation",
                    "turn_id":"turn-1",
                    "transcript_path":"/codex/sessions/rollout-conversation.jsonl",
                    "cwd":"/repo/worktree",
                    "hook_event_name":"Stop",
                    "model":"gpt-5",
                    "permission_mode":"default",
                    "stop_hook_active":false,
                    "last_assistant_message":null
                }"#,
            ),
        )
        .await
        .map(|(result, _)| result);

    // Then
    assert_eq!(
        (
            pathless_start,
            bound_after_pathless_start,
            conversation_start,
            bound_after_conversation_start,
            stop,
        ),
        (
            Ok((ProviderLifecycleIngressResult::Ignored, false)),
            None,
            Ok(ProviderLifecycleIngressResult::Applied),
            Some("conversation".to_string()),
            Ok(ProviderLifecycleIngressResult::Applied),
        )
    );
    host.shutdown().await.unwrap();
}
