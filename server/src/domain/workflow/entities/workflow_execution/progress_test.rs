use super::*;
use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
use crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id;

#[test]
fn test_成果提出_schemaを満たす成果の値を保持する() {
    // Given
    let workflow = {
        use crate::domain::workflow::*;
        WorkflowDefinitionContent {
            schemas: [(
                "spec-directory".into(),
                SchemaDef::Object {
                    properties: [
                        ("spec_dir".into(), SchemaDef::String { r#enum: None }),
                        ("design".into(), SchemaDef::String { r#enum: None }),
                    ]
                    .into(),
                    required: ["spec_dir".into(), "design".into()].into(),
                },
            )]
            .into(),
            ..fixture::workflow(
                "wf",
                vec![NodeDefinition {
                    artifact: Some("spec-directory".into()),
                    ..fixture::codex_session("main")
                }],
            )
        }
    }
    .load(&mut new_definition_id)
    .unwrap();
    let value = WorkflowValue::Object(
        [
            (
                "spec_dir".into(),
                WorkflowValue::String("docs/specs/feat-token".into()),
            ),
            ("design".into(), WorkflowValue::String("design.md".into())),
        ]
        .into_iter()
        .collect(),
    );
    // When
    let output = SubmittedOutput::validate(
        &workflow,
        workflow.entry(),
        "spec-directory".into(),
        value.clone(),
        &["SECRET_TOKEN".into()],
    )
    .unwrap();
    // Then
    assert_eq!(output.artifact, value);
}
