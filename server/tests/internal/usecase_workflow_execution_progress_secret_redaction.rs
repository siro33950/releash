use crate::usecase_workflow_execution_progress_test_helpers::Fixture;
use releashd::test_support::integration::providers::ProviderExecutionTreeStopCommand;
use releashd::test_support::integration::repository::ConfigSecretRepository;
use releashd::test_support::integration::settings::AppConfig;
use releashd::test_support::integration::workflow::command_artifact;
use releashd::test_support::integration::workflow::ApprovalCommand;
use releashd::test_support::integration::workflow::CommandOutput;
use releashd::test_support::integration::workflow::NodeFact;

use releashd::test_support::integration::providers::ProviderExecutionTreeStopTransaction;
use releashd::test_support::integration::workflow::SubmitOutputArtifact;
use releashd::test_support::integration::workflow::SubmitOutputCommand;
use releashd::test_support::integration::workflow::{
    workflow_value_from_json, workflow_value_to_json,
};

use std::collections::BTreeMap;
use std::sync::Arc;

#[tokio::test]
pub async fn test_workflowの秘匿_設定取得失敗でも表示とartifactと承認でnotionを秘匿する() {
    for parse_failure in [false, true] {
        // Given
        let mut fixture = Fixture::new(0);
        let path = fixture._directory.path().join("releash.toml");
        if parse_failure {
            std::fs::write(&path, "[server]\ntoken = 'legacy-sensitive-value' invalid").unwrap();
        } else {
            std::fs::create_dir(&path).unwrap();
        }
        let config =
            toml::from_str("[notion.'/repo']\napi_token = 'notion-value-1234'\ndatabase_id = 'db'")
                .unwrap();
        let config: Arc<dyn ConfigSecretRepository> = Arc::new(AppConfig::new(config, path));
        fixture.app.secrets = Some(config.clone());
        fixture.host = fixture.restarted_host();
        let token = "notion-value-1234";

        // When
        let secrets =
            releashd::test_support::integration::workflow::collect_configured_secret_values(
                &fixture.app,
            );
        let display_command = releashd::test_support::integration::workflow::mask_sensitive_text(
            &format!("echo {token}"),
            &secrets,
        );
        let artifact = command_artifact(
            &BTreeMap::new(),
            None,
            &CommandOutput {
                stdout_value: None,
                exit_code: 0,
                stdout: token.into(),
                stderr: token.into(),
                duration_ms: 1,
            },
            &secrets,
        );

        // Then
        assert_eq!(display_command, "echo [REDACTED]");
        assert_eq!(
            artifact.value.as_object().unwrap()["stdout"].as_str(),
            Some("[REDACTED]")
        );
        assert_eq!(
            artifact.value.as_object().unwrap()["stderr"].as_str(),
            Some("[REDACTED]")
        );
        assert!(config
            .configured_secret_values()
            .unwrap()
            .contains(&token.to_string()));

        // Given
        let execution_id = fixture
            .start(
                "  main: {sequence: {children: [{review: {approval: true, next: exit}}]}}
  review:
    session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}
    artifact: result
schemas:
  result:
    type: object
    properties:
      value: {type: string}
    required: [value]",
            )
            .await;
        let snapshot = fixture
            .host
            .progress
            .test_load_execution(&execution_id)
            .await
            .unwrap();
        let node = snapshot
            .node_executions
            .iter()
            .find(|node| node.node_name == "review")
            .unwrap();
        let control = &fixture.host.runtime;

        // When
        control
            .submit_output(SubmitOutputCommand {
                node_execution_id: node.id.to_string(),
                artifact: Some(SubmitOutputArtifact {
                    contract: "result".into(),
                    value: workflow_value_from_json(serde_json::json!({"value": token})),
                }),
            })
            .await
            .unwrap();
        let recorded = control
            .commit_provider_stop(
                ProviderExecutionTreeStopCommand {
                    conversation_after_stop:
                        releashd::test_support::integration::sessions::conversation_after_stop(
                            snapshot.connected_session(&node.id).unwrap(),
                        ),
                    tree_id: execution_id.clone(),
                    node_execution_id: node.id.to_string(),
                    binding_id: "binding-redaction-test".into(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        recorded.follow_up.await.unwrap();
        control
            .resolve_approval(ApprovalCommand {
                execution_id: execution_id.clone(),
                node_name: node.node_name.clone(),
                node_execution_id: Some(node.id.clone()),
                comment: Some(token.into()),
            })
            .await
            .unwrap();

        // Then
        let records = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &execution_id,
        )
        .await
        .unwrap();
        let artifact = records
            .iter()
            .find_map(|record| match &record.fact {
                NodeFact::ArtifactProduced(fact) => Some(&fact.value),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            workflow_value_to_json(artifact),
            serde_json::json!({"value": "[REDACTED]"})
        );
        let comment = records
            .iter()
            .find_map(|record| match &record.fact {
                NodeFact::ApprovalGranted(fact) => fact.comment.as_deref(),
                _ => None,
            })
            .unwrap();
        assert_eq!(comment, "[REDACTED]");
    }
}
