use crate::domain::agent_session::aggregates::{AgentSession, AgentSessionRemovalAuthorization};
use crate::domain::agent_session::{AcceptedActivityObservation, SessionActivityRecording};
use crate::domain::provider_lifecycle::ScopedProviderLifecycleEvent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionRepositoryError {
    Store(crate::domain::failure::StorageFailure),
    Conflict,
    ProviderSessionAlreadyOwned { agent_session_id: String },
    InvalidRequest,
    Corrupt,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionedAgentSession {
    session: AgentSession,
    revision: u64,
}

impl VersionedAgentSession {
    pub fn restored(session: AgentSession, revision: u64) -> Self {
        Self { session, revision }
    }

    pub fn session(&self) -> &AgentSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut AgentSession {
        &mut self.session
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn into_session(self) -> AgentSession {
        self.session
    }
}

/// AgentSession の保存と取得。
///
/// AgentSession の事実を記録する先は、保存する AgentSession が持つ場所（`AgentSession::tree_location`）の
/// 実行木と NodeExecution である。その NodeExecution は、実行木が受け付けた接続から決まった、
/// AgentSession をいま使っている NodeExecution である（`SessionConnections::current_node`）。
/// 取得も保存も、この 1 つの値を使う。実装は、記録された行から記録先を選び直さない。
/// `save` と `save_provider_session_title` のどちらも同じである。
///
/// 活動の観測（`find_for_activity`、`save_activity`）だけは、AgentSession の全体を読み込まない。
/// 活動の観測は provider の通知のたびに届くので、読む事実の数を、AgentSession を接続した
/// NodeExecution の数に比例させないためである。
#[async_trait::async_trait]
pub trait AgentSessionRepository: Send + Sync {
    async fn create(
        &self,
        session: AgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError>;

    async fn create_with_lifecycle_events(
        &self,
        session: AgentSession,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError>;

    async fn find(
        &self,
        session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionRepositoryError>;

    /// 活動の観測を受け付けるために、AgentSession `session_id` の一部を読む。
    ///
    /// 記録先は、AgentSession をいま使っている NodeExecution（`SessionConnections::current_node`）である。
    /// `AgentSession::tree_location` と同じ値である。実装は、接続の事実が増えない間、導いた記録先を
    /// 使い続けてよい。活動の観測のたびに、接続の履歴を再生しない。
    /// 読む事実は、その NodeExecution の、活動の観測、Stop の受領、会話の再開の、それぞれ最後の 1 件だけである
    /// （`SessionActivityRecording::restore`）。AgentSession が無ければ None を返す。
    async fn find_for_activity(
        &self,
        _session_id: &str,
    ) -> Result<Option<SessionActivityRecording>, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn list_open_for_provider_session_title(
        &self,
    ) -> Result<Vec<VersionedAgentSession>, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn save(
        &self,
        session: VersionedAgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError>;

    /// 受け付けた活動の観測 `observation` を、それが持つ記録先に記録する。
    async fn save_activity(
        &self,
        _observation: AcceptedActivityObservation,
        _caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn save_provider_session_title(
        &self,
        _session: VersionedAgentSession,
        _caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        Err(AgentSessionRepositoryError::InvalidRequest)
    }

    async fn remove(
        &self,
        session: VersionedAgentSession,
        authorization: AgentSessionRemovalAuthorization,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError>;
}
