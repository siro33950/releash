use crate::domain::workflow::WorkflowError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContractType(String);

impl ContractType {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(WorkflowError::validation("contract type must not be empty"));
        }
        Ok(Self(value))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContractValidationResult {
    Valid {
        artifact: super::WorkflowValue,
        result: Option<String>,
    },
    Invalid(ContractViolation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractViolation {
    pub reason: String,
    pub details: String,
}

impl From<ContractViolation> for crate::domain::workflow::WorkflowError {
    fn from(violation: ContractViolation) -> Self {
        Self::validation(format!(
            "artifact schema validation failed ({}): {}",
            violation.reason, violation.details
        ))
    }
}

#[cfg(test)]
#[path = "contract_test.rs"]
mod contract_tests;
