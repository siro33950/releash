use std::ffi::OsStr;
use std::io::Write;
use std::sync::mpsc;

use portable_pty::CommandBuilder;

use super::{configure_terminal_environment, NativePtyResizer, NativePtyRuntime};

struct BlockingWriter {
    started: Option<mpsc::Sender<()>>,
    release: mpsc::Receiver<()>,
    written: mpsc::Sender<Vec<u8>>,
}

impl Write for BlockingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if let Some(started) = self.started.take() {
            started.send(()).unwrap();
            self.release.recv().unwrap();
        }
        self.written.send(buffer.to_vec()).unwrap();
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct NoopKiller;

impl portable_pty::ChildKiller for NoopKiller {
    fn kill(&mut self) -> Result<(), std::io::Error> {
        Ok(())
    }

    fn clone_killer(&self) -> Box<dyn portable_pty::ChildKiller + Send + Sync> {
        Box::new(Self)
    }
}

struct NoopResizer;

impl NativePtyResizer for NoopResizer {
    fn resize(
        &mut self,
        _rows: u16,
        _cols: u16,
    ) -> Result<(), crate::infrastructure::terminal::native_pty::NativePtyError> {
        Ok(())
    }
}

#[test]
fn test_実pty基盤_provider_tuiから親processの色抑止環境を除去する() {
    let mut command = CommandBuilder::new("provider");
    command.env("NO_COLOR", "1");

    configure_terminal_environment(&mut command, true);

    assert_eq!(command.get_env("NO_COLOR"), None);
    #[cfg(not(target_os = "windows"))]
    {
        assert_eq!(command.get_env("TERM"), Some(OsStr::new("xterm-256color")));
        assert_eq!(command.get_env("COLORTERM"), Some(OsStr::new("truecolor")));
    }
}

#[test]
fn test_実pty基盤_通常terminalでは利用者の色抑止環境を維持する() {
    let mut command = CommandBuilder::new("shell");
    command.env("NO_COLOR", "1");

    configure_terminal_environment(&mut command, false);

    assert_eq!(command.get_env("NO_COLOR"), Some(OsStr::new("1")));
}

#[test]
fn test_実pty基盤_入力はwriter完了を待たず順序キューへ受け付ける() {
    // Given
    let (started, blocked) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (written, captured) = mpsc::channel();
    let runtime = NativePtyRuntime::from_parts(
        Box::new(BlockingWriter {
            started: Some(started),
            release: resume,
            written,
        }),
        Box::new(NoopKiller),
        Box::new(NoopResizer),
    );
    runtime.write(b"first").unwrap();
    blocked.recv().unwrap();

    // When
    let second = runtime.write(b"second");
    release.send(()).unwrap();
    drop(runtime);

    // Then
    second.expect("second write accepted");
    assert_eq!(
        captured.into_iter().flatten().collect::<Vec<_>>(),
        b"firstsecond"
    );
}

#[test]
fn test_pty失敗_io種類と文脈を保持する() {
    use std::io::{Error, ErrorKind};
    for kind in [
        ErrorKind::Interrupted,
        ErrorKind::WouldBlock,
        ErrorKind::ConnectionReset,
        ErrorKind::TimedOut,
        ErrorKind::PermissionDenied,
    ] {
        // Given
        let error = Error::new(kind, "source failure");
        // When
        let failure = super::NativePtyError::io(error, "PTY operation");
        // Then
        assert_eq!(failure.kind, kind);
        assert_eq!(failure.message, "PTY operation: source failure");
    }
}

#[test]
fn test_pty外部失敗_source内のio種類と元のメッセージを保持する() {
    #[derive(Debug, thiserror::Error)]
    #[error("PTY wrapper: {0}")]
    struct Wrapped(#[source] std::io::Error);

    // Given
    let error: Box<dyn std::error::Error + Send + Sync> = Box::new(Wrapped(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "source failure",
    )));
    // When
    let failure = super::NativePtyError::external(error, "PTY operation");
    // Then
    assert_eq!(failure.kind, std::io::ErrorKind::TimedOut);
    assert_eq!(
        failure.message,
        "PTY operation: PTY wrapper: source failure"
    );
}

#[test]
fn test_pty外部失敗_io以外はotherと元のメッセージを保持する() {
    // Given
    let error: Box<dyn std::error::Error + Send + Sync> = Box::new(std::fmt::Error);
    let message = error.to_string();
    // When
    let failure = super::NativePtyError::external(error, "PTY operation");
    // Then
    assert_eq!(failure.kind, std::io::ErrorKind::Other);
    assert_eq!(failure.message, format!("PTY operation: {message}"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn test_shell観測_起動時の実行ファイル取得失敗から再取得で回復する() {
    struct CurrentGroup;
    impl NativePtyResizer for CurrentGroup {
        fn foreground_group(&self) -> Result<i32, super::NativePtyError> {
            Ok(unsafe { libc::getpgrp() })
        }
        fn resize(&mut self, _: u16, _: u16) -> Result<(), super::NativePtyError> {
            Ok(())
        }
    }
    let mut runtime = NativePtyRuntime::new(
        Box::new(Vec::<u8>::new()),
        Box::new(NoopKiller),
        Box::new(CurrentGroup),
    );
    runtime.pid = Some(std::process::id());
    assert!(runtime.initial_program.lock().is_none());
    let current = super::super::shell_observation::process_executable(std::process::id()).unwrap();
    runtime.launcher_program = Some(current.clone());
    *runtime.initial_program.lock() = Some("not-executed-shell".into());
    assert!(matches!(runtime.observe_shell(), Ok(None)));
    runtime.launcher_program = None;
    *runtime.initial_program.lock() = None;
    let observation = runtime.observe_shell().unwrap().unwrap();
    assert_eq!(observation.initial_program, observation.current_program);
    assert_eq!(
        runtime.initial_program.lock().as_ref(),
        Some(&observation.current_program)
    );
    assert!(runtime.observe_shell().is_ok());
    assert!(runtime.kill().is_ok());
}
