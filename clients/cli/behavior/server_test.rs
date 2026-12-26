#![cfg(all(unix, feature = "behavior-test"))]
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

fn releash(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_releash"));
    command
        .env("HOME", home)
        .env_remove("RELEASH_DATA_DIR")
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("CLAUDE_CONFIG_DIR", home.join("claude"))
        .env("CODEX_HOME", home.join("codex"))
        .env("SHELL", "/bin/sh")
        .current_dir(home);
    command
}

fn run(root: &Path, args: &[&str]) -> Output {
    releash(root)
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn json(output: Output) -> Value {
    serde_json::from_str(&success(output)).unwrap()
}

fn integer(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str()?.parse().ok())
        .unwrap_or_else(|| panic!("not an integer: {value}"))
}

/// client-api.json に記録された daemon の pid と起動時刻
fn recorded_process(discovery_file: &Path) -> (u32, u64) {
    let recorded: Value = serde_json::from_slice(&std::fs::read(discovery_file).unwrap()).unwrap();
    (
        integer(&recorded["pid"]) as u32,
        integer(&recorded["process_started_at"]),
    )
}

/// OS のプロセス一覧から読んだ起動時刻
fn process_started_at(pid: u32) -> Option<u64> {
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .map(|process| process.start_time())
        .filter(|started_at| *started_at != 0)
}

fn is_running((pid, started_at): (u32, u64)) -> bool {
    process_started_at(pid) == Some(started_at)
}

struct RunningServer(PathBuf);
impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = Command::new(env!("CARGO_BIN_EXE_releash"))
            .arg("--data-dir")
            .arg(&self.0)
            .args(["server", "stop"])
            .output();
    }
}

#[test]
fn test_cli_起動後も独立して稼働し重複起動せず再起動して停止する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let discovery_file = root.join("data/client-api.json");
    let _cleanup = RunningServer(root.join("data"));
    // When
    let status = run(root, &["status", "--json"]);
    // Then
    assert!(success(status).contains("\"running\": false"));
    // When
    let started = run(root, &["server", "start"]);
    // Then
    assert!(success(started).contains("server started"));
    let first_discovery = std::fs::read(&discovery_file).unwrap();
    let first: Value = serde_json::from_slice(&first_discovery).unwrap();
    let first_process = recorded_process(&discovery_file);
    assert!(is_running(first_process));
    // When
    let duplicate = run(root, &["server", "start"]);
    // Then
    assert!(success(duplicate).contains("already running"));
    assert_eq!(std::fs::read(&discovery_file).unwrap(), first_discovery);
    // When
    let standalone = root.join("releash");
    std::fs::copy(env!("CARGO_BIN_EXE_releash"), &standalone).unwrap();
    let standalone_start = Command::new(standalone)
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["server", "start"])
        .output()
        .unwrap();
    // Then
    assert_eq!(success(standalone_start), "server is already running\n");
    assert_eq!(std::fs::read(&discovery_file).unwrap(), first_discovery);
    // When
    let status = json(run(root, &["status", "--json"]));
    // Then
    assert_eq!(status["client"]["protocol"], 2);
    assert_eq!(status["server"]["protocol"], 2);
    assert_eq!(status["release_compatibility"], "compatible");
    assert_eq!(status["server"]["daemonId"], first["daemon_id"]);
    assert_eq!(
        integer(&status["server"]["pid"]),
        u64::from(first_process.0)
    );
    assert_eq!(
        integer(&status["server"]["processStartedAt"]),
        first_process.1
    );
    assert_eq!(status["server"]["servingStatus"], "SERVING_STATUS_SERVING");
    assert!(!status
        .to_string()
        .contains(first["token"].as_str().unwrap()));
    // When
    let restarted = run(root, &["server", "restart"]);
    // Then
    assert!(success(restarted).contains("stopped and started"));
    let second: Value = serde_json::from_slice(&std::fs::read(&discovery_file).unwrap()).unwrap();
    let second_process = recorded_process(&discovery_file);
    assert_ne!(second["daemon_id"], first["daemon_id"]);
    assert!(!is_running(first_process));
    // When
    let stopped = run(root, &["server", "stop"]);
    // Then
    assert!(success(stopped).contains("server stopped"));
    assert!(!discovery_file.exists());
    assert!(!is_running(second_process));
    for started in [true, false] {
        // When
        let output = run(root, &["server", "start", "--json"]);
        // Then
        assert!(output.stderr.is_empty());
        assert_eq!(json(output), serde_json::json!({"started": started}));
    }
    // When
    let stopped = run(root, &["server", "stop"]);
    let stopped_again = run(root, &["server", "stop"]);
    // Then
    success(stopped);
    assert_eq!(stopped_again.status.code(), Some(1));
    // When
    let restarted = run(root, &["server", "restart"]);
    // Then
    assert!(success(restarted).contains("was not running; started"));
    // When
    let stopped = run(root, &["server", "stop"]);
    let launched = run(root, &[]);
    // Then
    success(stopped);
    let output = success(launched);
    assert!(output.contains("server: running"));
    assert!(output.contains("compatibility: compatible"));
    assert!(discovery_file.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn test_cli_app内の引数なし実行_symlink経由でも隣のサーバ起動後に実体のappを開く() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::time::{Duration, Instant};
    for (through_symlink, custom_data_dir) in [(false, false), (true, false), (false, true)] {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let data_dir = if custom_data_dir {
            root.join("data")
        } else {
            let status = json(releash(&root).args(["status", "--json"]).output().unwrap());
            PathBuf::from(status["data_dir"].as_str().unwrap())
        };
        let discovery_file = data_dir.join("client-api.json");
        let _cleanup = RunningServer(data_dir.clone());
        let app = root.join("Launch Target.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(app.join("Contents/Resources/workflows")).unwrap();
        let cli = macos.join("releash");
        std::fs::copy(env!("CARGO_BIN_EXE_releash"), &cli).unwrap();
        let backend = Path::new(env!("CARGO_BIN_EXE_releash")).with_file_name("releashd");
        assert!(
            backend.is_file(),
            "build releashd before running CLI behavior tests"
        );
        symlink(backend, macos.join("daemon-bin")).unwrap();
        let daemon = macos.join("releashd");
        std::fs::write(&daemon, "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$0\" > \"${0%/*}/started-daemon\"\nexec \"${0%/*}/daemon-bin\" \"$@\"\n").unwrap();
        std::fs::set_permissions(&daemon, std::fs::Permissions::from_mode(0o700)).unwrap();
        let app_executable = macos.join("record-launch");
        std::fs::write(&app_executable, "#!/bin/sh\nset -eu\ntest -s \"${0%/*}/started-daemon\"\n/bin/cp \"$(/bin/cat \"${0%/*}/discovery-path\")\" \"${0%/*}/opened-discovery.json\"\nprintf '%s\\n' \"$0\" > \"${0%/*}/opened-executable.tmp\"\n/bin/mv \"${0%/*}/opened-executable.tmp\" \"${0%/*}/opened-executable\"\n").unwrap();
        std::fs::set_permissions(&app_executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.releash.test.launch.{}</string>
<key>CFBundleName</key><string>Launch Target</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>record-launch</string>
<key>LSUIElement</key><true/>
</dict></plist>
"#, uuid::Uuid::new_v4().simple())).unwrap();
        std::fs::write(
            macos.join("discovery-path"),
            discovery_file.to_str().unwrap(),
        )
        .unwrap();
        let invocation = if through_symlink {
            let link_directory = root.join("Link Location.app/Contents/MacOS");
            std::fs::create_dir_all(&link_directory).unwrap();
            let link = link_directory.join("releash");
            symlink(&cli, &link).unwrap();
            link
        } else {
            cli
        };
        assert!(!discovery_file.exists());
        let invocation_data_dir = if through_symlink {
            std::fs::create_dir_all(&data_dir).unwrap();
            let alias = root.join("data-alias");
            symlink(&data_dir, &alias).unwrap();
            alias
        } else {
            data_dir.clone()
        };
        // When
        let output = Command::new(invocation)
            .arg("--data-dir")
            .arg(&invocation_data_dir)
            .env("HOME", &root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("CLAUDE_CONFIG_DIR", root.join("claude"))
            .env("CODEX_HOME", root.join("codex"))
            .env("SHELL", "/bin/sh")
            .current_dir(&root)
            .output()
            .unwrap();
        // Then
        let output = success(output);
        if custom_data_dir {
            assert!(output
                .starts_with("app was not opened: data dir differs from the desktop default\n"));
            assert!(output.contains("server: running"));
            assert!(output.contains("compatibility: compatible"));
            assert!(is_running(recorded_process(&discovery_file)));
            assert!(!macos.join("opened-executable").exists());
            continue;
        }
        assert!(output.is_empty());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !macos.join("opened-executable").exists() {
            assert!(
                Instant::now() < deadline,
                "app executable was not launched (symlink={through_symlink})"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            std::fs::read_to_string(macos.join("started-daemon"))
                .unwrap()
                .trim(),
            daemon.to_str().unwrap()
        );
        assert_eq!(
            std::fs::read_to_string(macos.join("opened-executable"))
                .unwrap()
                .trim(),
            app_executable.to_str().unwrap()
        );
        assert_eq!(
            std::fs::read(macos.join("opened-discovery.json")).unwrap(),
            std::fs::read(&discovery_file).unwrap()
        );
        assert!(is_running(recorded_process(&discovery_file)));
    }
}

#[cfg(target_os = "macos")]
struct Home {
    root: tempfile::TempDir,
    current: PathBuf,
}

#[cfg(target_os = "macos")]
impl Home {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let status = json(
            releash(root.path())
                .args(["status", "--json"])
                .output()
                .unwrap(),
        );
        Self {
            current: PathBuf::from(status["data_dir"].as_str().unwrap()),
            root,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = releash(self.root.path());
        command
            .env("RELEASH_WORKFLOWS_DIR", self.current.join("workflows"))
            .args(args);
        command
    }

    fn servers(&self) -> Vec<(u32, u64)> {
        use sysinfo::{ProcessStatus, UpdateKind};
        let executable = Path::new(env!("CARGO_BIN_EXE_releash"))
            .with_file_name("releashd")
            .canonicalize()
            .unwrap();
        let mut home = std::ffi::OsString::from("HOME=");
        home.push(self.root.path());
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_exe(UpdateKind::Always)
                .with_environ(UpdateKind::Always),
        );
        system
            .processes()
            .values()
            .filter(|process| {
                process.exe() == Some(executable.as_path())
                    && process.environ().contains(&home)
                    && process.status() != ProcessStatus::Zombie
            })
            .map(|process| (process.pid().as_u32(), process.start_time()))
            .collect()
    }
}

#[cfg(target_os = "macos")]
impl Drop for Home {
    fn drop(&mut self) {
        use std::time::{Duration, Instant};
        let servers = self.servers();
        let _ = self
            .command(&[
                "--data-dir",
                self.current.to_str().unwrap(),
                "server",
                "stop",
            ])
            .output();
        for server in self.servers() {
            if servers.contains(&server) && is_running(server) {
                // discovery に記録されなかった、このテストの daemon も終了させる。
                unsafe { libc::kill(server.0 as libc::pid_t, libc::SIGKILL) };
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.servers().is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn test_b026_並行起動_一つのサーバだけが起動する() {
    // Given
    let home = Home::new();
    let discovery_file = home.current.join("client-api.json");
    // When
    let first = home
        .command(&["server", "start", "--json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let second = home
        .command(&["server", "start", "--json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let outputs = [
        first.wait_with_output().unwrap(),
        second.wait_with_output().unwrap(),
    ];
    // Then
    assert!(
        outputs.iter().any(|output| output.status.success()),
        "{outputs:?}"
    );
    let running = std::fs::read(&discovery_file).unwrap();
    let process = recorded_process(&discovery_file);
    assert_eq!(home.servers(), vec![process]);
    // When
    let repeated = home.command(&["server", "start"]).output().unwrap();
    // Then
    success(repeated);
    assert_eq!(std::fs::read(&discovery_file).unwrap(), running);
    assert_eq!(home.servers(), vec![process]);
}

mod workflow_identity;
