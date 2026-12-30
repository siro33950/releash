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
    /// 記録先は、その AgentSession を接続した最後の事実（`NodeFact::connecting_session_id`）の
    /// NodeExecution である。接続の事実を書くのは、実行木と、この repository の保存である。
    /// 実行木は、受け付けた接続だけを記録し、受け付けた接続は、その NodeExecution を、AgentSession を
    /// いま使っている NodeExecution にする（`SessionConnections`）。保存は、provider の会話の関連付けと
    /// 最初の指示の受け付けを、読んだときの `AgentSession::tree_location` に記録する。
    /// だから、読んでから保存するまでの間に実行木が会話を引き継がない限り、最後の接続の事実の
    /// NodeExecution は `SessionConnections::current_node` と同じである。実装は、最後の接続の事実
    /// 1 件から記録先を決める。接続の履歴を再生しない。
    /// 読んでから保存するまでの間に引き継ぎが起きると、保存の事実は前の NodeExecution に残る。
    /// このとき、次の接続の事実が記録されるまで、記録先は前の NodeExecution になる。
    /// 読む事実は、その NodeExecution の、活動の観測、Stop の受領、会話の再開の、それぞれ最後の 1 件だけである
    /// （`SessionActivityRecording::restore`）。AgentSession が無ければ None を返す。
    async fn find_for_activity(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionActivityRecording>, AgentSessionRepositoryError>;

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

    /// 受け付けた活動の観測 `observation` を、それが持つ記録先に記録し、記録した後の、活動を
    /// 記録する先を返す。
    ///
    /// 返す値の AgentSession、記録先、workspace は、`observation` が持つものである。返す値の活動は、
    /// 記録した観測の事実から復元する（`SessionActivityRecording::restore`）。
    /// 記録に失敗したら、その失敗を返す。
    async fn save_activity(
        &self,
        observation: AcceptedActivityObservation,
        caller_request_id: &str,
    ) -> Result<SessionActivityRecording, AgentSessionRepositoryError>;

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
