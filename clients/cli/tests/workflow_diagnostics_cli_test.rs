#[allow(dead_code)]
mod support;
use prost::Message;
use releash::wire;
use std::process::Command;

const RELEASH_CLI_PATH: &str = env!("CARGO_BIN_EXE_releash");

fn summary(error_count: u64) -> wire::DiagnosticSummary {
    wire::DiagnosticSummary {
        error_count: Some(error_count),
        info_count: Some(0),
    }
}

fn report(with_error: bool) -> wire::DiagnosticReport {
    let errors = u64::from(with_error);
    let items = if with_error {
        vec![wire::DiagnosticItem {
            code: Some("WFS002".into()),
            severity: Some(wire::Severity {
                value: Some(wire::severity::Value::Error as i32),
            }),
            stage: Some(wire::DiagnosticStage {
                value: Some(wire::diagnostic_stage::Value::ParseShape as i32),
            }),
            span: Some(wire::DiagnosticSpan {
                source: None,
                start_line: Some(7),
                start_col: Some(7),
                end_line: Some(7),
                end_col: Some(17),
            }),
            message: Some("invalid session permission 'unknown'".into()),
            workflow_name: Some("fixture".into()),
            node_name: Some("main".into()),
            prompt_path: Some("missing.md".into()),
            file: None,
            prompt_kind: Some("user".into()),
            field: Some("permission".into()),
        }]
    } else {
        Vec::new()
    };
    wire::DiagnosticReport {
        items: Some(wire::ListDiagnosticItem { items }),
        workflows: vec![wire::DiagnosedWorkflow {
            name: "fixture".into(),
            origin: 1,
            files: vec![wire::OriginFile {
                origin: 1,
                path: "fixture.yml".into(),
            }],
            hidden_by: vec![],
            summary: Some(summary(errors)),
        }],
        prompts: vec![],
        total: Some(summary(errors)),
    }
}

fn report_json(with_error: bool) -> serde_json::Value {
    let errors = u64::from(with_error);
    let items = if with_error {
        serde_json::json!([{
            "code": "WFS002",
            "field": "permission", "prompt_path": "missing.md", "prompt_kind": "user",
            "message": "invalid session permission 'unknown'",
            "node_name": "main",
            "severity": "error",
            "span": {"end_col": 17, "end_line": 7, "start_col": 7, "start_line": 7},
            "stage": "parse_shape",
            "workflow_name": "fixture"
        }])
    } else {
        serde_json::json!([])
    };
    serde_json::json!({
        "prompts": [],
        "items": items,
        "total": {"error_count": errors, "info_count": 0},
        "workflows":[{"name":"fixture","origin":"user","files":[{"origin":"user","path":"fixture.yml"}],"hiddenBy":[],"summary":{"error_count":errors,"info_count":0}}]
    })
}

/// 要求の dir を確かめ、report を返す偽サーバ
fn diagnostics_server(
    expected_worktree: Option<String>,
    expected_dir: Option<String>,
    response: Result<wire::DiagnosticReport, &'static str>,
) -> support::Server {
    support::Server::start_unary(Box::new(move |method, body| {
        assert!(method.contains("/DiagnoseWorkflowDirectory "));
        assert_eq!(
            wire::DiagnoseWorkflowDirectoryRequest::decode(body).unwrap(),
            wire::DiagnoseWorkflowDirectoryRequest {
                worktree: expected_worktree.clone(),
                dir: expected_dir.clone()
            }
        );
        match &response {
            Ok(report) => (
                200,
                wire::DiagnoseWorkflowDirectoryResponse {
                    report: Some(report.clone()),
                }
                .encode_to_vec(),
            ),
            Err(error) => (404, error.as_bytes().to_vec()),
        }
    }))
}

#[test]
fn test_診断cli_アプリ未起動時は既存commandと同じ失敗になる() {
    // Given
    let data_directory = tempfile::tempdir().unwrap();
    let fixture_directory = tempfile::tempdir().unwrap();

    // When
    let diagnostics = Command::new(RELEASH_CLI_PATH)
        .args(["workflow", "diagnostics", "--dir"])
        .arg(fixture_directory.path())
        .env("RELEASH_DATA_DIR", data_directory.path())
        .output()
        .unwrap();
    let existing_command = Command::new(RELEASH_CLI_PATH)
        .args([
            "workflow",
            "output",
            "submit",
            "--node-execution",
            "00000000-0000-4000-8000-000000000456",
        ])
        .env("RELEASH_DATA_DIR", data_directory.path())
        .output()
        .unwrap();

    // Then
    assert_eq!(diagnostics.status.code(), Some(1));
    assert!(diagnostics.stdout.is_empty());
    assert_eq!(diagnostics.status.code(), existing_command.status.code());
    assert_eq!(diagnostics.stderr, existing_command.stderr);
    assert_eq!(
        String::from_utf8(diagnostics.stderr).unwrap().trim(),
        "error: unavailable: server is not running"
    );
}

#[test]
fn test_診断cli_helpに対象directoryと終了コードと出力形式が載る() {
    // Given
    let arguments = ["workflow", "diagnostics", "--help"];

    // When
    let output = Command::new(RELEASH_CLI_PATH)
        .args(arguments)
        .output()
        .unwrap();

    // Then
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "--dir",
        "--json",
        "--worktree",
        "直下",
        "出力形式",
        "終了コード",
        "0  severity error",
        "3  severity error",
        "1  command 自体の失敗",
        "2  引数が不正",
    ] {
        assert!(stdout.contains(expected), "missing help text: {expected}");
    }
}

#[test]
fn test_診断cli_dir指定の要求を送りreportをそのままjsonで出しerrorの有無で終了コードを変える() {
    for (with_error, code) in [(true, 3), (false, 0)] {
        // Given
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path().to_str().unwrap();
        let server = diagnostics_server(None, Some(dir.into()), Ok(report(with_error)));

        // When
        let output = server.run(&["workflow", "diagnostics", "--dir", dir, "--json"]);

        // Then
        assert_eq!(output.status.code(), Some(code));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
            report_json(with_error)
        );
        assert!(output.stderr.is_empty());
        assert_eq!(server.finish().len(), 2);
    }
}

#[test]
fn test_診断cli_dir省略時はdir無しで要求し人向け表示にdiagnosticと件数を出す() {
    // Given
    let mut data = report(true);
    let user = data.workflows[0].files[0].clone();
    data.items.as_mut().unwrap().items[0].file = Some(user.clone());
    data.workflows.push(wire::DiagnosedWorkflow {
        name: "fixture".into(),
        origin: wire::DefinitionOrigin::Builtin as i32,
        files: vec![wire::OriginFile {
            origin: wire::DefinitionOrigin::Builtin as i32,
            path: "fixture.lua".into(),
        }],
        hidden_by: vec![user],
        summary: Some(summary(0)),
    });
    data.prompts.push(wire::DiagnosedPrompt {
        path: "coding.md".into(),
        kind: "system".into(),
        origin: wire::DefinitionOrigin::User as i32,
        hidden_files: vec![wire::OriginFile {
            origin: wire::DefinitionOrigin::Builtin as i32,
            path: "coding.md".into(),
        }],
        summary: Some(summary(0)),
    });
    let server = diagnostics_server(None, None, Ok(data));

    // When
    let output = server.run(&["workflow", "diagnostics"]);

    // Then
    assert_eq!(output.status.code(), Some(3));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(serde_json::from_str::<serde_json::Value>(&stdout).is_err());
    assert!(stdout.lines().any(|line| line.contains("WFS002")
        && line.contains("user:fixture.yml")
        && line.contains("prompt=user/missing.md")));
    for expected in [
        "workflow fixture user:fixture.yml",
        "workflow fixture builtin:fixture.lua hidden by user:fixture.yml",
        "prompt system user:coding.md",
        "builtin:coding.md hidden by user:coding.md",
    ] {
        assert!(stdout.lines().any(|line| line == expected), "{stdout}");
    }
    assert!(stdout.lines().any(|line| line.starts_with("1 error, ")));
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn test_診断cli_サーバのnot_foundを終了コード1とstderrのjsonにする() {
    // Given
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("missing");
    let server = diagnostics_server(
        None,
        Some(missing.to_str().unwrap().into()),
        Err(r#"{"code":"not_found","message":"Command failed"}"#),
    );

    // When
    let output = server.run(&[
        "workflow",
        "diagnostics",
        "--dir",
        missing.to_str().unwrap(),
        "--json",
    ]);

    // Then
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stderr).unwrap(),
        serde_json::json!({"error":{"code":"not_found","message": "Command failed"}})
    );
    assert!(!missing.exists());
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn test_診断cli_worktreeを送信しdirとの併用を拒む() {
    // Given
    let server = diagnostics_server(Some("/repo".into()), None, Ok(report(false)));
    // When
    let output = server.run(&["workflow", "diagnostics", "--worktree", "/repo"]);
    let conflict = server.run(&[
        "workflow",
        "diagnostics",
        "--worktree",
        "/repo",
        "--dir",
        "d",
    ]);
    // Then
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(conflict.status.code(), Some(2));
}
