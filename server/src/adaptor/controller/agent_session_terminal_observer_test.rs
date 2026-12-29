use std::sync::{Arc, Mutex};

use crate::adaptor::presenter::terminal_event_hub::TerminalSurfaceEventHub;
use crate::domain::agent_session::ProviderAgentTerminalObservationGateway;
use crate::domain::terminal_surface::gateway::TerminalSurfaceEventSource;
use crate::usecase::terminal_surface::output::TerminalSurfaceEventSink;
use crate::usecase::terminal_surface::output::TerminalSurfaceOutputEvent;

use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workspace_tree::WorkspaceIdentity;
use crate::usecase::agent_session::{
    AgentSessionExitPort, AgentSessionExitUsecase, AgentSessionLifecycleUsecaseError,
};

#[derive(Default)]
struct RecordingExitPort {
    calls: Mutex<Vec<String>>,
    observed: tokio::sync::Notify,
    release: Option<tokio::sync::Notify>,
}

#[async_trait::async_trait]
impl AgentSessionExitPort for RecordingExitPort {
    async fn observe_process_exit(
        &self,
        agent_session_id: &str,
        _runtime_generation: u64,
        _exit_code: Option<i32>,
        _caller_request_id: &str,
    ) -> Result<(), AgentSessionLifecycleUsecaseError> {
        self.calls
            .lock()
            .unwrap()
            .push(agent_session_id.to_string());
        self.observed.notify_one();
        if let Some(release) = &self.release {
            release.notified().await;
        }
        Ok(())
    }
}

struct FixedTerminalObservation {
    missed: bool,
}

fn program_status() -> Arc<crate::usecase::provider_lifecycle::ProviderProgramStatusUsecase> {
    crate::usecase::provider_lifecycle::test_helpers::program_status_fixture(
        Arc::new(FixedTerminalObservation { missed: false }),
        false,
    )
    .0
}

impl ProviderAgentTerminalObservationGateway for FixedTerminalObservation {
    fn owner_for_runtime_generation(
        &self,
        session_key: &str,
        runtime_generation: u64,
    ) -> Option<TerminalSurfaceOwner> {
        (session_key == "agent-surface" && runtime_generation == 3).then(|| {
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "agent-1").unwrap()
        })
    }

    fn exited_session_owners(&self) -> Vec<(u64, TerminalSurfaceOwner, Option<i32>)> {
        if !self.missed {
            return vec![];
        }
        vec![(
            4,
            TerminalSurfaceOwner::session(WorkspaceIdentity::new("/repo"), "missed").unwrap(),
            Some(0),
        )]
    }

    fn current_program_statuses(
        &self,
        _: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::entities::TerminalProgramStatuses> {
        None
    }
    fn current_program_statuses_version(
        &self,
        _: &TerminalSurfaceOwner,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        None
    }
    fn terminal_owners(&self) -> Vec<TerminalSurfaceOwner> {
        vec![]
    }

    fn session_exit_code(&self, _owner: &TerminalSurfaceOwner) -> Option<i32> {
        Some(0)
    }
}

#[tokio::test(start_paused = true)]
async fn test_agent_session_terminal_observer_frontendなしでexitをusecaseへ渡す() {
    // Given
    let hub = TerminalSurfaceEventHub::new();
    let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let cancellation = stream.cancellation.clone();
    let exits = Arc::new(RecordingExitPort::default());
    let usecase = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: false }),
        exits.clone(),
    ));
    let task = tokio::spawn(super::run_agent_session_terminal_observer(
        stream,
        usecase,
        program_status(),
    ));

    // When
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: "agent-surface".to_string(),
        runtime_generation: 3,
        exit_code: Some(0),
        sequence: 7,
    });
    tokio::time::timeout(std::time::Duration::from_secs(1), exits.observed.notified())
        .await
        .unwrap_or_else(|_| {
            panic!(
                "agent-1の終了記録を待機中。記録済みの会話 {:?}",
                exits.calls.lock().unwrap()
            )
        });
    cancellation.cancel();
    task.await.unwrap();

    // Then
    assert_eq!(exits.calls.lock().unwrap().as_slice(), &["agent-1"]);
}

#[tokio::test(start_paused = true)]
async fn test_終了処理_observer停止後のterminal終了をsessionへ記録しない() {
    // Given
    let hub = TerminalSurfaceEventHub::new();
    let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let exits = Arc::new(RecordingExitPort::default());
    let usecase = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: false }),
        exits.clone(),
    ));

    // When
    stream.cancellation.cancel();
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: "agent-surface".into(),
        runtime_generation: 3,
        exit_code: Some(0),
        sequence: 7,
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        super::run_agent_session_terminal_observer(stream, usecase, program_status()),
    )
    .await
    .expect("timed out waiting for super::run_agent_session_terminal_observer(stream, usecase)");

    // Then
    assert!(exits.calls.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_取りこぼした通知を再照合して会話の活動を更新する() {
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    // Given
    let hub = TerminalSurfaceEventHub::with_flags(1, false);
    let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let cancel = stream.cancellation.clone();
    let exits = Arc::new(RecordingExitPort::default());
    let exit = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: false }),
        exits.clone(),
    ));
    let (status, repository, _) = program_status_fixture(Arc::new(Terminal::default()), false);
    let saved = repository.fail_next_activity_saves(0);
    hub.program_status_changed("key", 2);
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: "agent-surface".into(),
        runtime_generation: 3,
        exit_code: Some(0),
        sequence: 1,
    });
    // When
    let task = tokio::spawn(super::run_agent_session_terminal_observer(
        stream, exit, status,
    ));
    tokio::time::timeout(std::time::Duration::from_secs(1), saved.notified())
        .await
        .expect("再照合した活動を保存できなかった");
    cancel.cancel();
    task.await.unwrap();
    // Then
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(crate::domain::agent_session::AgentSessionActivity::Working)
    );
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_通知と再照合の保存失敗を終了通知を妨げずに再試行する() {
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    for capacity in [1, 2] {
        // Given
        let hub = TerminalSurfaceEventHub::with_flags(capacity, false);
        let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
        let cancel = stream.cancellation.clone();
        let exits = Arc::new(RecordingExitPort::default());
        let exit = Arc::new(AgentSessionExitUsecase::new(
            Arc::new(FixedTerminalObservation { missed: false }),
            exits.clone(),
        ));
        let (status, repository, _) = program_status_fixture(Arc::new(Terminal::default()), false);
        let saved = repository.fail_next_activity_saves(2);
        hub.program_status_changed("key", 2);
        hub.publish(TerminalSurfaceOutputEvent::Exit {
            state: crate::domain::terminal_surface::TerminalShellState {
                cwd: None,
                has_foreground_process: false,
            },
            session_key: "agent-surface".into(),
            runtime_generation: 3,
            exit_code: Some(0),
            sequence: 1,
        });
        // When
        let task = tokio::spawn(super::run_agent_session_terminal_observer(
            stream, exit, status,
        ));
        tokio::time::timeout(std::time::Duration::from_secs(1), exits.observed.notified())
            .await
            .expect("終了通知を受け取れなかった");
        assert_eq!(*repository.activity.lock().unwrap(), None);
        tokio::time::timeout(std::time::Duration::from_secs(5), saved.notified())
            .await
            .expect("新しい通知がない間に保存を再試行しなかった");
        cancel.cancel();
        task.await.unwrap();
        // Then
        assert_eq!(*exits.calls.lock().unwrap(), ["agent-1"]);
        assert_eq!(
            *repository.activity.lock().unwrap(),
            Some(crate::domain::agent_session::AgentSessionActivity::Working)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_操作待ちの間も別の会話の終了を記録し同じ会話の状態通知をまとめる() {
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    // Given
    let hub = TerminalSurfaceEventHub::with_flags(64, false);
    let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let cancel = stream.cancellation.clone();
    let exits = Arc::new(RecordingExitPort::default());
    let exit = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: false }),
        exits.clone(),
    ));
    let terminal = Arc::new(Terminal::default());
    let (status, repository, ingress) = program_status_fixture(terminal.clone(), false);
    let guard = ingress.hold_session_operation("session").await;
    let observer = super::run_agent_session_terminal_observer(stream, exit, status);
    tokio::pin!(observer);
    hub.program_status_changed("key", 2);
    assert!(futures_util::poll!(&mut observer).is_pending());
    assert_eq!(repository.reads_for("session"), 1);
    // When
    terminal.report_blocked();
    for _ in 0..32 {
        hub.program_status_changed("key", 2);
    }
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: "agent-surface".into(),
        runtime_generation: 3,
        exit_code: Some(0),
        sequence: 1,
    });
    assert!(futures_util::poll!(&mut observer).is_pending());
    // Then
    assert_eq!(*exits.calls.lock().unwrap(), ["agent-1"]);
    assert_eq!(repository.reads_for("agent-1"), 1);
    assert_eq!(terminal.version_read_count(), 2);
    assert_eq!(*repository.activity.lock().unwrap(), None);
    // When
    drop(guard);
    assert!(futures_util::poll!(&mut observer).is_pending());
    // Then
    assert_eq!(repository.reads_for("agent-1"), 1);
    assert_eq!(terminal.version_read_count(), 3);
    assert_eq!(
        *repository.activity.lock().unwrap(),
        Some(crate::domain::agent_session::AgentSessionActivity::AwaitingAnswer)
    );
    cancel.cancel();
    observer.await;
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_再照合と再試行で先の会話の操作待ちが次の会話の保存を止めない() {
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    for retry in [false, true] {
        // Given
        let hub = TerminalSurfaceEventHub::with_flags(1, false);
        let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
        let cancel = stream.cancellation.clone();
        let exit = Arc::new(AgentSessionExitUsecase::new(
            Arc::new(FixedTerminalObservation { missed: false }),
            Arc::new(RecordingExitPort::default()),
        ));
        let terminal = Arc::new(Terminal::with_sessions(&["busy", "session"]));
        let (status, repository, ingress) = program_status_fixture(terminal, false);
        repository.add_waiting_session("busy", retry);
        let guard = ingress.hold_session_operation("busy").await;
        let saved = repository.fail_next_activity_saves(usize::from(retry));
        // When
        hub.program_status_changed("key", 2);
        hub.program_status_changed("key", 1);
        let task = tokio::spawn(super::run_agent_session_terminal_observer(
            stream, exit, status,
        ));
        tokio::time::timeout(std::time::Duration::from_secs(3), saved.notified())
            .await
            .expect("別の会話の状態を保存できなかった");
        // Then
        assert_eq!(repository.reads_for("busy"), if retry { 2 } else { 1 });
        assert_eq!(
            *repository.activity.lock().unwrap(),
            Some(crate::domain::agent_session::AgentSessionActivity::Working)
        );
        cancel.cancel();
        tokio::time::timeout(std::time::Duration::from_secs(1), task)
            .await
            .expect("操作待ちのまま購読を終了できなかった")
            .unwrap();
        drop(guard);
    }
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_取りこぼした終了通知を再照合で記録する() {
    // Given
    let hub = TerminalSurfaceEventHub::with_flags(1, false);
    let stream=crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let cancel = stream.cancellation.clone();
    let exits = Arc::new(RecordingExitPort::default());
    let exit = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: true }),
        exits.clone(),
    ));
    hub.publish(TerminalSurfaceOutputEvent::Exit {
        state: crate::domain::terminal_surface::TerminalShellState {
            cwd: None,
            has_foreground_process: false,
        },
        session_key: "lost".into(),
        runtime_generation: 4,
        exit_code: Some(0),
        sequence: 1,
    });
    hub.program_status_changed("other", 1);
    // When
    let task = tokio::spawn(super::run_agent_session_terminal_observer(
        stream,
        exit,
        program_status(),
    ));
    tokio::time::timeout(std::time::Duration::from_secs(1), exits.observed.notified())
        .await
        .expect("取りこぼした終了の記録を待機");
    cancel.cancel();
    task.await.unwrap();
    // Then
    assert_eq!(*exits.calls.lock().unwrap(), ["missed"]);
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_連続する変更の反映頻度を制限し最後の状態を記録する() {
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    // Given
    let hub = TerminalSurfaceEventHub::new();
    let stream=crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
    let cancel = stream.cancellation.clone();
    let exit = Arc::new(AgentSessionExitUsecase::new(
        Arc::new(FixedTerminalObservation { missed: false }),
        Arc::new(RecordingExitPort::default()),
    ));
    let terminal = Arc::new(Terminal::default());
    let (status, repo, _) = program_status_fixture(terminal.clone(), false);
    let observer = super::run_agent_session_terminal_observer(stream, exit, status);
    tokio::pin!(observer);
    hub.program_status_changed("key", 2);
    assert!(futures_util::poll!(&mut observer).is_pending());
    // When
    terminal.report_blocked();
    for _ in 0..10 {
        hub.program_status_changed("key", 2);
        assert!(futures_util::poll!(&mut observer).is_pending());
    }
    // Then
    assert_eq!(terminal.version_read_count(), 1);
    // When
    tokio::time::advance(std::time::Duration::from_millis(100)).await;
    assert!(futures_util::poll!(&mut observer).is_pending());
    // Then
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(crate::domain::agent_session::AgentSessionActivity::AwaitingAnswer)
    );
    cancel.cancel();
    observer.await;
}

#[tokio::test(start_paused = true)]
async fn test_端末の購読_同じ会話の終了が再試行待ちを中断する() {
    use crate::common::retry::RetryBackoff;
    use crate::domain::agent_session::AgentSessionActivity;
    use crate::usecase::provider_lifecycle::test_helpers::{program_status_fixture, Terminal};
    for (failures, expected) in [(1, Some(AgentSessionActivity::Working)), (2, None)] {
        // Given
        let hub = TerminalSurfaceEventHub::new();
        let stream = crate::adaptor::gateway::terminal_surface::event_source::TerminalSurfaceEventSourceGateway::new(hub.event_sender()).subscribe();
        let cancel = stream.cancellation.clone();
        let exits = Arc::new(RecordingExitPort {
            release: Some(tokio::sync::Notify::new()),
            ..Default::default()
        });
        let terminal = Arc::new(Terminal::default());
        let exit = Arc::new(AgentSessionExitUsecase::new(
            terminal.clone(),
            exits.clone(),
        ));
        let (status, repo, _) = program_status_fixture(terminal.clone(), false);
        repo.fail_next_activity_saves(failures);
        let observer = super::run_agent_session_terminal_observer(stream, exit, status);
        tokio::pin!(observer);
        let started = tokio::time::Instant::now();
        hub.program_status_changed("key", 2);
        assert!(futures_util::poll!(&mut observer).is_pending());
        assert_eq!(terminal.version_read_count(), 1);
        // When
        hub.program_status_changed("key", 2);
        hub.publish(TerminalSurfaceOutputEvent::Exit {
            state: crate::domain::terminal_surface::TerminalShellState {
                cwd: None,
                has_foreground_process: false,
            },
            session_key: "key".into(),
            runtime_generation: 2,
            exit_code: Some(0),
            sequence: 1,
        });
        assert!(futures_util::poll!(&mut observer).is_pending());
        let retry_delay = RetryBackoff::RECOVERY.delay(1, 1.0);
        tokio::select! {
            _ = &mut observer => panic!("終了記録前に購読が停止した"),
            result = tokio::time::timeout(retry_delay, exits.observed.notified()) => {
                result.unwrap_or_else(|_| panic!(
                    "再試行前に session の終了記録を待機中に時間切れ。終了履歴 {:?}、端末の版の読み取り {} 回、保存済みの活動 {:?}",
                    exits.calls.lock().unwrap(),
                    terminal.version_read_count(),
                    repo.activity.lock().unwrap(),
                ));
            }
        }
        // Then
        assert!(started.elapsed() < retry_delay);
        assert_eq!(*exits.calls.lock().unwrap(), ["session"]);
        assert_eq!(terminal.version_read_count(), 2);
        assert_eq!(*repo.activity.lock().unwrap(), expected);
        // When
        exits.release.as_ref().unwrap().notify_one();
        assert!(futures_util::poll!(&mut observer).is_pending());
        cancel.cancel();
        observer.await;
        // Then
        assert_eq!(terminal.version_read_count(), 2);
        assert_eq!(*repo.activity.lock().unwrap(), expected);
    }
}
