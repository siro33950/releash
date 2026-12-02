#![cfg(target_os = "macos")]

use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

struct Home {
    root: tempfile::TempDir,
    current: PathBuf,
}

impl Home {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("Library/Application Support");
        let suffix = if cfg!(debug_assertions) { ".dev" } else { "" };
        Self {
            current: base.join(format!("releash{suffix}")),
            root,
        }
    }

    fn status(&self) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_releash"))
            .env("HOME", self.root.path())
            .env_remove("RELEASH_DATA_DIR")
            .env("XDG_CONFIG_HOME", self.root.path().join("config"))
            .env("CLAUDE_CONFIG_DIR", self.root.path().join("claude"))
            .env("CODEX_HOME", self.root.path().join("codex"))
            .env("RELEASH_WORKFLOWS_DIR", self.current.join("workflows"))
            .env("SHELL", "/bin/sh")
            .current_dir(self.root.path())
            .args(["status", "--json"])
            .output()
            .unwrap();
        serde_json::from_slice(&success(output)).unwrap()
    }
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn test_b021_既定保存先_statusがビルド種別に対応した新保存先を示す() {
    // Given
    let home = Home::new();
    // When
    let status = home.status();
    // Then
    assert_eq!(status["data_dir"], home.current.to_str().unwrap());
    assert_eq!(status["running"], false);
}
