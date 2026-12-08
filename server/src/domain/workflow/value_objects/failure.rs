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
    /// Node の起動と実行の途中で起きた失敗 `error` を、NodeExecution の失敗の種類に分ける。
    ///
    /// 技術的な失敗と、保存された記録が読めない失敗は `InfrastructureCrash`、それ以外の業務の失敗は
    /// `ValidationFailure` にする。
    pub fn of_runtime_failure(error: &crate::domain::workflow::WorkflowError) -> Self {
        use crate::domain::workflow::WorkflowError;
        match error {
            WorkflowError::Technical(_) | WorkflowError::CorruptStoredState(_) => {
                Self::InfrastructureCrash
            }
            _ => Self::ValidationFailure,
        }
    }

    /// Node の起動と実行の途中で起きた失敗 `error` を、Node の失敗の事実に記録する理由の文にする。
    ///
    /// 文は `workflow runtime activation failed: <失敗の表示>` である。
    pub fn runtime_failure_reason(error: &crate::domain::workflow::WorkflowError) -> String {
        format!("workflow runtime activation failed: {error}")
    }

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
