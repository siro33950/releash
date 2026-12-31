use releashd::test_support::terminal_subscription_acceptance::TerminalSubscription as TerminalSurfaceWireAttachment;
use releashd::test_support::wait_until;
#[path = "agent_tui_fixture.rs"]
mod agent_tui_fixture;

use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_tui_fixture::{fixture_process_shell_command, FixtureLifecycleCommand, FixturePlan};
use releashd::test_support::agent_session_tui_acceptance::{
    AcceptanceAgentSessionAvailability, AcceptanceProvider, AgentSessionTuiAcceptanceConfig,
};
use releashd::test_support::terminal_surface::{
    TerminalSurfaceOwnerV1, TerminalSurfaceStreamItemV1,
};
use releashd::test_support::workflow_control_plane_acceptance::{
    AcceptanceNodeExecution, AcceptanceNodeExecutionStatus, AcceptanceNodeKind,
    AcceptanceWorkflowExecution, AcceptanceWorkflowExecutionStatus, AcceptanceWorkspaceNodeStatus,
    WorkflowControlPlaneAcceptanceHost,
};

fn provider_name(provider: AcceptanceProvider) -> &'static str {
    match provider {
        AcceptanceProvider::Claude => "claude",
        AcceptanceProvider::Codex => "codex",
    }
}

fn install_fixture_executable(
    directory: &Path,
    name: &str,
    provider: AcceptanceProvider,
    input_lines: usize,
) -> PathBuf {
    let executable = directory.join(name);
    let command = fixture_process_shell_command(&FixturePlan {
        input_lines,
        alternate_screen: true,
        emit_input_completion_marker: true,
        lifecycle_command: Some(FixtureLifecycleCommand {
            executable: env!("CARGO_BIN_EXE_releash-agent-tui-fixture").to_string(),
            arguments: vec![
                "hook".to_string(),
                "receive".to_string(),
                "--provider".to_string(),
                provider_name(provider).to_string(),
            ],
            environment: vec![],
        }),
        ..FixturePlan::new(name, vec![])
    });
    let initial_instruction_argument = match provider {
        AcceptanceProvider::Claude => "if [ \"$#\" -eq 5 ]; then initial_instruction=$5; fi",
        AcceptanceProvider::Codex => {
            r#"while [ "$1" = "-c" ]; do shift 2; done
if [ "$#" -eq 1 ]; then initial_instruction=$1; fi"#
        }
    };
    std::fs::write(
        &executable,
        format!(
            "#!/bin/sh\ntrap '' INT\ninitial_instruction=\n{initial_instruction_argument}\nif [ -n \"$initial_instruction\" ]; then\n  {{ printf '\\033[200~%s\\033[201~\\n' \"$initial_instruction\"; cat; }} | {command}\nelse\n  {command}\nfi\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).unwrap();
    }
    executable
}

fn host(root: &Path, input_lines: usize) -> WorkflowControlPlaneAcceptanceHost {
    git2::Repository::init(root).unwrap();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = install_fixture_executable(
        &bin,
        "claude-workflow-fixture",
        AcceptanceProvider::Claude,
        input_lines,
    );
    let codex = install_fixture_executable(
        &bin,
        "codex-workflow-fixture",
        AcceptanceProvider::Codex,
        input_lines,
    );
    let config = AgentSessionTuiAcceptanceConfig {
        data_dir: agent_tui_fixture::provider_data_dir(root),
        claude_executable: Some(claude),
        codex_executable: Some(codex),
        provider_search_path: None,
        provider_refresh_search_path: None,
        claude_config_dir: root.join("claude-home"),
        codex_home: root.join("codex-home"),
    };
    WorkflowControlPlaneAcceptanceHost::start(config).unwrap()
}

fn owner(worktree_path: &str, session_id: &str) -> TerminalSurfaceOwnerV1 {
    TerminalSurfaceOwnerV1::Session {
        workspace_path: worktree_path.to_string(),
        session_id: session_id.to_string(),
    }
}

async fn receive_until(attachment: &mut TerminalSurfaceWireAttachment, needle: &str) {
    receive_until_all(attachment, &[needle]).await;
}

/// 1 つの accumulator で全 needle を待つ。複数の期待出力が同じ Snapshot や
/// 同じ出力 batch に載って届いても取りこぼさない。
async fn receive_until_all(
    attachment: &mut TerminalSurfaceWireAttachment,
    needles: &[&str],
) -> String {
    let mut output = String::new();
    wait_until(
        Duration::from_secs(10),
        &format!("terminal output contains {needles:?}"),
        async || attachment.next().await.expect("Terminal Surface stream"),
        |item| {
            match item {
                TerminalSurfaceStreamItemV1::Snapshot { surface } => {
                    output.push_str(&surface.terminal_surface.replay)
                }
                TerminalSurfaceStreamItemV1::Output { data, .. } => output.push_str(data),
                _ => {}
            }
            needles.iter().all(|needle| output.contains(needle))
        },
    )
    .await;
    output
}

fn write_hook(
    host: &WorkflowControlPlaneAcceptanceHost,
    owner: &TerminalSurfaceOwnerV1,
    payload: &serde_json::Value,
) {
    host.terminal()
        .write(
            owner.clone(),
            &format!("releash-fixture-hook-json:{payload}\r"),
        )
        .unwrap();
}

async fn send_hook(
    host: &WorkflowControlPlaneAcceptanceHost,
    terminal: &mut TerminalSurfaceWireAttachment,
    owner: &TerminalSurfaceOwnerV1,
    payload: serde_json::Value,
) {
    write_hook(host, owner, &payload);
    // node を終端させる Stop では、commit 後の停止 effect が結果行の出力より先に
    // PTY を閉じることがある。terminal の終了通知を commit 完了の証拠として扱う。
    let mut output = String::new();
    wait_until(
        Duration::from_secs(10),
        "lifecycle command result or terminal exit",
        async || terminal.next().await,
        |item| {
            match item {
                Some(TerminalSurfaceStreamItemV1::Snapshot { surface }) => {
                    if surface.is_exited {
                        return true;
                    }
                    output.push_str(&surface.terminal_surface.replay)
                }
                Some(TerminalSurfaceStreamItemV1::Output { data, .. }) => output.push_str(data),
                Some(TerminalSurfaceStreamItemV1::Exit { .. }) | None => return true,
                Some(_) => {}
            }
            output.contains("releash-fixture-lifecycle-command-result:")
        },
    )
    .await;
}

async fn wait_for_execution_status(
    host: &WorkflowControlPlaneAcceptanceHost,
    execution_id: &str,
    status: AcceptanceWorkflowExecutionStatus,
) -> AcceptanceWorkflowExecution {
    wait_until(
        Duration::from_secs(10),
        &format!("execution {execution_id} status {status:?}"),
        async || host.execution(execution_id).await.unwrap(),
        |actual| {
            actual
                .as_ref()
                .is_some_and(|execution| execution.status == status)
        },
    )
    .await
    .unwrap()
}

async fn wait_for_agent_session_lifecycle(
    host: &WorkflowControlPlaneAcceptanceHost,
    agent_session_id: &str,
    lifecycle: AcceptanceAgentSessionAvailability,
) {
    wait_until(
        Duration::from_secs(10),
        &format!("session {agent_session_id} lifecycle {lifecycle:?}"),
        async || {
            host.agent_session_lifecycle(agent_session_id)
                .await
                .unwrap()
        },
        |actual| *actual == Some(lifecycle),
    )
    .await;
}

async fn associate_provider_session(
    host: &WorkflowControlPlaneAcceptanceHost,
    terminal: &mut TerminalSurfaceWireAttachment,
    owner: &TerminalSurfaceOwnerV1,
    provider_session_id: &str,
) {
    send_hook(
        host,
        terminal,
        owner,
        serde_json::json!({
            "session_id": provider_session_id,
            "transcript_path": format!("provider://fixture/{provider_session_id}"),
            "hook_event_name": "SessionStart"
        }),
    )
    .await;
}

async fn emit_provider_stop(
    host: &WorkflowControlPlaneAcceptanceHost,
    terminal: &mut TerminalSurfaceWireAttachment,
    owner: &TerminalSurfaceOwnerV1,
    provider_session_id: &str,
) {
    send_hook(
        host,
        terminal,
        owner,
        serde_json::json!({
            "session_id": provider_session_id,
            "transcript_path": format!("provider://fixture/{provider_session_id}"),
            "hook_event_name": "Stop"
        }),
    )
    .await;
}

async fn emit_provider_working(
    host: &WorkflowControlPlaneAcceptanceHost,
    terminal: &mut TerminalSurfaceWireAttachment,
    owner: &TerminalSurfaceOwnerV1,
    provider_session_id: &str,
) {
    send_hook(
        host,
        terminal,
        owner,
        serde_json::json!({
            "session_id": provider_session_id,
            "transcript_path": format!("provider://fixture/{provider_session_id}"),
            "hook_event_name": "UserPromptSubmit"
        }),
    )
    .await;
}

async fn wait_for_attached_nodes(
    host: &WorkflowControlPlaneAcceptanceHost,
    execution_id: &str,
    count: usize,
) -> AcceptanceWorkflowExecution {
    wait_until(
        Duration::from_secs(10),
        &format!("execution {execution_id} with {count} nodes and attached sessions"),
        async || host.execution(execution_id).await.unwrap().unwrap(),
        |execution| {
            execution.node_executions.len() == count
                && execution.node_executions.iter().all(|node| {
                    node.kind != AcceptanceNodeKind::Session || node.agent_session_id.is_some()
                })
        },
    )
    .await
}

fn leaf_nodes(execution: &AcceptanceWorkflowExecution) -> Vec<AcceptanceNodeExecution> {
    execution
        .node_executions
        .iter()
        .filter(|node| {
            matches!(
                node.kind,
                AcceptanceNodeKind::Session | AcceptanceNodeKind::Command
            )
        })
        .cloned()
        .collect()
}

async fn wait_for_leaf_session_attachment(
    host: &WorkflowControlPlaneAcceptanceHost,
    execution_id: &str,
    leaf_index: usize,
) -> AcceptanceNodeExecution {
    wait_until(
        Duration::from_secs(10),
        &format!("execution {execution_id} with session on leaf {leaf_index}"),
        async || {
            leaf_nodes(&host.execution(execution_id).await.unwrap().unwrap())
                .into_iter()
                .nth(leaf_index)
        },
        |leaf| {
            leaf.as_ref()
                .is_some_and(|node| node.agent_session_id.is_some())
        },
    )
    .await
    .unwrap()
}

#[derive(Clone, Copy)]
enum SignalOrder {
    SubmitThenStop,
    StopThenSubmit,
}

#[test]
fn test_workflow_terminal_spawn失敗を実行収束経路からruntime_failureへ保存する() {
    agent_tui_fixture::run_provider_test(
        run_workflow_terminal_spawn失敗を実行収束経路からruntime_failureへ保存する(),
    );
}

async fn run_workflow_terminal_spawn失敗を実行収束経路からruntime_failureへ保存する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("terminal-spawn-failure-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let executable = root.path().join("bin/claude-workflow-fixture");
        let mut permissions = std::fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o644);
        std::fs::set_permissions(executable, permissions).unwrap();
    }

    // When
    let execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let runtime_failure = wait_until(
        Duration::from_secs(10),
        "RuntimeFailureObservedFact must be appended",
        async || {
            let events = host.workflow_log(&execution_id).await.unwrap();
            events
                .into_iter()
                .find(|event| event["event"] == "runtime_failure_observed")
        },
        Option::is_some,
    )
    .await
    .unwrap();

    // Then
    assert_eq!(runtime_failure["kind"], "session");
    let failure_reason = runtime_failure["reason"].as_str().unwrap();
    let execution = host.execution(&execution_id).await.unwrap().unwrap();
    let agent_session_id = leaf_nodes(&execution)[0].agent_session_id.clone().unwrap();
    assert!(failure_reason.starts_with(&format!(
        "workflow runtime activation failed: activate Workflow AgentSession '{agent_session_id}': Failed to spawn shell:"
    )));
    assert!(failure_reason.contains("Permission denied"));

    host.shutdown().await.unwrap();
}

#[test]
fn test_fanout_受理した33個sessionは同一worktreeで全て起動するか実行前に拒否する() {
    agent_tui_fixture::run_provider_test(run_fanout_受理した33個sessionは同一worktreeで全て起動するか実行前に拒否する());
}

async fn run_fanout_受理した33個sessionは同一worktreeで全て起動するか実行前に拒否する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("default-cap-fanout-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 1);

    // When
    let execution_id = host
        .start_default_capacity_fanout_workflow(&worktree)
        .await
        .expect("33 child fanout must pass definition validation");
    let (observed, log, all_started) = wait_until(
        Duration::from_secs(10),
        "fanout starts 33 sessions or reports runtime failure",
        async || {
            let execution = host.execution(&execution_id).await.unwrap().unwrap();
            let leaves = leaf_nodes(&execution);
            let all_started = leaves.len() == 33
                && leaves.iter().all(|leaf| {
                    leaf.agent_session_id.as_deref().is_some_and(|session_id| {
                        host.terminal().get(owner(&worktree, session_id)).is_ok()
                    })
                });
            let log = host.workflow_log(&execution_id).await.unwrap();
            (execution, log, all_started)
        },
        |(_, log, started)| {
            *started
                || log
                    .iter()
                    .any(|event| event["event"] == "runtime_failure_observed")
        },
    )
    .await;
    // Then
    assert_eq!(leaf_nodes(&observed).len(), 33);
    assert!(all_started, "fanout failed to start: {log:?}");
    assert!(!log
        .iter()
        .any(|event| event["event"] == "runtime_failure_observed"));
    let serialized_log = serde_json::to_string(&log).unwrap();
    assert!(!serialized_log.contains("kind=per_worktree_cap"));
    assert!(!serialized_log.contains("kind=total_cap"));

    host.shutdown().await.unwrap();
}

async fn assert_hook_accepted(terminal: &mut TerminalSurfaceWireAttachment) {
    // fixture は RPC の失敗と拒否を stderr に出し、どちらも正常終了する。
    let accepted = agent_tui_fixture::FixtureLifecycleCommandResult {
        exit_code: 0,
        stdout: "{}".into(),
        stderr: String::new(),
    };
    let expected = format!(
        "{}{}",
        agent_tui_fixture::LIFECYCLE_COMMAND_RESULT_PREFIX,
        serde_json::to_string(&accepted).unwrap()
    );
    receive_until(terminal, &expected).await;
}

#[test]
fn test_会話の再開_パスが加わった開始通知とパスありなしの終了通知に受理結果を返す() {
    agent_tui_fixture::run_provider_test(run_会話の再開_パスが加わった開始通知とパスありなしの終了通知に受理結果を返す());
}

async fn run_会話の再開_パスが加わった開始通知とパスありなしの終了通知に受理結果を返す() {
    for stop_with_path in [true, false] {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let path = root.path().to_str().unwrap();
        let host = host(root.path(), 4);
        let session = host
            .launch_manual_agent_session(path, AcceptanceProvider::Claude, "resume-hook")
            .await
            .unwrap();
        let target = owner(path, &session);
        let mut terminal = host
            .terminal()
            .subscribe("initial".into(), target.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "claude-workflow-fixture 日本語").await;
        let mut payload = serde_json::json!({
            "hook_event_name": "SessionStart", "session_id": "provider-session-1"
        });
        write_hook(&host, &target, &payload);
        assert_hook_accepted(&mut terminal).await;
        host.archive_agent_session(&session).await.unwrap();
        host.restore_agent_session(&session).await.unwrap();

        // When
        host.resume_session_node(&session).await.unwrap();
        let mut resumed = host
            .terminal()
            .subscribe("resumed".into(), target.clone())
            .await
            .unwrap();
        host.terminal()
            .write(target.clone(), "after-resume\r")
            .unwrap();
        receive_until(&mut resumed, "received-0:after-resume").await;

        payload["transcript_path"] = "provider://fixture/provider-session-1".into();
        write_hook(&host, &target, &payload);

        // Then
        assert_hook_accepted(&mut resumed).await;

        // When
        payload["hook_event_name"] = "Stop".into();
        if !stop_with_path {
            payload.as_object_mut().unwrap().remove("transcript_path");
        }
        write_hook(&host, &target, &payload);

        // Then
        assert_hook_accepted(&mut resumed).await;
        host.shutdown().await.unwrap();
    }
}

#[test]
fn test_会話の再開_開始通知でパスが加わるとstopのパスの有無によらず提出済みnodeが完了する() {
    agent_tui_fixture::run_provider_test(run_会話の再開_開始通知でパスが加わるとstopのパスの有無によらず提出済みnodeが完了する());
}

async fn run_会話の再開_開始通知でパスが加わるとstopのパスの有無によらず提出済みnodeが完了する() {
    for stop_with_path in [true, false] {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let path = root.path().to_str().unwrap();
        let host = host(root.path(), 8);
        let id = host
            .start_auto_chain_workflow(path, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let first = wait_for_leaf_session_attachment(&host, &id, 0).await;
        let session = first.agent_session_id.clone().unwrap();
        let target = owner(path, &session);
        let mut terminal = host
            .terminal()
            .subscribe("initial".into(), target.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "claude-workflow-fixture 日本語").await;
        let conversation = "provider-session-1";
        write_hook(
            &host,
            &target,
            &serde_json::json!({
                "hook_event_name": "SessionStart", "session_id": conversation
            }),
        );
        assert_hook_accepted(&mut terminal).await;
        host.submit(&first.id).await.unwrap();
        host.terminal().kill(target.clone()).unwrap();
        assert_eq!(host.active_provider_process_count(), 0);

        // When
        host.resume_session_node(&first.id).await.unwrap();
        let mut resumed = host
            .terminal()
            .subscribe("resumed".into(), target.clone())
            .await
            .unwrap();
        host.terminal()
            .write(target.clone(), "after-resume\r")
            .unwrap();
        receive_until(&mut resumed, "received-0:after-resume").await;
        associate_provider_session(&host, &mut resumed, &target, conversation).await;
        if stop_with_path {
            emit_provider_stop(&host, &mut resumed, &target, conversation).await;
        } else {
            send_hook(
                &host,
                &mut resumed,
                &target,
                serde_json::json!({
                    "hook_event_name": "Stop", "session_id": conversation
                }),
            )
            .await;
        }

        // Then
        let advanced = wait_for_attached_nodes(&host, &id, 3).await;
        let leaves = leaf_nodes(&advanced);
        assert_eq!(leaves[0].id, first.id);
        assert_eq!(leaves[0].status, AcceptanceNodeExecutionStatus::Completed);
        assert_eq!(leaves[1].status, AcceptanceNodeExecutionStatus::Running);
        host.shutdown().await.unwrap();
    }
}

#[test]
fn test_atui_040_同時submit_stopは競合を利用者へ返さず一度だけ収束する() {
    agent_tui_fixture::run_provider_test(
        run_atui_040_同時submit_stopは競合を利用者へ返さず一度だけ収束する(),
    );
}

async fn run_atui_040_同時submit_stopは競合を利用者へ返さず一度だけ収束する() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("concurrent-signal-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_auto_chain_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let initial = wait_for_attached_nodes(&host, &execution_id, 2).await;
    let first = leaf_nodes(&initial)[0].clone();
    let session_id = first.agent_session_id.clone().unwrap();
    let terminal_owner = owner(&worktree, &session_id);
    let mut terminal = host
        .terminal()
        .subscribe("atui-040-concurrent".to_string(), terminal_owner.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(&host, &mut terminal, &terminal_owner, "provider-concurrent").await;

    let (submit, ()) = tokio::join!(
        host.submit(&first.id),
        emit_provider_stop(&host, &mut terminal, &terminal_owner, "provider-concurrent",),
    );
    submit.unwrap();

    let advanced = wait_for_attached_nodes(&host, &execution_id, 3).await;
    let leaves = leaf_nodes(&advanced);
    assert_eq!(leaves[0].status, AcceptanceNodeExecutionStatus::Completed);
    assert_eq!(leaves[1].status, AcceptanceNodeExecutionStatus::Running);
    host.shutdown().await.unwrap();
}

#[test]
fn test_atui_040_autoは両signal順序と重複に依存せず後続を一度だけ起動する() {
    agent_tui_fixture::run_provider_test(run_atui_040_autoは両signal順序と重複に依存せず後続を一度だけ起動する());
}

async fn run_atui_040_autoは両signal順序と重複に依存せず後続を一度だけ起動する() {
    for (index, order) in [SignalOrder::SubmitThenStop, SignalOrder::StopThenSubmit]
        .into_iter()
        .enumerate()
    {
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join(format!("worktree-{index}"));
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 8);
        let execution_id = host
            .start_auto_chain_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let initial = wait_for_attached_nodes(&host, &execution_id, 2).await;
        let first = leaf_nodes(&initial)[0].clone();
        let first_session_id = first.agent_session_id.clone().unwrap();
        let first_owner = owner(&worktree, &first_session_id);
        let mut first_terminal = host
            .terminal()
            .subscribe(format!("atui-040-first-{index}"), first_owner.clone())
            .await
            .unwrap();
        receive_until(&mut first_terminal, "releash-fixture-input-complete-0").await;
        associate_provider_session(
            &host,
            &mut first_terminal,
            &first_owner,
            &format!("provider-auto-{index}"),
        )
        .await;

        match order {
            SignalOrder::SubmitThenStop => {
                host.submit(&first.id).await.unwrap();
                host.submit(&first.id).await.unwrap();
            }
            SignalOrder::StopThenSubmit => {
                emit_provider_stop(
                    &host,
                    &mut first_terminal,
                    &first_owner,
                    &format!("provider-auto-{index}"),
                )
                .await;
                emit_provider_stop(
                    &host,
                    &mut first_terminal,
                    &first_owner,
                    &format!("provider-auto-{index}"),
                )
                .await;
            }
        }

        let partial = host.execution(&execution_id).await.unwrap().unwrap();
        let partial_leaves = leaf_nodes(&partial);
        assert_eq!(partial_leaves.len(), 1);
        assert_eq!(
            partial_leaves[0].status,
            AcceptanceNodeExecutionStatus::Running
        );
        assert_ne!(
            partial_leaves[0].submit_received,
            partial_leaves[0].stop_received
        );

        match order {
            SignalOrder::SubmitThenStop => {
                emit_provider_stop(
                    &host,
                    &mut first_terminal,
                    &first_owner,
                    &format!("provider-auto-{index}"),
                )
                .await;
            }
            SignalOrder::StopThenSubmit => {
                host.submit(&first.id).await.unwrap();
            }
        }

        let advanced = wait_for_attached_nodes(&host, &execution_id, 3).await;
        let advanced_leaves = leaf_nodes(&advanced);
        assert_eq!(
            advanced_leaves[0].status,
            AcceptanceNodeExecutionStatus::Completed
        );
        assert_eq!(
            advanced_leaves[1].status,
            AcceptanceNodeExecutionStatus::Running
        );
        let next_session_id = advanced_leaves[1].agent_session_id.as_ref().unwrap();
        assert_ne!(next_session_id, &first_session_id);
        wait_for_agent_session_lifecycle(
            &host,
            &first_session_id,
            AcceptanceAgentSessionAvailability::Paused,
        )
        .await;

        assert!(host.submit(&first.id).await.is_err());
        let after_duplicates = host.execution(&execution_id).await.unwrap().unwrap();
        let after_duplicate_leaves = leaf_nodes(&after_duplicates);
        assert_eq!(after_duplicate_leaves.len(), 2);
        assert_eq!(after_duplicate_leaves[1].id, advanced_leaves[1].id);
        host.shutdown().await.unwrap();
    }
}

#[test]
fn test_atui_041_approvalは両signal成立後だけ対象nodeを承認できる() {
    agent_tui_fixture::run_provider_test(
        run_atui_041_approvalは両signal成立後だけ対象nodeを承認できる(),
    );
}

async fn run_atui_041_approvalは両signal成立後だけ対象nodeを承認できる() {
    for (index, order) in [SignalOrder::SubmitThenStop, SignalOrder::StopThenSubmit]
        .into_iter()
        .enumerate()
    {
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join(format!("approval-worktree-{index}"));
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 8);
        let execution_id = host
            .start_approval_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let initial = wait_for_attached_nodes(&host, &execution_id, 1).await;
        let node = initial.node_executions[0].clone();
        let session_id = node.agent_session_id.clone().unwrap();
        let terminal_owner = owner(&worktree, &session_id);
        let mut terminal = host
            .terminal()
            .subscribe(format!("atui-041-{index}"), terminal_owner.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
        associate_provider_session(
            &host,
            &mut terminal,
            &terminal_owner,
            &format!("provider-approval-{index}"),
        )
        .await;

        match order {
            SignalOrder::SubmitThenStop => {
                host.submit(&node.id).await.unwrap();
            }
            SignalOrder::StopThenSubmit => {
                emit_provider_stop(
                    &host,
                    &mut terminal,
                    &terminal_owner,
                    &format!("provider-approval-{index}"),
                )
                .await;
            }
        }
        let partial = host.execution(&execution_id).await.unwrap().unwrap();
        assert_eq!(
            partial.node_executions[0].status,
            AcceptanceNodeExecutionStatus::Running
        );
        assert!(!partial.node_executions[0].can_approve);

        match order {
            SignalOrder::SubmitThenStop => {
                emit_provider_stop(
                    &host,
                    &mut terminal,
                    &terminal_owner,
                    &format!("provider-approval-{index}"),
                )
                .await;
            }
            SignalOrder::StopThenSubmit => {
                host.submit(&node.id).await.unwrap();
            }
        }
        let waiting = host.execution(&execution_id).await.unwrap().unwrap();
        assert_eq!(
            waiting.node_executions[0].status,
            AcceptanceNodeExecutionStatus::WaitingApproval
        );
        assert!(waiting.node_executions[0].can_approve);
        assert_eq!(
            host.agent_session_lifecycle(&session_id).await.unwrap(),
            Some(AcceptanceAgentSessionAvailability::Open)
        );
        host.terminal()
            .write(
                terminal_owner.clone(),
                &format!("waiting-approval-follow-up-{index}\r"),
            )
            .unwrap();
        receive_until(
            &mut terminal,
            &format!("waiting-approval-follow-up-{index}"),
        )
        .await;
        host.approve(&execution_id, &node.id).await.unwrap();
        wait_for_execution_status(
            &host,
            &execution_id,
            AcceptanceWorkflowExecutionStatus::Completed,
        )
        .await;
        host.shutdown().await.unwrap();
    }
}

#[test]
fn test_atui_041_fanout兄弟は独立し全子成功時だけ一度完了する() {
    agent_tui_fixture::run_provider_test(
        run_atui_041_fanout兄弟は独立し全子成功時だけ一度完了する(),
    );
}

async fn run_atui_041_fanout兄弟は独立し全子成功時だけ一度完了する() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("fanout-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_approval_fanout_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let initial = wait_for_attached_nodes(&host, &execution_id, 3).await;
    let children = initial
        .node_executions
        .iter()
        .filter(|node| node.agent_session_id.is_some())
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 2);
    let first = children[0].clone();
    let second = children[1].clone();
    let first_owner = owner(&worktree, first.agent_session_id.as_deref().unwrap());
    let second_owner = owner(&worktree, second.agent_session_id.as_deref().unwrap());
    let mut first_terminal = host
        .terminal()
        .subscribe("atui-041-fanout-first".to_string(), first_owner.clone())
        .await
        .unwrap();
    let mut second_terminal = host
        .terminal()
        .subscribe("atui-041-fanout-second".to_string(), second_owner.clone())
        .await
        .unwrap();
    receive_until(&mut first_terminal, "releash-fixture-input-complete-0").await;
    receive_until(&mut second_terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut first_terminal,
        &first_owner,
        "provider-fanout-first",
    )
    .await;
    associate_provider_session(
        &host,
        &mut second_terminal,
        &second_owner,
        "provider-fanout-second",
    )
    .await;

    host.submit(&first.id).await.unwrap();
    emit_provider_stop(
        &host,
        &mut first_terminal,
        &first_owner,
        "provider-fanout-first",
    )
    .await;
    let first_waiting = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        first_waiting
            .node_executions
            .iter()
            .find(|node| node.id == first.id)
            .unwrap()
            .status,
        AcceptanceNodeExecutionStatus::WaitingApproval,
    );
    assert_eq!(
        first_waiting
            .node_executions
            .iter()
            .find(|node| node.id == second.id)
            .unwrap()
            .status,
        AcceptanceNodeExecutionStatus::Running,
    );
    host.approve(&execution_id, &first.id).await.unwrap();
    let one_succeeded = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        one_succeeded
            .node_executions
            .iter()
            .find(|node| node.id == second.id)
            .unwrap()
            .status,
        AcceptanceNodeExecutionStatus::Running,
    );
    assert_ne!(
        one_succeeded.status,
        AcceptanceWorkflowExecutionStatus::Completed
    );

    host.submit(&second.id).await.unwrap();
    emit_provider_stop(
        &host,
        &mut second_terminal,
        &second_owner,
        "provider-fanout-second",
    )
    .await;
    host.approve(&execution_id, &second.id).await.unwrap();
    let completed = wait_for_execution_status(
        &host,
        &execution_id,
        AcceptanceWorkflowExecutionStatus::Completed,
    )
    .await;
    assert_eq!(
        completed
            .node_executions
            .iter()
            .filter(|node| node.status == AcceptanceNodeExecutionStatus::Completed)
            .count(),
        3,
    );
    host.shutdown().await.unwrap();
}

#[test]
fn test_atui_042_片側signalは再起動後も同じattemptへ復元される() {
    agent_tui_fixture::run_provider_test(
        run_atui_042_片側signalは再起動後も同じattemptへ復元される(),
    );
}

async fn run_atui_042_片側signalは再起動後も同じattemptへ復元される() {
    for (index, signal) in [SignalOrder::SubmitThenStop, SignalOrder::StopThenSubmit]
        .into_iter()
        .enumerate()
    {
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join(format!("restart-worktree-{index}"));
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host_before = host(root.path(), 5);
        let execution_id = host_before
            .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let initial = wait_for_attached_nodes(&host_before, &execution_id, 1).await;
        let node = initial.node_executions[0].clone();
        let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
        let mut terminal = host_before
            .terminal()
            .subscribe(format!("atui-042-restart-{index}"), terminal_owner.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
        associate_provider_session(
            &host_before,
            &mut terminal,
            &terminal_owner,
            &format!("provider-restart-{index}"),
        )
        .await;
        match signal {
            SignalOrder::SubmitThenStop => host_before.submit(&node.id).await.unwrap(),
            SignalOrder::StopThenSubmit => {
                emit_provider_stop(
                    &host_before,
                    &mut terminal,
                    &terminal_owner,
                    &format!("provider-restart-{index}"),
                )
                .await;
            }
        }
        let before = host_before.execution(&execution_id).await.unwrap().unwrap();
        assert_eq!(before.node_executions[0].id, node.id);
        assert_ne!(
            before.node_executions[0].submit_received,
            before.node_executions[0].stop_received
        );
        host_before.shutdown().await.unwrap();

        let host_after = host(root.path(), 5);
        host_after.recover_startup().await.unwrap();
        let recovered = host_after.execution(&execution_id).await.unwrap().unwrap();
        assert_eq!(recovered.node_executions[0].id, node.id);
        assert_eq!(
            recovered.node_executions[0].submit_received,
            before.node_executions[0].submit_received
        );
        assert_eq!(
            recovered.node_executions[0].stop_received,
            before.node_executions[0].stop_received
        );
        assert_eq!(
            recovered.node_executions[0].status,
            AcceptanceNodeExecutionStatus::Running
        );
        host_after.shutdown().await.unwrap();
    }
}

#[test]
fn test_issue_1958_session起動木は完了済みnodeへのsubmitとretryを拒否しstopで緑になる() {
    agent_tui_fixture::run_provider_test(run_issue_1958_session起動木は完了済みnodeへのsubmitとretryを拒否しstopで緑になる());
}

async fn run_issue_1958_session起動木は完了済みnodeへのsubmitとretryを拒否しstopで緑になる() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("standalone-session-tree");
    let provider_launch_root =
        agent_tui_fixture::provider_data_dir(root.path()).join("provider-launches");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 4);
    let session_id = host
        .launch_manual_agent_session(
            &worktree,
            AcceptanceProvider::Claude,
            "issue-1696-standalone",
        )
        .await
        .unwrap();
    let terminal_owner = owner(&worktree, &session_id);
    let mut terminal = host
        .terminal()
        .subscribe("issue-1696-standalone".to_string(), terminal_owner.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "claude-workflow-fixture 日本語").await;
    host.terminal()
        .write(terminal_owner.clone(), "standalone-input\r")
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(&host, &mut terminal, &terminal_owner, "provider-issue-1696").await;
    assert!(host
        .agent_session_has_active_launch_binding(&session_id)
        .await
        .unwrap());
    assert_eq!(host.active_provider_process_count(), 1);
    assert!(provider_launch_root.read_dir().unwrap().next().is_some());
    // When
    let submit_error = host.submit(&session_id).await.unwrap_err();
    // Then
    assert!(
        submit_error.contains("failed_precondition"),
        "{submit_error}"
    );
    let before_retry = host.execution_direct(&session_id).await.unwrap().unwrap();
    assert_eq!(before_retry.node_executions.len(), 1);
    assert_eq!(
        before_retry.node_executions[0].status,
        AcceptanceNodeExecutionStatus::Completed
    );
    assert!(!before_retry.node_executions[0].submit_received);
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );

    let local_api_error = host.retry(&session_id, &session_id).await.unwrap_err();
    assert!(
        local_api_error.contains("failed_precondition"),
        "{local_api_error}"
    );
    assert_eq!(
        host.execution_direct(&session_id).await.unwrap().unwrap(),
        before_retry
    );
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );

    let tauri_error = host
        .retry_workspace_node_from_tauri(&worktree, &session_id)
        .await
        .unwrap_err();
    assert!(
        tauri_error.contains("Only an unfinished Command without a process can be retried"),
        "{tauri_error}"
    );
    assert_eq!(
        host.execution_direct(&session_id).await.unwrap().unwrap(),
        before_retry
    );
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );

    // When
    emit_provider_stop(&host, &mut terminal, &terminal_owner, "provider-issue-1696").await;
    // Then
    assert_eq!(
        host.workspace_node_status(&session_id).await.unwrap(),
        Some(AcceptanceWorkspaceNodeStatus::Idle)
    );
    let after_stop = host.execution_direct(&session_id).await.unwrap().unwrap();
    assert_eq!(
        after_stop.node_executions[0].status,
        AcceptanceNodeExecutionStatus::Completed
    );
    assert!(!after_stop.node_executions[0].submit_received);
    assert!(!after_stop.node_executions[0].stop_received);
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );
    assert!(host.terminal().get(terminal_owner).is_ok());
    assert!(host
        .agent_session_has_active_launch_binding(&session_id)
        .await
        .unwrap());
    assert!(provider_launch_root.read_dir().unwrap().next().is_some());
    assert_eq!(host.active_provider_process_count(), 1);

    host.shutdown().await.unwrap();
}

#[test]
fn test_issue_1826_session木はarchiveで停止しrestore後に手動resumeできる() {
    agent_tui_fixture::run_provider_test(
        run_issue_1826_session木はarchiveで停止しrestore後に手動resumeできる(),
    );
}

async fn run_issue_1826_session木はarchiveで停止しrestore後に手動resumeできる() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("standalone-archive-restore");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 4);
    let session_id = host
        .launch_manual_agent_session(
            &worktree,
            AcceptanceProvider::Codex,
            "issue-1696-archive-restore",
        )
        .await
        .unwrap();
    let terminal_owner = owner(&worktree, &session_id);
    let mut terminal = host
        .terminal()
        .subscribe(
            "issue-1696-archive-restore".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut terminal, "codex-workflow-fixture 日本語").await;
    host.terminal()
        .write(terminal_owner.clone(), "archive-restore-input\r")
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1696-archive-restore",
    )
    .await;

    // When
    host.archive_agent_session(&session_id).await.unwrap();
    // Then
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Archived)
    );
    assert!(host.execution_direct(&session_id).await.unwrap().is_none());
    assert_eq!(host.active_provider_process_count(), 0);
    assert!(!host
        .agent_session_has_active_launch_binding(&session_id)
        .await
        .unwrap());
    // When
    host.restore_agent_session(&session_id).await.unwrap();
    // Then
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Paused)
    );
    assert_eq!(host.active_provider_process_count(), 0);
    assert!(host.terminal().get(terminal_owner.clone()).is_err());
    // When
    host.resume_session_node(&session_id).await.unwrap();
    // Then
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );
    assert_eq!(host.active_provider_process_count(), 1);
    let mut resumed_terminal = host
        .terminal()
        .subscribe(
            "issue-1826-manual-resume".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut resumed_terminal, "codex-workflow-fixture 日本語").await;
    host.terminal()
        .write(terminal_owner.clone(), "resumed-session-input\r")
        .unwrap();
    receive_until_all(
        &mut resumed_terminal,
        &[
            "received-0:resumed-session-input",
            "releash-fixture-input-complete-0",
        ],
    )
    .await;
    // When
    host.archive_agent_session(&session_id).await.unwrap();
    // Then
    assert_eq!(host.active_provider_process_count(), 0);

    host.shutdown().await.unwrap();
}

#[test]
fn test_issue_1700_stopとworkingを何度往復してもrunning_nodeの分類と事実を更新する() {
    agent_tui_fixture::run_provider_test(run_issue_1700_stopとworkingを何度往復してもrunning_nodeの分類と事実を更新する());
}

async fn run_issue_1700_stopとworkingを何度往復してもrunning_nodeの分類と事実を更新する() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("repeated-stop-activity");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
    let node = running.node_executions[0].clone();
    let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
    let mut terminal = host
        .terminal()
        .subscribe(
            "issue-1700-repeated-stop".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1700-repeated-stop",
    )
    .await;

    for expected_stop_count in 1..=3 {
        emit_provider_working(
            &host,
            &mut terminal,
            &terminal_owner,
            "provider-issue-1700-repeated-stop",
        )
        .await;
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Active)
        );

        emit_provider_stop(
            &host,
            &mut terminal,
            &terminal_owner,
            "provider-issue-1700-repeated-stop",
        )
        .await;
        let after_stop = host.execution(&execution_id).await.unwrap().unwrap();
        assert_eq!(
            after_stop.node_executions[0].status,
            AcceptanceNodeExecutionStatus::Running
        );
        assert!(after_stop.node_executions[0].stop_received);
        assert!(!after_stop.node_executions[0].submit_received);
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Attention)
        );
        assert_eq!(
            host.execution_fact_event_types(&execution_id)
                .await
                .unwrap()
                .iter()
                .filter(|event| event.as_str() == "stop_received")
                .count(),
            expected_stop_count
        );
    }

    host.shutdown().await.unwrap();
}

#[test]
fn test_会話の活動_codexがエラーで応答を終えると提出前のnodeがattentionになる() {
    agent_tui_fixture::run_provider_test(
        run_会話の活動_codexがエラーで応答を終えると提出前のnodeがattentionになる(),
    );
}

async fn run_会話の活動_codexがエラーで応答を終えると提出前のnodeがattentionになる() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("codex-error-turn");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Codex)
        .await
        .unwrap();
    let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
    let node = running.node_executions[0].clone();
    let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
    let mut terminal = host
        .terminal()
        .subscribe(
            "issue-1726-codex-error-turn".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1726-codex-error-turn",
    )
    .await;
    host.terminal()
        .write(
            terminal_owner.clone(),
            "\x1b]7501;state=working:app=codex\x1b\\\r",
        )
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-2").await;
    let active = wait_until(
        Duration::from_secs(10),
        "node status Active after Codex reported working",
        async || host.workspace_node_status(&node.id).await.unwrap(),
        |status| *status == Some(AcceptanceWorkspaceNodeStatus::Active),
    )
    .await;
    assert_eq!(active, Some(AcceptanceWorkspaceNodeStatus::Active));

    // When — Codex は、エラーで応答を終えると Stop hook を出さず、端末に OSC 7501 の error を出す
    host.terminal()
        .write(
            terminal_owner.clone(),
            "\x1b]7501;state=error:app=codex\x1b\\\r",
        )
        .unwrap();
    receive_until_all(
        &mut terminal,
        &[
            "\x1b]7501;state=error:app=codex\x1b\\",
            "releash-fixture-input-complete-3",
        ],
    )
    .await;

    // Then
    wait_until(
        Duration::from_secs(10),
        "node status Attention after Codex reported an error turn",
        async || host.workspace_node_status(&node.id).await.unwrap(),
        |status| *status == Some(AcceptanceWorkspaceNodeStatus::Attention),
    )
    .await;

    host.shutdown().await.unwrap();
}

#[test]
fn test_会話の活動_端末を購読していない提出済みの会話がエラーで黄になり完了しない() {
    agent_tui_fixture::run_provider_test(async {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join("codex-submitted");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 8);
        let execution_id = host
            .start_auto_workflow(&worktree, AcceptanceProvider::Codex)
            .await
            .unwrap();
        let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
        let node = &running.node_executions[0];
        let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
        let mut terminal = host
            .terminal()
            .subscribe("submitted".into(), terminal_owner.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
        associate_provider_session(&host, &mut terminal, &terminal_owner, "provider-submitted")
            .await;
        drop(terminal);
        host.terminal()
            .write(
                terminal_owner.clone(),
                "\x1b]7501;state=working:app=codex\x1b\\\r",
            )
            .unwrap();
        wait_until(
            Duration::from_secs(10),
            "working without terminal subscription",
            async || host.workspace_node_status(&node.id).await.unwrap(),
            |status| *status == Some(AcceptanceWorkspaceNodeStatus::Active),
        )
        .await;
        host.submit(&node.id).await.unwrap();
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Active)
        );

        // When
        host.terminal()
            .write(terminal_owner, "\x1b]7501;state=error:app=codex\x1b\\\r")
            .unwrap();

        // Then
        wait_until(
            Duration::from_secs(10),
            "submitted node awaiting instruction",
            async || host.workspace_node_status(&node.id).await.unwrap(),
            |status| *status == Some(AcceptanceWorkspaceNodeStatus::Attention),
        )
        .await;
        let execution = host.execution(&execution_id).await.unwrap().unwrap();
        let submitted = &execution.node_executions[0];
        assert!(submitted.submit_received);
        assert!(!submitted.stop_received);
        assert_eq!(submitted.status, AcceptanceNodeExecutionStatus::Running);
        host.shutdown().await.unwrap();
    });
}

#[test]
fn test_会話の活動_単独の会話が完了を知らせた直後に終了しても緑になる() {
    agent_tui_fixture::run_provider_test(async {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join("codex-done");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 3);
        let id = host
            .launch_manual_agent_session(&worktree, AcceptanceProvider::Codex, "standalone-done")
            .await
            .unwrap();
        let owner = owner(&worktree, &id);
        let mut terminal = host
            .terminal()
            .subscribe("done".into(), owner.clone())
            .await
            .unwrap();
        receive_until(&mut terminal, "codex-workflow-fixture 日本語").await;
        associate_provider_session(&host, &mut terminal, &owner, "provider-done").await;
        host.terminal()
            .write(owner.clone(), "\x1b]7501;state=working:app=codex\x1b\\\r")
            .unwrap();
        wait_until(
            Duration::from_secs(10),
            "standalone working",
            async || host.workspace_node_status(&id).await.unwrap(),
            |status| *status == Some(AcceptanceWorkspaceNodeStatus::Active),
        )
        .await;
        // When
        host.terminal()
            .write(owner, "\x1b]7501;state=done:app=codex\x1b\\\r")
            .unwrap();
        // Then
        wait_until(
            Duration::from_secs(10),
            "standalone idle after exit",
            async || {
                (
                    host.active_provider_process_count(),
                    host.workspace_node_status(&id).await.unwrap(),
                )
            },
            |state| *state == (0, Some(AcceptanceWorkspaceNodeStatus::Idle)),
        )
        .await;
        host.shutdown().await.unwrap();
    });
}

#[test]
fn test_会話の活動_claudeの親が応答を終えてもサブエージェントが動作中なら提出前のnodeがactiveのままになる(
) {
    agent_tui_fixture::run_provider_test(async {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join("claude-subagent-running");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 8);
        let execution_id = host
            .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
        let node = running.node_executions[0].clone();
        let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
        let mut terminal = host
            .terminal()
            .subscribe(
                "claude-subagent-running".to_string(),
                terminal_owner.clone(),
            )
            .await
            .unwrap();
        receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
        associate_provider_session(&host, &mut terminal, &terminal_owner, "provider-subagent")
            .await;
        emit_provider_working(&host, &mut terminal, &terminal_owner, "provider-subagent").await;
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Active)
        );

        // When — Claude は、バックグラウンドのサブエージェントの完了を待たずに応答を終え、
        // Stop の入力の background_tasks に動作中のサブエージェントを載せる
        send_hook(
            &host,
            &mut terminal,
            &terminal_owner,
            serde_json::json!({
                "session_id": "provider-subagent",
                "transcript_path": "provider://fixture/provider-subagent",
                "hook_event_name": "Stop",
                "background_tasks": [{
                    "id": "task-001",
                    "type": "subagent",
                    "status": "running",
                    "description": "調査",
                    "agent_type": "Explore"
                }]
            }),
        )
        .await;

        // Then
        let after_stop = host.execution(&execution_id).await.unwrap().unwrap();
        assert!(after_stop.node_executions[0].stop_received);
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Active),
            "サブエージェントが動作中の間、行は青のままである"
        );

        host.shutdown().await.unwrap();
    });
}

#[test]
fn test_会話の活動_最初の指示を渡して起動した会話は最初の活動の前から提出前のnodeがactiveになる() {
    agent_tui_fixture::run_provider_test(async {
        // Given
        let root = agent_tui_fixture::provider_test_root();
        let worktree = root.path().join("claude-launched-with-instruction");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.to_string_lossy().into_owned();
        let host = host(root.path(), 8);

        // When — 最初の指示を渡して起動し、provider の通知はまだ 1 件も届いていない
        let execution_id = host
            .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap();
        let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
        let node = running.node_executions[0].clone();
        let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
        let mut terminal = host
            .terminal()
            .subscribe(
                "claude-launched-with-instruction".to_string(),
                terminal_owner,
            )
            .await
            .unwrap();
        receive_until(&mut terminal, "releash-fixture-input-complete-0").await;

        // Then
        assert_eq!(
            host.workspace_node_status(&node.id).await.unwrap(),
            Some(AcceptanceWorkspaceNodeStatus::Active),
            "最初の指示を渡して起動した会話の行は、起動直後から青である"
        );

        host.shutdown().await.unwrap();
    });
}

#[test]
fn test_issue_1700_waiting_approval_nodeはworkingとstopの両方でattentionを維持する() {
    agent_tui_fixture::run_provider_test(
        run_issue_1700_waiting_approval_nodeはworkingとstopの両方でattentionを維持する(),
    );
}

async fn run_issue_1700_waiting_approval_nodeはworkingとstopの両方でattentionを維持する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("waiting-approval-repeated-stop");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 5);
    let execution_id = host
        .start_approval_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
    let node = running.node_executions[0].clone();
    let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
    let mut terminal = host
        .terminal()
        .subscribe(
            "issue-1700-waiting-approval-stop".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1700-waiting-approval",
    )
    .await;
    // When
    host.submit(&node.id).await.unwrap();
    emit_provider_stop(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1700-waiting-approval",
    )
    .await;
    // Then
    let waiting = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        waiting.node_executions[0].status,
        AcceptanceNodeExecutionStatus::WaitingApproval
    );

    // When
    emit_provider_working(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1700-waiting-approval",
    )
    .await;
    // Then
    assert_eq!(
        host.workspace_node_status(&node.id).await.unwrap(),
        Some(AcceptanceWorkspaceNodeStatus::Attention)
    );
    // When
    emit_provider_stop(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-issue-1700-waiting-approval",
    )
    .await;

    // Then
    let after_second_stop = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        after_second_stop.node_executions[0].status,
        AcceptanceNodeExecutionStatus::WaitingApproval
    );
    assert_eq!(
        host.workspace_node_status(&node.id).await.unwrap(),
        Some(AcceptanceWorkspaceNodeStatus::Attention)
    );
    assert_eq!(
        host.execution_fact_event_types(&execution_id)
            .await
            .unwrap()
            .iter()
            .filter(|event| event.as_str() == "stop_received")
            .count(),
        2
    );

    host.shutdown().await.unwrap();
}

#[test]
fn test_atui_042_別bindingのstopを拒否しinvalid_artifactはsubmitごと拒否する() {
    agent_tui_fixture::run_provider_test(
        run_atui_042_別bindingのstopを拒否しinvalid_artifactはsubmitごと拒否する(),
    );
}

async fn run_atui_042_別bindingのstopを拒否しinvalid_artifactはsubmitごと拒否する() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("artifact-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_artifact_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let initial = wait_for_attached_nodes(&host, &execution_id, 1).await;
    let node = initial.node_executions[0].clone();
    let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
    let mut terminal = host
        .terminal()
        .subscribe("atui-042-artifact".to_string(), terminal_owner.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-artifact-current",
    )
    .await;

    emit_provider_stop(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-artifact-stale",
    )
    .await;
    let after_stale_stop = host.execution(&execution_id).await.unwrap().unwrap();
    assert!(!after_stale_stop.node_executions[0].stop_received);

    assert!(host
        .submit_artifact(
            &node.id,
            "acceptance-result",
            serde_json::json!({"unexpected": "value"}),
        )
        .await
        .is_err());
    let after_invalid = host.execution(&execution_id).await.unwrap().unwrap();
    assert!(!after_invalid.node_executions[0].submit_received);
    assert!(!after_invalid.node_executions[0].has_artifact);

    host.submit_artifact(
        &node.id,
        "acceptance-result",
        serde_json::json!({"result": "ok"}),
    )
    .await
    .unwrap();
    let after_valid = host.execution(&execution_id).await.unwrap().unwrap();
    assert!(after_valid.node_executions[0].submit_received);
    assert!(after_valid.node_executions[0].has_artifact);
    emit_provider_stop(
        &host,
        &mut terminal,
        &terminal_owner,
        "provider-artifact-current",
    )
    .await;
    wait_for_execution_status(
        &host,
        &execution_id,
        AcceptanceWorkflowExecutionStatus::Completed,
    )
    .await;
    host.shutdown().await.unwrap();
}

#[test]
fn test_issue_1626_active_attemptへの再submitはartifactを差し替える() {
    agent_tui_fixture::run_provider_test(
        run_issue_1626_active_attemptへの再submitはartifactを差し替える(),
    );
}

async fn run_issue_1626_active_attemptへの再submitはartifactを差し替える() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("resubmit-artifact-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 8);
    let execution_id = host
        .start_approval_artifact_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let initial = wait_for_attached_nodes(&host, &execution_id, 1).await;
    let node = initial.node_executions[0].clone();
    let terminal_owner = owner(&worktree, node.agent_session_id.as_deref().unwrap());
    let mut terminal = host
        .terminal()
        .subscribe("issue-1626-resubmit".to_string(), terminal_owner.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(&host, &mut terminal, &terminal_owner, "provider-resubmit").await;

    host.submit_artifact(
        &node.id,
        "acceptance-result",
        serde_json::json!({"result": "first"}),
    )
    .await
    .unwrap();
    host.submit_artifact(
        &node.id,
        "acceptance-result",
        serde_json::json!({"result": "running replacement"}),
    )
    .await
    .unwrap();

    let after_running_replacement = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        after_running_replacement.node_executions[0].status,
        AcceptanceNodeExecutionStatus::Running
    );
    assert_eq!(
        after_running_replacement.node_executions[0]
            .artifact
            .as_ref(),
        Some(&serde_json::json!({"result": "running replacement"}))
    );
    let after_running_log = host.workflow_log(&execution_id).await.unwrap();
    assert_eq!(
        after_running_log
            .iter()
            .filter(|event| event["event"] == "submit_received")
            .count(),
        1
    );
    assert_eq!(
        after_running_log
            .iter()
            .filter(|event| event["event"] == "artifact_produced")
            .count(),
        2
    );

    assert!(host
        .submit_artifact(
            &node.id,
            "acceptance-result",
            serde_json::json!({"unexpected": "invalid replacement"}),
        )
        .await
        .is_err());
    let after_invalid = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        after_invalid.node_executions[0].artifact.as_ref(),
        Some(&serde_json::json!({"result": "running replacement"}))
    );
    assert_eq!(
        host.workflow_log(&execution_id)
            .await
            .unwrap()
            .iter()
            .filter(|event| event["event"] == "artifact_produced")
            .count(),
        2
    );

    emit_provider_stop(&host, &mut terminal, &terminal_owner, "provider-resubmit").await;
    let waiting = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        waiting.node_executions[0].status,
        AcceptanceNodeExecutionStatus::WaitingApproval
    );

    host.submit_artifact(
        &node.id,
        "acceptance-result",
        serde_json::json!({"result": "waiting replacement"}),
    )
    .await
    .unwrap();
    let after_waiting_replacement = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        after_waiting_replacement.node_executions[0].status,
        AcceptanceNodeExecutionStatus::WaitingApproval
    );
    assert_eq!(
        after_waiting_replacement.node_executions[0]
            .artifact
            .as_ref(),
        Some(&serde_json::json!({"result": "waiting replacement"}))
    );

    host.approve(&execution_id, &node.id).await.unwrap();
    let completed = wait_for_execution_status(
        &host,
        &execution_id,
        AcceptanceWorkflowExecutionStatus::Completed,
    )
    .await;
    assert_eq!(
        completed.node_executions[0].artifact.as_ref(),
        Some(&serde_json::json!({"result": "waiting replacement"}))
    );
    assert_eq!(
        host.workflow_log(&execution_id)
            .await
            .unwrap()
            .iter()
            .filter(|event| event["event"] == "artifact_produced")
            .count(),
        3
    );

    assert!(host
        .submit_artifact(
            &node.id,
            "acceptance-result",
            serde_json::json!({"result": "terminal replacement"}),
        )
        .await
        .is_err());
    let after_terminal_submit = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        after_terminal_submit.node_executions[0].artifact.as_ref(),
        Some(&serde_json::json!({"result": "waiting replacement"}))
    );
    assert_eq!(
        host.workflow_log(&execution_id)
            .await
            .unwrap()
            .iter()
            .filter(|event| event["event"] == "artifact_produced")
            .count(),
        3
    );
    host.shutdown().await.unwrap();
}

#[test]
fn test_issue_1654_workflow完了時にproviderを停止しcheckpointからresumeできる() {
    agent_tui_fixture::run_provider_test(
        run_issue_1654_workflow完了時にproviderを停止しcheckpointからresumeできる(),
    );
}

async fn run_issue_1654_workflow完了時にproviderを停止しcheckpointからresumeできる() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 6);

    let execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let running = host.execution(&execution_id).await.unwrap().unwrap();
    let node = running
        .node_executions
        .iter()
        .find(|node| node.status == AcceptanceNodeExecutionStatus::Running)
        .unwrap_or_else(|| panic!("running Agent Node was not projected: {running:?}"))
        .clone();
    let session_id = node.agent_session_id.clone().unwrap();
    let terminal_owner = owner(&worktree, &session_id);
    let mut terminal = host
        .terminal()
        .subscribe(
            "workflow-completion-retention".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;

    send_hook(
        &host,
        &mut terminal,
        &terminal_owner,
        serde_json::json!({
            "session_id": "provider-session-1",
            "transcript_path": "provider://fixture/provider-session-1",
            "hook_event_name": "SessionStart"
        }),
    )
    .await;
    send_hook(
        &host,
        &mut terminal,
        &terminal_owner,
        serde_json::json!({
            "session_id": "provider-session-1",
            "transcript_path": "provider://fixture/provider-session-1",
            "hook_event_name": "Stop"
        }),
    )
    .await;
    host.submit(&node.id).await.unwrap();
    wait_for_execution_status(
        &host,
        &execution_id,
        AcceptanceWorkflowExecutionStatus::Completed,
    )
    .await;
    wait_for_agent_session_lifecycle(
        &host,
        &session_id,
        AcceptanceAgentSessionAvailability::Paused,
    )
    .await;

    assert!(host.terminal().get(terminal_owner.clone()).is_err());

    host.resume_session_node(&node.id).await.unwrap();
    assert_eq!(
        host.agent_session_lifecycle(&session_id).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open),
    );
    let mut resumed_terminal = host
        .terminal()
        .subscribe(
            "workflow-completion-resume".to_string(),
            terminal_owner.clone(),
        )
        .await
        .unwrap();
    // 復元画面の replay は resumed fixture の起動出力で上書きされ得るため、
    // 同期は「resumed fixture が実際に入力を消費すること」で取る。echo と marker は
    // 同じ Snapshot / 出力 batch に載って届き得るため 1 回の accumulator で両方待つ。
    host.terminal()
        .write(terminal_owner.clone(), "follow-up-after-completion\r")
        .unwrap();
    receive_until_all(
        &mut resumed_terminal,
        &[
            "follow-up-after-completion",
            "releash-fixture-input-complete-0",
        ],
    )
    .await;
    send_hook(
        &host,
        &mut resumed_terminal,
        &terminal_owner,
        serde_json::json!({
            "session_id": "provider-session-1",
            "transcript_path": "provider://fixture/provider-session-1",
            "hook_event_name": "Stop"
        }),
    )
    .await;

    let completed = host.execution(&execution_id).await.unwrap().unwrap();
    assert_eq!(
        completed.status,
        AcceptanceWorkflowExecutionStatus::Completed
    );
    assert_eq!(completed.node_executions.len(), 1);
    assert_eq!(
        completed.node_executions[0].status,
        AcceptanceNodeExecutionStatus::Completed
    );
    assert!(!host.terminal().get(terminal_owner).unwrap().is_exited);
    host.shutdown().await.unwrap();
}

#[test]
fn test_issue_1654_cap超過回数の終端後もworkflowと手動sessionを起動できる() {
    agent_tui_fixture::run_provider_test(
        run_issue_1654_cap超過回数の終端後もworkflowと手動sessionを起動できる(),
    );
}

async fn run_issue_1654_cap超過回数の終端後もworkflowと手動sessionを起動できる() {
    let root = agent_tui_fixture::provider_test_root();
    let worktree = root.path().join("cap-worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let worktree = worktree.to_string_lossy().into_owned();
    let host = host(root.path(), 1);

    for index in 0..33 {
        let execution_id = host
            .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
            .await
            .unwrap_or_else(|error| panic!("workflow {index} failed to start: {error}"));
        let running = wait_for_attached_nodes(&host, &execution_id, 1).await;
        let node = running.node_executions[0].clone();
        let session_id = node.agent_session_id.clone().unwrap();
        host.archive_agent_session(&session_id).await.unwrap();
        assert_eq!(host.active_provider_process_count(), 0);
    }

    let next_execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Claude)
        .await
        .unwrap();
    let next = wait_for_attached_nodes(&host, &next_execution_id, 1).await;
    assert_eq!(
        next.node_executions[0].status,
        AcceptanceNodeExecutionStatus::Running
    );
    let manual_session_id = host
        .launch_manual_agent_session(
            &worktree,
            AcceptanceProvider::Codex,
            "issue-1654-manual-after-cap",
        )
        .await
        .unwrap();
    assert_eq!(
        host.agent_session_lifecycle(&manual_session_id)
            .await
            .unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );

    host.archive_agent_session(next.node_executions[0].agent_session_id.as_deref().unwrap())
        .await
        .unwrap();
    host.shutdown().await.unwrap();
}

#[test]
fn test_実行木の再試行_新しい会話に最初の指示を一度だけ送る() {
    agent_tui_fixture::run_provider_test(async {
        for isolated in [false, true] {
            retry_after_prepare_failure(isolated).await;
        }
    });
}

async fn retry_after_prepare_failure(isolated: bool) {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let repo = root.path();
    let path = repo.to_str().unwrap();
    let host = host(repo, 2);
    let blocker = agent_tui_fixture::provider_data_dir(repo).join("provider-launches");
    std::fs::write(&blocker, "unavailable").unwrap();
    let id = if isolated {
        let repository = git2::Repository::open(repo).unwrap();
        let author = git2::Signature::now("Test", "test@example.com").unwrap();
        let tree = repository
            .find_tree(repository.index().unwrap().write_tree().unwrap())
            .unwrap();
        repository
            .commit(Some("HEAD"), &author, &author, "initial", &tree, &[])
            .unwrap();
        host.start_isolated_session_workflow(path).await.unwrap()
    } else {
        host.start_session_workflow(path, false).await.unwrap()
    };
    let first = failed_start(&host, &id).await;
    assert!(first.agent_session_id.is_none());
    std::fs::remove_file(blocker).unwrap();
    // When
    host.retry(&id, &first.id).await.unwrap();
    // Then
    assert_replacement_instruction(&host, path, &id, &first).await;
    host.shutdown().await.unwrap();
}

#[test]
fn test_会話の起動_接続後の起動失敗は再試行を拒み端末を開くと新しい会話を始める() {
    agent_tui_fixture::run_provider_test(run_会話の起動_接続後の起動失敗は再試行を拒み端末を開くと新しい会話を始める());
}

async fn run_会話の起動_接続後の起動失敗は再試行を拒み端末を開くと新しい会話を始める() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let path = root.path().to_str().unwrap();
    let host = host(root.path(), 2);
    let provider = root.path().join("bin/claude-workflow-fixture");
    use std::os::unix::fs::PermissionsExt;
    let permissions = std::fs::metadata(&provider).unwrap().permissions();
    std::fs::set_permissions(&provider, std::fs::Permissions::from_mode(0o644)).unwrap();
    let id = host.start_session_workflow(path, false).await.unwrap();
    let first = failed_start(&host, &id).await;
    std::fs::set_permissions(&provider, permissions).unwrap();
    // When
    let retry = host.retry(&id, &first.id).await;
    // Then
    assert!(first.agent_session_id.is_some());
    assert!(!first.can_retry);
    assert!(retry.is_err());
    // When
    host.place_session_tab(path, first.agent_session_id.as_deref().unwrap())
        .await;
    let mut layout = host.subscribe_workspace_pane(path).await;
    let original = layout.snapshot().await;
    // Then
    use releashd::test_support::integration::client_protocol::wire::PaneTabKind;
    assert_eq!(original.id, "work");
    assert_eq!(original.active_tab.as_deref(), Some("selected"));
    assert_eq!(original.tabs.len(), 2);
    assert_eq!(original.tabs[0].id, "selected");
    assert_eq!(original.tabs[0].kind, PaneTabKind::Session as i32);
    assert_eq!(original.tabs[0].agent_session_id, first.agent_session_id);
    assert_eq!(original.tabs[1].id, "terminal");
    assert_eq!(original.tabs[1].kind, PaneTabKind::Terminal as i32);
    // When
    let mut tab = host.subscribe_session_node(&first.id).await.unwrap();
    let access = tab.next().await.unwrap().access;
    // Then
    assert!(matches!(access, Some(releashd::test_support::integration::client_protocol::wire::session_tab_session::Access::Pending(_))));
    let successor = assert_replacement_instruction(&host, path, &id, &first).await;
    let pane = layout.change().await;
    let mut expected = original;
    expected.tabs[0].agent_session_id = Some(successor);
    assert_eq!(pane, expected);
    assert!(pane
        .tabs
        .iter()
        .all(|tab| tab.agent_session_id != first.agent_session_id));
    drop(layout);
    drop(tab);
    host.shutdown().await.unwrap();
}

#[test]
fn test_会話の起動_会話の記録前にプロセスが異常終了すると操作なしで新しい会話を始める() {
    agent_tui_fixture::run_provider_test(run_会話の起動_会話の記録前にプロセスが異常終了すると操作なしで新しい会話を始める());
}

async fn run_会話の起動_会話の記録前にプロセスが異常終了すると操作なしで新しい会話を始める() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let path = root.path().to_str().unwrap();
    let host = host(root.path(), 3);
    let executable = root.path().join("bin/codex-workflow-fixture");
    let script = std::fs::read_to_string(&executable).unwrap();
    std::fs::write(
        &executable,
        script.replacen(
            "#!/bin/sh\n",
            r#"#!/bin/sh
if mkdir "$0.started" 2>/dev/null; then
  while [ ! -e "$0.exit" ]; do sleep 0.01; done
  exit 1
fi
"#,
            1,
        ),
    )
    .unwrap();
    let id = host
        .start_auto_workflow(path, AcceptanceProvider::Codex)
        .await
        .unwrap();
    let session = wait_for_leaf_session_attachment(&host, &id, 0)
        .await
        .agent_session_id
        .unwrap();
    wait_until(
        Duration::from_secs(10),
        "Provider process must start",
        async || executable.with_extension("started").exists(),
        |exists| *exists,
    )
    .await;
    let running = host.execution(&id).await.unwrap().unwrap();
    let first = leaf_nodes(&running)[0].clone();
    assert_eq!(running.status, AcceptanceWorkflowExecutionStatus::Running);
    assert_eq!(first.status, AcceptanceNodeExecutionStatus::Running);
    assert_eq!(
        host.agent_session_lifecycle(&session).await.unwrap(),
        Some(AcceptanceAgentSessionAvailability::Open)
    );
    assert_eq!(host.active_provider_process_count(), 1);
    assert_eq!(host.provider_session_id(&session).await, None);
    // When
    std::fs::write(executable.with_extension("exit"), "").unwrap();
    let exited = wait_until(
        Duration::from_secs(10),
        "Provider process exit must be recorded",
        async || {
            let log = host.workflow_log(&id).await.unwrap();
            log.into_iter().find(|fact| {
                fact["event"] == "process_exited" && fact["nodeExecutionId"] == first.id.as_str()
            })
        },
        Option::is_some,
    )
    .await
    .unwrap();
    // Then
    assert_eq!(exited["exitCode"], 1, "{exited}");
    let next = wait_for_leaf_session_attachment(&host, &id, 1).await;
    let successor = next.agent_session_id.clone().unwrap();
    assert_ne!(session, successor);
    assert_ne!(first.id, next.id);
    assert_eq!(first.node_name, next.node_name);
    assert_eq!((first.attempt, next.attempt), (1, 2));
    // When
    let target = owner(path, &successor);
    wait_until(
        Duration::from_secs(10),
        "Terminal Surface of the restarted session",
        async || host.terminal().get(target.clone()).map(|_| ()),
        Result::is_ok,
    )
    .await
    .unwrap();
    let mut terminal = host
        .terminal()
        .subscribe("restarted".into(), target.clone())
        .await
        .unwrap();
    let mut output = receive_replacement_input(&host, target.clone(), &mut terminal).await;
    let active = host.active_provider_process_count();
    host.terminal().write(target, "end-probe\r").unwrap();
    if !output.contains("releash-fixture-input-complete-2") {
        output.push_str(
            &receive_until_all(&mut terminal, &["releash-fixture-input-complete-2"]).await,
        );
    }
    // Then
    assert_eq!(active, 1);
    assert!(output.contains("codex-workflow-fixture 日本語"));
    assert_initial_instruction(&output, &first, &next);
    assert!(output.contains("received-2:end-probe"), "{output}");
    assert_eq!(
        output.matches("releash workflow output submit").count(),
        1,
        "{output}"
    );
    host.shutdown().await.unwrap();
}

async fn failed_start(
    host: &WorkflowControlPlaneAcceptanceHost,
    id: &str,
) -> AcceptanceNodeExecution {
    wait_until(
        Duration::from_secs(10),
        "runtime_failure_observed",
        async || host.execution_fact_event_types(id).await.unwrap(),
        |events| events.iter().any(|kind| kind == "runtime_failure_observed"),
    )
    .await;
    leaf_nodes(&host.execution(id).await.unwrap().unwrap())[0].clone()
}

async fn assert_replacement_instruction(
    host: &WorkflowControlPlaneAcceptanceHost,
    path: &str,
    id: &str,
    first: &AcceptanceNodeExecution,
) -> String {
    let next = wait_for_leaf_session_attachment(host, id, 1).await;
    let session = next.agent_session_id.clone().unwrap();
    assert_ne!(first.agent_session_id.as_deref(), Some(session.as_str()));
    let target = owner(path, &session);
    let mut terminal = host
        .terminal()
        .subscribe("retry".into(), target.clone())
        .await
        .unwrap();
    let output = receive_replacement_input(host, target, &mut terminal).await;
    // Then
    assert_eq!(first.attempt, 1);
    assert_eq!(next.attempt, 2);
    assert_ne!(first.id, next.id);
    let received = assert_initial_instruction(&output, first, &next);
    assert_eq!(
        received.matches("acceptance initial instruction").count(),
        1,
        "{received}"
    );
    session
}

async fn receive_replacement_input(
    host: &WorkflowControlPlaneAcceptanceHost,
    target: TerminalSurfaceOwnerV1,
    terminal: &mut TerminalSurfaceWireAttachment,
) -> String {
    let mut output = receive_until_all(terminal, &["releash-fixture-input-complete-0"]).await;
    host.terminal().write(target, "after-retry\r").unwrap();
    output.push_str(&receive_until_all(terminal, &["received-1:after-retry"]).await);
    output
}

fn assert_initial_instruction<'a>(
    output: &'a str,
    first: &AcceptanceNodeExecution,
    next: &AcceptanceNodeExecution,
) -> &'a str {
    let received = output
        .split_once("received-0:")
        .unwrap()
        .1
        .split_once("releash-fixture-input-complete-0")
        .unwrap()
        .0;
    let destination = |id: &str| format!("--node-execution {id}");
    assert!(!received.contains(&destination(&first.id)), "{received}");
    for part in [
        "修正方針確認Checkpointとして",
        "releash workflow output submit",
        &destination(&next.id),
    ] {
        assert_eq!(received.matches(part).count(), 1, "{received}");
    }
    received
}

#[test]
fn test_会話の再開_前回と今回から同じ会話を並行して開いても一度だけ起動する() {
    agent_tui_fixture::run_provider_test(run_会話の再開_前回と今回から同じ会話を並行して開いても一度だけ起動する());
}

async fn run_会話の再開_前回と今回から同じ会話を並行して開いても一度だけ起動する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let path = root.path().to_str().unwrap();
    let host = host(root.path(), 5);
    let executable = root.path().join("bin/claude-workflow-fixture");
    let script = std::fs::read_to_string(&executable).unwrap();
    std::fs::write(
        &executable,
        script.replacen("#!/bin/sh", "#!/bin/sh\necho launch >> \"$0.launches\"", 1),
    )
    .unwrap();
    let id = host.start_session_workflow(path, true).await.unwrap();
    let first = wait_for_leaf_session_attachment(&host, &id, 0).await;
    let session = first.agent_session_id.clone().unwrap();
    let target = owner(path, &session);
    let mut terminal = host
        .terminal()
        .subscribe("initial".into(), target.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(&host, &mut terminal, &target, "provider-session-1").await;
    host.submit(&first.id).await.unwrap();
    emit_provider_stop(&host, &mut terminal, &target, "provider-session-1").await;
    let next = leaf_nodes(&wait_for_attached_nodes(&host, &id, 3).await)[1].clone();
    let current = next.agent_session_id.clone().unwrap();
    assert_eq!(session, current);
    wait_until(
        Duration::from_secs(10),
        "session_continuation_admitted",
        async || host.execution_fact_event_types(&id).await.unwrap(),
        |events| {
            events
                .iter()
                .any(|kind| kind == "session_continuation_admitted")
        },
    )
    .await;
    host.terminal().kill(target.clone()).unwrap();
    assert_eq!(host.active_provider_process_count(), 0);
    let launches = || {
        std::fs::read_to_string(executable.with_extension("launches"))
            .unwrap()
            .lines()
            .count()
    };
    let before = launches();
    // When
    let (old, new) = tokio::join!(
        host.resume_session_node(&first.id),
        host.resume_session_node(&next.id)
    );
    old.unwrap();
    new.unwrap();
    // Then
    let mut previous = host
        .terminal()
        .subscribe("previous".into(), owner(path, &session))
        .await
        .unwrap();
    let mut latest = host
        .terminal()
        .subscribe("latest".into(), owner(path, &current))
        .await
        .unwrap();
    host.terminal().write(target, "shared-input\r").unwrap();
    receive_until(&mut previous, "received-0:shared-input").await;
    receive_until(&mut latest, "received-0:shared-input").await;
    assert_eq!(host.active_provider_process_count(), 1);
    assert_eq!(launches(), before + 1);
    host.shutdown().await.unwrap();
}

#[test]
fn test_会話の再開_完了直後の再呼び出しで続きの指示を自動で確定する() {
    agent_tui_fixture::run_provider_test(run_会話の再開_完了直後の再呼び出しで続きの指示を自動で確定する());
}

async fn run_会話の再開_完了直後の再呼び出しで続きの指示を自動で確定する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    let path = root.path().to_str().unwrap();
    let host = host(root.path(), 5);
    let executable = root.path().join("bin/claude-workflow-fixture");
    let script = std::fs::read_to_string(&executable).unwrap();
    std::fs::write(
        &executable,
        script
            .replace(
                "initial_instruction=\n",
                "initial_instruction=\nexport RELEASH_FIXTURE_STOP_ACK=\"$0.stop-ack\"\n",
            )
            .replacen(
                "else\n",
                r#"else
  echo waiting-for-paste-gate
  IFS= read -r first
  if [ "$first" != "enable-paste" ]; then echo premature-input; exit 1; fi
"#,
                1,
            ),
    )
    .unwrap();

    let id = host.start_session_workflow(path, true).await.unwrap();
    let first = wait_for_leaf_session_attachment(&host, &id, 0).await;
    let session = first.agent_session_id.clone().unwrap();
    let target = owner(path, &session);
    let mut terminal = host
        .terminal()
        .subscribe("initial".into(), target.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "releash-fixture-input-complete-0").await;
    associate_provider_session(&host, &mut terminal, &target, "provider-session-1").await;

    // When
    host.submit(&first.id).await.unwrap();
    emit_provider_stop(&host, &mut terminal, &target, "provider-session-1").await;
    let next = leaf_nodes(&wait_for_attached_nodes(&host, &id, 3).await)[1].clone();
    let current = next.agent_session_id.clone().unwrap();

    let stop_ack = executable.with_extension("stop-ack");
    wait_until(
        Duration::from_secs(10),
        "Stop RPC must complete before the provider accepts paste",
        async || stop_ack.try_exists().unwrap(),
        |exists| *exists,
    )
    .await;
    let mut resumed = host
        .terminal()
        .subscribe("resumed".into(), target.clone())
        .await
        .unwrap();
    receive_until(&mut resumed, "waiting-for-paste-gate").await;
    host.terminal()
        .write(target.clone(), "enable-paste\r")
        .unwrap();
    let output = receive_until_all(&mut resumed, &["releash-fixture-input-complete-0"]).await;
    host.terminal().write(target, "end-probe\r").unwrap();
    let tail = receive_until_all(&mut resumed, &[":end-probe"]).await;
    host.shutdown().await.unwrap();

    // Then
    assert_eq!(session, current);
    let received = output.split_once("received-0:").unwrap().1;
    assert!(
        received.contains("acceptance initial instruction"),
        "{received}"
    );
    assert_eq!(received.matches(&next.id).count(), 1, "{received}");
    assert!(tail.contains("received-1:end-probe"), "{tail}");
}

#[test]
fn test_codex開始通知_パスなしの通知が前後に届いても本来の会話で完了し再開する() {
    agent_tui_fixture::run_provider_test(run_codex開始通知_パスなしの通知が前後に届いても本来の会話で完了し再開する());
}

async fn run_codex開始通知_パスなしの通知が前後に届いても本来の会話で完了し再開する() {
    // Given
    let root = agent_tui_fixture::provider_test_root();
    git2::Repository::init(root.path()).unwrap();
    let worktree = root.path().canonicalize().unwrap();
    let worktree = worktree.to_string_lossy();
    let executable = install_fixture_executable(
        root.path(),
        "codex-workflow-fixture",
        AcceptanceProvider::Codex,
        8,
    );
    let host =
        WorkflowControlPlaneAcceptanceHost::start_codex(root.path(), executable.clone()).unwrap();
    let script = std::fs::read_to_string(&executable).unwrap();
    std::fs::write(
        &executable,
        script.replace(
            "initial_instruction=\n",
            r#"initial_instruction=
printf '%s\n' "$@" > "$0.args"
"#,
        ),
    )
    .unwrap();
    let execution_id = host
        .start_auto_workflow(&worktree, AcceptanceProvider::Codex)
        .await
        .unwrap();
    let running = host.execution(&execution_id).await.unwrap().unwrap();
    let node = &leaf_nodes(&running)[0];
    let session = node.agent_session_id.as_deref().unwrap();
    let owner = owner(&worktree, session);
    let mut terminal = host
        .terminal()
        .subscribe("codex-start".into(), owner.clone())
        .await
        .unwrap();
    receive_until(&mut terminal, "codex-workflow-fixture 日本語").await;
    let pathless = serde_json::json!({
        "session_id": "other-thread",
        "transcript_path": null,
        "hook_event_name": "SessionStart"
    });

    // When
    send_hook(&host, &mut terminal, &owner, pathless.clone()).await;
    // Then
    assert_eq!(host.provider_session_id(session).await, None);

    // When
    associate_provider_session(&host, &mut terminal, &owner, "conversation").await;
    // Then
    assert_eq!(
        host.provider_session_id(session).await.as_deref(),
        Some("conversation")
    );

    // When
    send_hook(&host, &mut terminal, &owner, pathless).await;
    // Then
    assert_eq!(
        host.provider_session_id(session).await.as_deref(),
        Some("conversation")
    );

    // When
    host.submit(&node.id).await.unwrap();
    emit_provider_stop(&host, &mut terminal, &owner, "conversation").await;
    // Then
    wait_for_execution_status(
        &host,
        &execution_id,
        AcceptanceWorkflowExecutionStatus::Completed,
    )
    .await;
    wait_for_agent_session_lifecycle(&host, session, AcceptanceAgentSessionAvailability::Paused)
        .await;

    // When
    host.resume_session_node(&node.id).await.unwrap();
    let mut resumed = host
        .terminal()
        .subscribe("codex-resume".into(), owner.clone())
        .await
        .unwrap();
    host.terminal()
        .write(owner, "resumed-session-input\r")
        .unwrap();
    // Then
    receive_until(&mut resumed, "received-0:resumed-session-input").await;
    let args = std::fs::read_to_string(executable.with_extension("args")).unwrap();
    let mut arguments = args.lines();
    assert!(arguments.any(|arg| arg == "resume"), "{args}");
    assert_eq!(arguments.next(), Some("conversation"), "{args}");
    host.shutdown().await.unwrap();
}
