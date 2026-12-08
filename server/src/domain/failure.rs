#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TechnicalFailureNature {
    Transient,
    TimedOut,
    Cancelled,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechnicalFailure {
    pub nature: TechnicalFailureNature,
    pub message: String,
}
impl std::fmt::Display for TechnicalFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[cfg(test)]
#[path = "failure_test.rs"]
mod failure_tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageFailure {
    pub nature: TechnicalFailureNature,
    pub source: StorageFailureSource,
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageFailureSource {
    Commit(crate::domain::local_event::CommitBatchError),
    Query(crate::domain::local_event::LocalEventQueryError),
    Technical(TechnicalFailure),
    Workflow(Box<crate::domain::workflow::WorkflowError>),
    Repository(crate::domain::git::GitError),
    AgentSession(Box<crate::domain::agent_session::repository::AgentSessionRepositoryError>),
}

impl StorageFailure {
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.context = Some(message.into());
        self
    }

    pub fn version_conflict(&self) -> Option<&str> {
        match &self.source {
            StorageFailureSource::Commit(error) if error.is_version_conflict() => {
                self.context.as_deref().or(Some("store version conflict"))
            }
            StorageFailureSource::Workflow(error) => match error.as_ref() {
                crate::domain::workflow::WorkflowError::Conflict(reason) => Some(reason),
                _ => None,
            },
            _ => None,
        }
    }
}

impl From<TechnicalFailure> for StorageFailure {
    fn from(error: TechnicalFailure) -> Self {
        Self {
            nature: error.nature,
            context: None,
            source: StorageFailureSource::Technical(error),
        }
    }
}

impl std::fmt::Display for StorageFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.context {
            Some(message) => f.write_str(message),
            None => match &self.source {
                StorageFailureSource::Commit(error) => error.fmt(f),
                StorageFailureSource::Query(error) => error.fmt(f),
                StorageFailureSource::Technical(error) => error.fmt(f),
                StorageFailureSource::Workflow(error) => error.fmt(f),
                StorageFailureSource::Repository(error) => error.fmt(f),
                StorageFailureSource::AgentSession(error) => write!(f, "{error:?}"),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusinessFailure {
    VersionConflict,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Business(BusinessFailure),
    Technical(TechnicalFailureNature),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FailureKey {
    pub operation: String,
    pub target: String,
}

impl FailureKey {
    pub fn new(operation: &str, target: &str) -> Self {
        Self {
            operation: operation.into(),
            target: target.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkFailure {
    pub kind: Failure,
    pub message: String,
}

impl WorkFailure {
    pub fn from_error<E: std::fmt::Debug>(error: &E) -> Self
    where
        for<'a> Failure: From<&'a E>,
    {
        Self {
            kind: Failure::from(error),
            message: format!("{error:?}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureRecord {
    pub operation: String,
    pub target: String,
    pub kind: Failure,
    pub message: String,
    pub active: bool,
    pub requires_attention: bool,
    pub count: u64,
    pub last_observed_ms: u64,
}

pub trait FailureRecordRepository: Send + Sync {
    fn record_observed(
        &self,
        key: &FailureKey,
        failure: WorkFailure,
        requires_attention: bool,
    ) -> bool;
    fn record_resolved(&self, key: &FailureKey) -> bool;
    /// 対象に残っている、要対応の失敗の内容。
    fn attention_messages(&self, target: &str) -> Vec<String>;
}

impl From<crate::domain::failure::TechnicalFailure> for WorkFailure {
    fn from(failure: crate::domain::failure::TechnicalFailure) -> Self {
        Self {
            kind: Failure::Technical(failure.nature),
            message: failure.message,
        }
    }
}

impl std::fmt::Display for WorkFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
