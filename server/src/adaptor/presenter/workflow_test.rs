use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
pub(crate) mod tests {
    use super::super::*;
    use super::test_execution_id;

    #[test]
    fn test_定義概要_転送型に各項目を保持する() {
        // Given
        let domain = (
            crate::usecase::workflow::test_helpers::definition(
                workflow::WorkflowDefinitionContent {
                    name: "wf".into(),
                    description: "desc".into(),
                    ..Default::default()
                },
            ),
            true,
        );
        // When
        let mapped =
            crate::adaptor::presenter::client::WorkflowSummaryDto::try_from(domain).unwrap();
        // Then
        assert_eq!(mapped.name.as_deref(), Some("wf"));
        assert_eq!(mapped.description.as_deref(), Some("desc"));
        assert_eq!(mapped.origin, 1);
        assert_eq!(mapped.is_running, Some(true));
        assert_eq!(
            mapped.source_format.unwrap().value,
            Some(crate::adaptor::presenter::client::workflow_source_format::Value::Yaml as i32)
        );
        assert!(!mapped.duplicated);
    }

    #[test]
    fn test_facet概要_転送型に各項目を保持する() {
        // Given
        let file = crate::usecase::workflow::test_helpers::test_origins().directories()[0]
            .child("coding")
            .unwrap();
        let domain = workflow::services::facet_loading::ReferencedFacet {
            facet: workflow::Facet::restore(
                file,
                "
# desc
body"
                    .into(),
            ),
            kind: workflow::FacetKind::Policy,
            usage: vec![],
            hidden: vec![],
        };
        // When
        let mapped = crate::adaptor::presenter::client::FacetSummaryDto::try_from(domain).unwrap();
        // Then
        assert_eq!(mapped.path, "coding");
        assert_eq!(mapped.kind.as_deref(), Some("policy"));
        assert!(mapped.hidden_files.is_empty());
        assert_eq!(mapped.origin, 1);
    }

    fn artifact(node_name: &str) -> workflow::Artifact {
        workflow::Artifact {
            node_name: node_name.to_string(),
            contract: Some("result".to_string()),
            value: crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(
                serde_json::json!({"ok": true}),
            ),
            request_id: None,
            submitted_at: None,
            produced_at: 2.0,
        }
    }

    fn node() -> workflow::NodeExecution {
        workflow::NodeExecution {
            superseded_by: None,
            process_presence: Default::default(),
            worktree: None,
            id: test_execution_id("node-1"),
            execution_id: "execution-1".to_string(),
            node_name: "review".to_string(),
            kind: workflow::NodeKindName::Session,
            attempt: 1,
            status: workflow::NodeExecutionStatus::WaitingApproval,
            session_id: Some("session-1".to_string()),
            display_command: None,
            shell: None,
            cwd: None,
            result_summary: None,
            artifact: Some(artifact("review")),
            token_usage: Some(workflow::TokenUsage {
                input_tokens: 3,
                output_tokens: 2,
            }),

            parent: None,
            completion_signals: workflow::NodeCompletionSignalState::StopReceived,
            started_at: 1.5,
            completed_at: None,
        }
    }

    #[test]
    fn maps_complete_public_read_model() {
        let node = node();
        let execution = workflow::ExecutionTree {
            id: "execution-1".to_string(),
            workflow_name: "review".to_string(),
            status: workflow::ExecutionStatus::Running,
            current_node: Some("review".to_string()),
            worktree_path: "/repo".to_string(),
            started_at: 1.0,
            updated_at: 2.0,
            completed_at: None,
            total_token_usage: workflow::TokenUsage {
                input_tokens: 3,
                output_tokens: 2,
            },
            node_executions: vec![node.clone()],
            artifacts: vec![artifact("request")],
            fanouts: vec![workflow::Fanout {
                parent: node,
                children: Vec::new(),
                artifact: Some(artifact("review")),
            }],
            approval_target: Some(workflow::ApprovalTarget {
                node_execution_id: test_execution_id("node-1"),
                node_name: "review".to_string(),
                session_id: Some("session-1".to_string()),
            }),
        };

        let value = crate::adaptor::presenter::client::from_message(
            "releash.client.v1.WorkflowExecutionView",
            &crate::adaptor::presenter::client::WorkflowExecutionView::try_from(
                workflow_execution_to_view(execution),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(value["id"], "execution-1");
        assert_eq!(value["currentNode"], "review");
        assert_eq!(value["nodeExecutions"][0]["artifact"]["nodeName"], "review");
        assert_eq!(value["fanouts"][0]["parent"]["id"], "node-1");
        assert_eq!(value["approvalTarget"]["sessionId"], "session-1");
        assert_eq!(value["nodeExecutions"][0]["submitReceived"], false);
        assert_eq!(value["nodeExecutions"][0]["stopReceived"], true);
        assert_eq!(value["nodeExecutions"][0]["waitingFor"], "submit");
        assert_eq!(value["nodeExecutions"][0]["canApprove"], true);
        assert_eq!(value["nodeExecutions"][0]["canRetry"], false);
        assert_eq!(value["nodeExecutions"][0]["hasArtifact"], true);
    }

    #[test]
    fn maps_masked_command_display_to_camel_case_wire_field() {
        let mut command = node();
        command.kind = workflow::NodeKindName::Command;
        command.session_id = None;
        command.display_command = Some("printf '[REDACTED]'".to_string());

        let value = crate::adaptor::presenter::client::from_message(
            "releash.client.v1.NodeExecutionView",
            &crate::adaptor::presenter::client::NodeExecutionView::try_from(
                node_execution_to_view_with_retry(command, false),
            )
            .unwrap(),
        )
        .unwrap();

        assert_eq!(value["displayCommand"], "printf '[REDACTED]'");
        assert!(value.get("display_command").is_none());
    }
}

#[test]
fn test_定義の概要と詳細_読取失敗と名前の重複を区別する() {
    use crate::adaptor::presenter::client::{WorkflowDto, WorkflowSummaryDto};
    use crate::domain::workflow::*;
    // Given
    let directories = crate::usecase::workflow::test_helpers::test_origins().directories();
    let user = &directories[0];
    let catalog = WorkflowCatalog::new(vec![
        user.child("broken.yml").unwrap(),
        user.child("duplicate.yml").unwrap(),
        user.child("duplicate.lua").unwrap(),
        directories[1].child("builtin.yml").unwrap(),
    ]);
    for entry in catalog.entries() {
        let definition = WorkflowDefinition::restore(entry.clone(), |_| {
            crate::usecase::workflow::test_helpers::unreadable("broken", "unreadable")
        });
        let Err(WorkflowError::Diagnostics(items)) = definition.content() else {
            panic!()
        };
        // When
        let summary = WorkflowSummaryDto::try_from((definition.clone(), false)).unwrap();
        let detail = WorkflowDto::try_from((definition.clone(), items.clone())).unwrap();
        // Then
        assert_eq!(summary.duplicated, entry.is_duplicated());
        assert_eq!(detail.duplicated, entry.is_duplicated());
        assert_eq!(
            detail.can_open_in_editor,
            !entry.is_duplicated() && entry.origin() == DefinitionOrigin::User
        );
        assert_eq!(
            detail.diagnostics[0].code.as_deref(),
            Some(if entry.is_duplicated() {
                "WFS006"
            } else {
                "WFS001"
            })
        );
    }
}
