use std::collections::{BTreeMap, BTreeSet};

use crate::domain::workflow::{FieldPath, SchemaDef, WorkflowValue};

pub const COMMAND_RESERVED_FIELDS: &[&str] = &["ok", "exit_code", "stdout", "stderr", "duration"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaViolation {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutingFieldKind {
    Boolean,
    Enum,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutingFieldError {
    NotRequired { field: String },
    NotBooleanOrEnum { field: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldPathResolutionErrorKind {
    NonObject,
    MissingProperty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldPathResolutionError {
    pub position: usize,
    pub segment: String,
    pub kind: FieldPathResolutionErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedFieldPath<'a> {
    pub schema: &'a SchemaDef,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandReferenceSchemaError {
    ArtifactNotObject,
}

pub fn resolve_field_path<'a>(
    schema: &'a SchemaDef,
    field_path: &FieldPath,
) -> Result<ResolvedFieldPath<'a>, FieldPathResolutionError> {
    let mut current = schema;
    let mut terminal_required = false;
    for (position, segment) in field_path.segments().iter().enumerate() {
        let SchemaDef::Object {
            properties,
            required,
        } = current
        else {
            return Err(FieldPathResolutionError {
                position,
                segment: segment.clone(),
                kind: FieldPathResolutionErrorKind::NonObject,
            });
        };
        let Some(next) = properties.get(segment) else {
            return Err(FieldPathResolutionError {
                position,
                segment: segment.clone(),
                kind: FieldPathResolutionErrorKind::MissingProperty,
            });
        };
        terminal_required = required.contains(segment);
        current = next;
    }
    Ok(ResolvedFieldPath {
        schema: current,
        required: terminal_required,
    })
}

pub fn command_reference_schema(
    artifact_schema: Option<&SchemaDef>,
) -> Result<SchemaDef, CommandReferenceSchemaError> {
    let (mut properties, mut required) = match artifact_schema {
        Some(SchemaDef::Object {
            properties,
            required,
        }) => (properties.clone(), required.clone()),
        Some(_) => return Err(CommandReferenceSchemaError::ArtifactNotObject),
        None => (BTreeMap::new(), BTreeSet::new()),
    };
    properties.extend([
        ("ok".to_string(), SchemaDef::Boolean),
        ("exit_code".to_string(), SchemaDef::Integer),
        ("stdout".to_string(), SchemaDef::String { r#enum: None }),
        ("stderr".to_string(), SchemaDef::String { r#enum: None }),
        ("duration".to_string(), SchemaDef::Integer),
    ]);
    required.extend(
        COMMAND_RESERVED_FIELDS
            .iter()
            .map(|field| (*field).to_string()),
    );
    Ok(SchemaDef::Object {
        properties,
        required,
    })
}

pub fn validate(
    value: &WorkflowValue,
    schema: &SchemaDef,
    schemas: &BTreeMap<String, SchemaDef>,
) -> Result<(), Vec<SchemaViolation>> {
    let mut violations = Vec::new();
    validate_at(value, schema, schemas, "$", &mut violations);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

pub fn routing_field_kind(
    schema: &SchemaDef,
    required: bool,
    field: &str,
) -> Result<RoutingFieldKind, RoutingFieldError> {
    if !required {
        return Err(RoutingFieldError::NotRequired {
            field: field.to_string(),
        });
    }
    match schema {
        SchemaDef::Boolean => Ok(RoutingFieldKind::Boolean),
        SchemaDef::String {
            r#enum: Some(values),
        } if !values.is_empty() => Ok(RoutingFieldKind::Enum),
        _ => Err(RoutingFieldError::NotBooleanOrEnum {
            field: field.to_string(),
        }),
    }
}

pub fn schema_declares_command_reserved_field(schema: &SchemaDef) -> Option<String> {
    let SchemaDef::Object { properties, .. } = schema else {
        return None;
    };
    COMMAND_RESERVED_FIELDS
        .iter()
        .find(|field| properties.contains_key(**field))
        .map(|field| (*field).to_string())
}

pub fn is_safe_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn validate_at(
    value: &WorkflowValue,
    schema: &SchemaDef,
    schemas: &BTreeMap<String, SchemaDef>,
    path: &str,
    violations: &mut Vec<SchemaViolation>,
) {
    match schema {
        SchemaDef::Object {
            properties,
            required,
        } => {
            let Some(object) = value.as_object() else {
                push(violations, path, "expected object");
                return;
            };
            for field in required {
                if !object.contains_key(field) {
                    push(
                        violations,
                        &format!("{path}.{field}"),
                        "required field missing",
                    );
                }
            }
            for (field, property_schema) in properties {
                if let Some(child) = object.get(field) {
                    validate_at(
                        child,
                        property_schema,
                        schemas,
                        &format!("{path}.{field}"),
                        violations,
                    );
                }
            }
        }
        SchemaDef::Array { items } => {
            let Some(array) = value.as_list() else {
                push(violations, path, "expected array");
                return;
            };
            let Some(item_schema) = schemas.get(items) else {
                push(
                    violations,
                    path,
                    format!("array item schema '{items}' is not defined"),
                );
                return;
            };
            for (idx, item) in array.iter().enumerate() {
                validate_at(
                    item,
                    item_schema,
                    schemas,
                    &format!("{path}[{idx}]"),
                    violations,
                );
            }
        }
        SchemaDef::String { r#enum } => {
            let Some(text) = value.as_str() else {
                push(violations, path, "expected string");
                return;
            };
            if let Some(values) = r#enum {
                if !values.iter().any(|value| value == text) {
                    push(
                        violations,
                        path,
                        format!("expected one of [{}]", values.join(", ")),
                    );
                }
            }
        }
        SchemaDef::Boolean => {
            if value.as_bool().is_none() {
                push(violations, path, "expected boolean");
            }
        }
        SchemaDef::Integer => {
            if !value.is_integer() {
                push(violations, path, "expected integer");
            }
        }
        SchemaDef::Number => {
            if !value.is_number() {
                push(violations, path, "expected number");
            }
        }
    }
}

fn push(violations: &mut Vec<SchemaViolation>, path: &str, reason: impl Into<String>) {
    violations.push(SchemaViolation {
        path: path.to_string(),
        reason: reason.into(),
    });
}

#[cfg(test)]
#[path = "contract_schema_test.rs"]
mod contract_schema_tests;
