//! workflow の失敗。
//!
//! 業務の結果は変種で表す。技術的な失敗は `Technical` の 1 つにまとめ、中身は失敗を生んだ外側
//! （adaptor/gateway）が作り、応答や失敗の記録に変える外側が読む。domain は git2・tokio・
//! ファイルシステムの失敗の型に依存しない。

#[derive(Debug, Clone, PartialEq, Eq)]
/// workflow の操作を拒否する業務の理由、または技術的な失敗。
pub enum WorkflowError {
    /// 業務の意味を持たない技術的な失敗。domain はこの中身を判断に使わない。
    Technical(WorkflowTechnicalFailure),
    Editor(crate::domain::external_editor::EditorError),
    /// AgentSession が Node の Session の操作を受け付けなかった。中身は操作と Session を示す文言。
    AgentSessionRejected(String),
    /// 保存された記録が、実行木や Artifact として読めない。
    CorruptStoredState(String),
    IncompatibleStoredEvent(String),
    Validation(String),
    /// workflow 定義に Node が 1 つも無い。
    NoNodes,
    /// 定義の検証で検出された診断による失敗。
    Diagnostics(Vec<crate::domain::workflow::value_objects::diagnostic::DiagnosticItem>),
    Conflict(String),
    InvalidState(String),
    NotFound(String),
    UnauthorizedApprovalTarget(String),
    /// 実行木が、Session の再開を受け付けなかった。中身は、受け付けなかった理由である。
    SessionResumeRejected(
        crate::domain::workflow::entities::workflow_execution::SessionResumeRejection,
    ),
    /// 実行木が、Session の再開で置き換えた attempt の起動の失敗を、記録している。
    /// 中身は、実行木が記録した失敗の理由である。
    RestartedAttemptNotStarted(String),
}

/// 技術的な失敗の中身。失敗を生んだ外側が作り、応答や失敗の記録に変える外側が読む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowTechnicalFailure {
    Failure(crate::domain::failure::TechnicalFailure),
    Store(crate::domain::failure::StorageFailure),
}

impl From<crate::domain::failure::TechnicalFailure> for WorkflowError {
    fn from(failure: crate::domain::failure::TechnicalFailure) -> Self {
        Self::Technical(failure.into())
    }
}

impl From<crate::domain::failure::TechnicalFailure> for WorkflowTechnicalFailure {
    fn from(failure: crate::domain::failure::TechnicalFailure) -> Self {
        Self::Failure(failure)
    }
}

impl From<crate::domain::failure::StorageFailure> for WorkflowTechnicalFailure {
    fn from(failure: crate::domain::failure::StorageFailure) -> Self {
        Self::Store(failure)
    }
}

impl WorkflowTechnicalFailure {
    /// 文言 `message` を持つ、種類を分けない技術的な失敗を作る。
    pub fn other(message: impl Into<String>) -> Self {
        Self::Failure(crate::domain::failure::TechnicalFailure {
            nature: crate::domain::failure::TechnicalFailureNature::Other,
            message: message.into(),
        })
    }

    /// 文言の先頭に、失敗した操作を示す `context` を足す。失敗しない。
    ///
    /// 文言は `<context>: <元の文言>` になる。失敗の種類は変えない。
    pub fn with_context(self, context: &str) -> Self {
        match self {
            Self::Failure(mut failure) => {
                failure.message = format!("{context}: {}", failure.message);
                Self::Failure(failure)
            }
            Self::Store(failure) => {
                let message = format!("{context}: {failure}");
                Self::Store(failure.with_message(message))
            }
        }
    }
}

impl std::fmt::Display for WorkflowTechnicalFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failure(failure) => failure.fmt(f),
            Self::Store(failure) => failure.fmt(f),
        }
    }
}

impl std::fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Technical(error) => error.fmt(f),
            Self::Editor(error) => error.fmt(f),
            Self::AgentSessionRejected(message) => f.write_str(message),
            Self::CorruptStoredState(message) => {
                write!(f, "corrupt_stored_state: {message}")
            }
            Self::IncompatibleStoredEvent(message) => {
                write!(f, "incompatible_stored_event: {message}")
            }
            Self::Validation(msg) => write!(f, "validation_error: {msg}"),
            Self::NoNodes => f.write_str("Workflow has no nodes"),
            Self::Diagnostics(items) => {
                let messages = items
                    .iter()
                    .map(|item| format!("{}: {}", item.code, item.message))
                    .collect::<Vec<_>>()
                    .join("; ");
                write!(f, "workflow_diagnostics: {messages}")
            }
            Self::Conflict(msg) => write!(f, "conflict: {msg}"),
            Self::InvalidState(msg) => write!(f, "invalid_state: {msg}"),
            Self::NotFound(msg) => write!(f, "not_found: {msg}"),
            Self::UnauthorizedApprovalTarget(msg) => {
                write!(f, "unauthorized_approval_target: {msg}")
            }
            Self::SessionResumeRejected(rejection) => write!(f, "invalid_state: {rejection}"),
            Self::RestartedAttemptNotStarted(reason) => write!(f, "invalid_state: {reason}"),
        }
    }
}

impl std::error::Error for WorkflowError {}

impl WorkflowError {
    /// 文言 `message` を持つ、種類を分けない技術的な失敗を作る。
    pub fn technical(message: impl Into<String>) -> Self {
        Self::Technical(WorkflowTechnicalFailure::other(message))
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation(message.into())
    }

    pub fn invalid_state(message: impl Into<String>) -> Self {
        Self::InvalidState(message.into())
    }

    /// 集約の版の競合による失敗か。
    ///
    /// 読んだ後にほかの記録が先に進んだので受け付けなかった失敗であり、読み直せば受け付けられることがある。
    pub fn is_version_conflict(&self) -> bool {
        matches!(self, Self::Conflict(_))
    }
}

#[cfg(test)]
#[path = "error_test.rs"]
pub(crate) mod error_tests;
