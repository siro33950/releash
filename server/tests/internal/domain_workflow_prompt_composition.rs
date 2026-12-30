use releashd::test_support::integration::process::spawn_shell_command;
use releashd::test_support::integration::process::OutputLimit;
use releashd::test_support::integration::workflow::resolve_command_environment;
use releashd::test_support::integration::workflow::WorkflowDefinitionContent;
use releashd::test_support::integration::workflow::WorkflowValue;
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
    let command = workflow
        .node_by_name("judge")
        .unwrap()
        .command_spec()
        .unwrap();
    let cwd = TempDir::new().unwrap();

    for expected in [true, false] {
        let reviews = WorkflowValue::Object(
            [
                (
                    "review-a".into(),
                    WorkflowValue::Object([("lgtm".into(), WorkflowValue::Boolean(true))].into()),
                ),
                (
                    "review-b".into(),
                    WorkflowValue::Object(
                        [("lgtm".into(), WorkflowValue::Boolean(expected))].into(),
                    ),
                ),
            ]
            .into(),
        );
        let bindings = [("reviews".to_string(), reviews)];

        // When
        let rendered = resolve_command_environment(&command.env, &bindings).unwrap();
        let output = spawn_shell_command(
            cwd.path(),
            &command.run,
            rendered
                .into_iter()
                .map(|(k, v)| (k.as_str().to_string(), v)),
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
