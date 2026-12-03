use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeExecutionFailureKind {
    StartupTimeout,
    StaleRuntimeTimeout,
    ModelRefusal,
    StructuredOutputMismatch,
    ValidationFailure,
    InfrastructureCrash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureDisposition {
    Retryable,
    Partial,
    Terminal,
}

impl NodeExecutionFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StartupTimeout => "startup_timeout",
            Self::StaleRuntimeTimeout => "stale_runtime_timeout",
            Self::ModelRefusal => "model_refusal",
            Self::StructuredOutputMismatch => "structured_output_mismatch",
            Self::ValidationFailure => "validation_failure",
            Self::InfrastructureCrash => "infrastructure_crash",
        }
    }
}

impl FailureDisposition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retryable => "retryable",
            Self::Partial => "partial",
            Self::Terminal => "terminal",
        }
    }
}

impl fmt::Display for NodeExecutionFailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Display for FailureDisposition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
#[path = "failure_test.rs"]
mod failure_tests;
