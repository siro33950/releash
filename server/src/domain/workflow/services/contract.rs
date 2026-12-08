//! Pure Artifact contract helpers backed by workflow `schemas:`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::domain::workflow::services::contract_schema::{self, SchemaViolation};
use crate::domain::workflow::value_objects::{
    ContractValidationResult, ContractViolation, SchemaDef, WorkflowValue,
};

pub fn validate_artifact_value(
    schemas: &BTreeMap<String, SchemaDef>,
    contract: &str,
    value: WorkflowValue,
) -> ContractValidationResult {
    let Some(schema) = schemas.get(contract) else {
        return ContractValidationResult::Invalid(ContractViolation {
            reason: "unknown_schema".to_string(),
            details: format!("Contract schema '{contract}' is not defined."),
        });
    };
    match contract_schema::validate(&value, schema, schemas) {
        Ok(()) => ContractValidationResult::Valid {
            result: infer_result(&value),
            artifact: value,
        },
        Err(violations) => ContractValidationResult::Invalid(ContractViolation {
            reason: "schema_violation".to_string(),
            details: format_schema_violations(&violations),
        }),
    }
}

pub fn render_contract_prompt_guidance(
    schemas: &BTreeMap<String, SchemaDef>,
    contract: &str,
) -> Option<String> {
    let schema = schemas.get(contract)?;
    let schema_json = prompt_schema_value(schema).to_pretty_json_text();
    let additional_fields_guidance = matches!(schema, SchemaDef::Object { .. })
        .then_some("\nFields not listed in `properties` are accepted, but omit fields that downstream nodes do not need.")
        .unwrap_or_default();
    let referenced_schemas = referenced_schema_values(schemas, contract, schema);
    let referenced_schema_guidance = if referenced_schemas.is_empty() {
        String::new()
    } else {
        let referenced_schema_json =
            WorkflowValue::Object(referenced_schemas).to_pretty_json_text();
        format!(
            "\n\nNames used by `array.items` are Contract references. Every transitive Contract needed by `{contract}` is defined below; do not inspect Releash application data or other session logs to resolve them.\n\n\
## Referenced Contract schemas\n\n\
```json\n{referenced_schema_json}\n\
```"
        )
    };

    Some(format!(
        "## Artifact contract\n\n\
The `--json` argument must be a JSON value matching the `{contract}` schema below. The schema itself is not the value to submit.\n\n\
```json\n{schema_json}\n\
```\
{additional_fields_guidance}{referenced_schema_guidance}"
    ))
}

fn referenced_schema_values(
    schemas: &BTreeMap<String, SchemaDef>,
    contract: &str,
    root: &SchemaDef,
) -> BTreeMap<String, WorkflowValue> {
    let mut pending = VecDeque::new();
    collect_array_item_references(root, &mut pending);

    let mut visited = BTreeSet::from([contract.to_string()]);
    let mut referenced = BTreeMap::new();
    while let Some(name) = pending.pop_front() {
        if !visited.insert(name.clone()) {
            continue;
        }
        let Some(schema) = schemas.get(&name) else {
            continue;
        };
        collect_array_item_references(schema, &mut pending);
        referenced.insert(name, prompt_schema_value(schema));
    }
    referenced
}

/// prompt に載せる schema の表現を作る。
///
/// enum を持たない String は `"string"` と書く。
/// Object の `properties` と `required` は空のとき書かない。
fn prompt_schema_value(schema: &SchemaDef) -> WorkflowValue {
    fn text(value: &str) -> WorkflowValue {
        WorkflowValue::String(value.to_string())
    }
    fn typed(schema_type: &str) -> BTreeMap<String, WorkflowValue> {
        BTreeMap::from([("type".to_string(), text(schema_type))])
    }
    match schema {
        SchemaDef::Object {
            properties,
            required,
        } => {
            let mut object = typed("object");
            if !properties.is_empty() {
                object.insert(
                    "properties".to_string(),
                    WorkflowValue::Object(
                        properties
                            .iter()
                            .map(|(field, schema)| (field.clone(), prompt_schema_value(schema)))
                            .collect(),
                    ),
                );
            }
            if !required.is_empty() {
                object.insert(
                    "required".to_string(),
                    WorkflowValue::List(required.iter().map(|field| text(field)).collect()),
                );
            }
            WorkflowValue::Object(object)
        }
        SchemaDef::Array { items } => {
            let mut object = typed("array");
            object.insert("items".to_string(), text(items));
            WorkflowValue::Object(object)
        }
        SchemaDef::String { r#enum: None } => text("string"),
        SchemaDef::String {
            r#enum: Some(values),
        } => {
            let mut object = typed("string");
            object.insert(
                "enum".to_string(),
                WorkflowValue::List(values.iter().map(|value| text(value)).collect()),
            );
            WorkflowValue::Object(object)
        }
        SchemaDef::Boolean => WorkflowValue::Object(typed("boolean")),
        SchemaDef::Integer => WorkflowValue::Object(typed("integer")),
        SchemaDef::Number => WorkflowValue::Object(typed("number")),
    }
}

fn collect_array_item_references(schema: &SchemaDef, pending: &mut VecDeque<String>) {
    match schema {
        SchemaDef::Object { properties, .. } => {
            for property in properties.values() {
                collect_array_item_references(property, pending);
            }
        }
        SchemaDef::Array { items } => pending.push_back(items.clone()),
        SchemaDef::String { .. } | SchemaDef::Boolean | SchemaDef::Integer | SchemaDef::Number => {}
    }
}

pub fn format_schema_violations(violations: &[SchemaViolation]) -> String {
    violations
        .iter()
        .map(|violation| format!("- {}: {}", violation.path, violation.reason))
        .collect::<Vec<_>>()
        .join("\n")
}

fn infer_result(value: &WorkflowValue) -> Option<String> {
    ["result", "verdict", "status"]
        .iter()
        .find_map(|field| value.get(field).and_then(WorkflowValue::as_str))
        .map(ToOwned::to_owned)
}

#[cfg(test)]
#[path = "contract_test.rs"]
mod contract_tests;
