use releashd::test_support::integration::process::spawn_shell_command;
use releashd::test_support::integration::process::OutputLimit;
use releashd::test_support::integration::workflow::render_parameter_references;
use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
use serde_json::json;
use serde_json::Value;
use tempfile::TempDir;

#[tokio::test]
pub async fn test_fanout集約command_fixtureのjqがmapの全slotのlgtmを判定する() {
    // Given
    let workflow: WorkflowDefinitionContent =
        releashd::test_support::integration::workflow::parse_workflow_yaml(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/adaptor/gateway/workflow/fixtures/valid/fanout-command-reducer.yml"
        )))
        .unwrap();
    let command = workflow.node_by_name("judge").unwrap().command().unwrap();
    let cwd = TempDir::new().unwrap();

    for (reviews, expected) in [
        (
            json!({"review-a": {"lgtm": true}, "review-b": {"lgtm": true}}),
            true,
        ),
        (
            json!({"review-a": {"lgtm": true}, "review-b": {"lgtm": false}}),
            false,
        ),
    ] {
        let bindings = [("reviews".to_string(), reviews)];

        // When
        let rendered = render_parameter_references(command, &bindings);
        let output = spawn_shell_command(
            cwd.path(),
            &rendered,
            std::iter::empty::<(String, String)>(),
            "fanout command reducer",
            OutputLimit {
                max_bytes: 4096,
                truncation_marker: "[truncated]",
            },
        )
        .unwrap()
        .wait()
        .await
        .unwrap();

        // Then
        assert_eq!(output.exit_code, 0, "{output:?}");
        let artifact: Value = serde_json::from_str(&output.stdout).unwrap();
        assert_eq!(artifact["all_lgtm"], json!(expected), "{bindings:?}");
    }
}
