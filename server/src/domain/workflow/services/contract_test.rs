pub(crate) mod contract_service_tests {
    use super::super::*;
    use crate::domain::workflow::value_objects::SchemaDef;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn test_validate_artifact_value_schemaで検証する() {
        // Given
        let schemas = BTreeMap::from([(
            "review".to_string(),
            SchemaDef::Object {
                properties: BTreeMap::from([(
                    "verdict".to_string(),
                    SchemaDef::String {
                        r#enum: Some(vec!["LGTM".to_string(), "FIX".to_string()]),
                    },
                )]),
                required: BTreeSet::from(["verdict".to_string()]),
            },
        )]);
        // When
        let valid = validate_artifact_value(
            &schemas,
            "review",
            WorkflowValue::Object(BTreeMap::from([(
                "verdict".into(),
                WorkflowValue::String("LGTM".into()),
            )])),
        );
        // Then
        assert!(matches!(
            valid,
            ContractValidationResult::Valid {
                result: Some(_),
                ..
            }
        ));

        let invalid = validate_artifact_value(
            &schemas,
            "review",
            WorkflowValue::Object(BTreeMap::from([(
                "verdict".into(),
                WorkflowValue::String("MAYBE".into()),
            )])),
        );
        assert!(matches!(
            invalid,
            ContractValidationResult::Invalid(ContractViolation {
                reason,
                ..
            }) if reason == "schema_violation"
        ));
    }

    #[test]
    fn test_contract_prompt_guidance_explains_object_schema_and_extra_fields() {
        let schemas = BTreeMap::from([(
            "spec-directory".to_string(),
            SchemaDef::Object {
                properties: BTreeMap::from([(
                    "spec_dir".to_string(),
                    SchemaDef::String { r#enum: None },
                )]),
                required: BTreeSet::from(["spec_dir".to_string()]),
            },
        )]);

        let guidance = render_contract_prompt_guidance(&schemas, "spec-directory").unwrap();

        assert!(guidance.contains("\"spec_dir\": \"string\""));
        assert!(guidance.contains("\"required\": ["));
        assert!(!guidance.contains("additionalProperties"));
        assert!(guidance.contains("Fields not listed in `properties` are accepted"));
        assert!(render_contract_prompt_guidance(&schemas, "missing").is_none());
    }

    #[test]
    fn test_contract_prompt_guidance_includes_all_transitive_item_schemas() {
        let schemas = BTreeMap::from([
            (
                "plan-review-result".to_string(),
                SchemaDef::Object {
                    properties: BTreeMap::from([(
                        "findings".to_string(),
                        SchemaDef::Array {
                            items: "plan-review-finding".to_string(),
                        },
                    )]),
                    required: BTreeSet::from(["findings".to_string()]),
                },
            ),
            (
                "plan-review-finding".to_string(),
                SchemaDef::Object {
                    properties: BTreeMap::from([(
                        "evidence".to_string(),
                        SchemaDef::Array {
                            items: "workflow-text".to_string(),
                        },
                    )]),
                    required: BTreeSet::from(["evidence".to_string()]),
                },
            ),
            (
                "workflow-text".to_string(),
                SchemaDef::String { r#enum: None },
            ),
        ]);

        let guidance = render_contract_prompt_guidance(&schemas, "plan-review-result").unwrap();

        assert!(guidance.contains("## Referenced Contract schemas"));
        assert!(guidance.contains("\"plan-review-finding\": {"));
        assert!(guidance.contains("\"workflow-text\": \"string\""));
        assert!(guidance.contains("Every transitive Contract needed"));
        assert!(guidance.contains("do not inspect Releash application data"));
    }

    #[test]
    fn test_contract_prompt_guidance_handles_schema_reference_cycles_once() {
        let schemas = BTreeMap::from([
            (
                "root".to_string(),
                SchemaDef::Array {
                    items: "child".to_string(),
                },
            ),
            (
                "child".to_string(),
                SchemaDef::Array {
                    items: "root".to_string(),
                },
            ),
        ]);

        let guidance = render_contract_prompt_guidance(&schemas, "root").unwrap();

        assert_eq!(guidance.matches("\"child\": {").count(), 1);
        assert!(!guidance.contains("\"root\": {"));
    }
}
