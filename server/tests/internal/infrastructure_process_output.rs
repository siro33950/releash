use releashd::test_support::integration::platform::scope;
use releashd::test_support::integration::platform::Deadline;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::platform::OperationStopped;
use releashd::test_support::integration::process::output;
use releashd::test_support::integration::process::ProcessError;
use releashd::test_support::wait_until;
use std::io;
use std::time::Duration;
use std::time::Instant;

#[tokio::test]
pub async fn test_プロセス実行_期限切れでは起動しない() {
    let context = OperationContext::default().with_deadline(Deadline::new(Instant::now()));
    assert!(matches!(
        scope(context, async {
            output(tokio::process::Command::new("/nonexistent"), vec![]).await
        })
        .await,
        Err(ProcessError::Stopped(OperationStopped::Expired))
    ));
}

#[tokio::test]
pub async fn test_プロセス実行_入出力待ちを期限で止め子を回収する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("pid");
    let mut command = tokio::process::Command::new("sh");
    command
        .arg("-c")
        .arg("echo $$ > \"$1\"; exec sleep 30")
        .arg("test")
        .arg(&pid_file);
    let context = OperationContext::default()
        .with_deadline(Deadline::new(Instant::now() + Duration::from_millis(100)));
    // When
    let result = scope(context, async {
        output(command, vec![0; 1024 * 1024]).await
    })
    .await;
    // Then
    assert!(matches!(
        result,
        Err(ProcessError::Stopped(OperationStopped::Expired))
    ));
    let pid: i32 = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only checks whether the known child is still present.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
}

#[tokio::test]
pub async fn test_プロセス実行_取消で実行中の子を終了し回収する() {
    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("pid");
    let mut command = tokio::process::Command::new("sh");
    command
        .arg("-c")
        .arg("echo $$ > \"$1\"; exec sleep 30")
        .arg("test")
        .arg(&pid_file);
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(None, std::sync::Arc::new(token.clone()));
    let (result, pid) = tokio::join!(
        scope(context, async {
            output(command, vec![0; 1024 * 1024]).await
        }),
        async {
            let pid = wait_for_pid(&pid_file).await;
            token.cancel();
            pid
        }
    );
    assert!(matches!(
        result,
        Err(ProcessError::Stopped(OperationStopped::Cancelled))
    ));
    // SAFETY: signal 0 only checks whether the known child is still present.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
}

#[tokio::test]
pub async fn test_プロセス実行_外側waitの期限と取消でも子孫を終了する() {
    for cancelled in [false, true] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let parent_file = directory.path().join("parent");
        let descendant_file = directory.path().join("descendant");
        let mut command = tokio::process::Command::new("sh");
        command
            .arg("-c")
            .arg("echo $$ > \"$1\"; sleep 30 & echo $! > \"$2\"; wait")
            .arg("test")
            .arg(&parent_file)
            .arg(&descendant_file);
        let mut operation = Box::pin(scope(OperationContext::default(), output(command, vec![])));
        let descendant = tokio::select! {
            result = &mut operation => panic!("process completed before stop: {}", result.is_ok()),
            pid=wait_for_pid(&descendant_file)=>pid,
        };
        let token = tokio_util::sync::CancellationToken::new();
        let context = if cancelled {
            OperationContext::new(None, std::sync::Arc::new(token.clone()))
        } else {
            OperationContext::default()
                .with_deadline(Deadline::new(Instant::now() + Duration::from_millis(30)))
        };
        // When
        let (result, _) = tokio::join!(
            releashd::test_support::integration::platform::wait(&context, operation),
            async {
                if cancelled {
                    token.cancel();
                }
            }
        );
        // Then
        assert!(
            matches!(result, Err(stopped) if stopped == if cancelled { OperationStopped::Cancelled } else { OperationStopped::Expired })
        );
        for pid in [wait_for_pid(&parent_file).await, descendant] {
            wait_for_exit(pid).await;
        }
    }
}

#[tokio::test]
pub async fn test_プロセス実行_正常完了でも出力を切り離した子孫を残さない() {
    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("descendant");
    let mut command = tokio::process::Command::new("sh");
    command
        .arg("-c")
        .arg("sleep 30 >/dev/null 2>&1 & echo $! > \"$1\"")
        .arg("test")
        .arg(&pid_file);
    assert!(output(command, vec![])
        .await
        .unwrap_or_else(|_| panic!("process failed"))
        .status
        .success());
    let pid: i32 = std::fs::read_to_string(pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wait_for_exit(pid).await;
}

async fn wait_for_pid(path: &std::path::Path) -> i32 {
    wait_until(
        Duration::from_secs(5),
        &format!("PID written to {}", path.display()),
        async || {
            std::fs::read_to_string(path)
                .ok()
                .and_then(|text| text.trim().parse::<i32>().ok())
        },
        Option::is_some,
    )
    .await
    .unwrap()
}

async fn wait_for_exit(pid: i32) {
    let error = wait_until(
        Duration::from_secs(5),
        &format!("process {pid} exits"),
        async || {
            // SAFETY: signal zero checks the known test process without changing it.
            (unsafe { libc::kill(pid, 0) } != 0).then(io::Error::last_os_error)
        },
        Option::is_some,
    )
    .await
    .unwrap();
    assert_eq!(error.raw_os_error(), Some(libc::ESRCH));
}
