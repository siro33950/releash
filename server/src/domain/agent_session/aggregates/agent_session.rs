use std::collections::BTreeSet;

use crate::domain::git::normalize_repo_path;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::terminal_surface::TerminalSurfaceOwner;
use crate::domain::workflow::ExecutionTreeLaunch;
use crate::domain::workspace_tree::WorkspaceIdentity;

use super::super::{
    AgentSessionDisplayName, AgentSessionDisplayNameError, InitialSessionLaunch,
    ProviderLaunchOptions, ProviderSessionLaunch,
};

/// AgentSession の lifecycle。
///
/// 遷移は、この型の操作だけが決める。AgentSession の操作も、事実からの導出
/// （`SessionFactsView::lifecycle`）も、同じ操作で進める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentSessionLifecycle {
    #[default]
    Open,
    Paused,
    Archived,
}

impl AgentSessionLifecycle {
    /// プロセスが終了した後の値。`Open` を `Paused` にする。ほかは変わらない。
    pub fn process_exited(self) -> Self {
        match self {
            Self::Open => Self::Paused,
            _ => self,
        }
    }

    /// 同じ会話でプロセスを起こした後の値。`Paused` を `Open` にする。ほかは変わらない。
    pub fn resumed(self) -> Self {
        match self {
            Self::Paused => Self::Open,
            _ => self,
        }
    }

    /// アーカイブした後の値。どの値も `Archived` にする。
    pub fn archived(self) -> Self {
        Self::Archived
    }

    /// アーカイブから復元した後の値。`Archived` を `Paused` にする。復元はプロセスを起こさないからである。
    /// ほかは変わらない。
    pub fn restored(self) -> Self {
        match self {
            Self::Archived => Self::Paused,
            _ => self,
        }
    }

    /// 事実 `fact` を受けた後の値を決める。
    ///
    /// プロセスの終了（`ProcessExited`）は [`Self::process_exited`]、会話の再開（`ResumeRequested`）は
    /// [`Self::resumed`]、アーカイブ（`ArchiveRequested`）は [`Self::archived`]、復元（`RestoreRequested`）は
    /// [`Self::restored`] で進める。ほかの事実では変わらない。接続（`SessionAttached`）と引き継ぎ
    /// （`SessionInherited`）でも変わらない。どちらも、プロセスが起きたことを表さないからである。
    pub fn after_fact(self, fact: &crate::domain::workflow::NodeFact) -> Self {
        use crate::domain::workflow::NodeFact;
        match fact {
            NodeFact::ProcessExited(_) => self.process_exited(),
            NodeFact::ResumeRequested => self.resumed(),
            NodeFact::ArchiveRequested(_) => self.archived(),
            NodeFact::RestoreRequested => self.restored(),
            _ => self,
        }
    }

    /// provider のタイトルの観測を反映するか。`Open` のときだけ true を返す。
    pub fn accepts_provider_session_title(self) -> bool {
        self == Self::Open
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionLifecycleEvent {
    Created {
        id: String,
        workspace: WorkspaceIdentity,
        worktree_path: String,
        provider: ProviderKind,
        tree_location: AgentSessionTreeLocation,
    },
    ProviderSessionAssociated {
        provider_session_id: String,
        transcript_ref: Option<String>,
    },
    ProcessExited {
        last_exit_abnormal: bool,
    },
    Resumed,
    SessionNodeRenamed {
        name: AgentSessionDisplayName,
    },
    ProviderSessionTitleObserved {
        title: AgentSessionDisplayName,
    },
    InitialInstructionAdmitted,
    ContinuationAdmitted {
        request_id: String,
    },
}

/// AgentSession が属する実行木と、AgentSession をいま使っている NodeExecution。
///
/// いま使っている NodeExecution は、実行木だけが決める（`ExecutionTree::session_current_node`）。
/// AgentSession は、実行木が決めた値を持つだけで、自分では変えない。この値は別に保存せず、
/// AgentSession を読み込むたびに、実行木の事実から導く。名指しされた NodeExecution との照合
/// （`workflow_process_action`、`admit_continuation`、`authorize_execution_tree_node_stop`）は、
/// 実行木が決めた値との照合であり、いま使っている NodeExecution を決め直すものではない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionTreeLocation {
    tree_id: String,
    node_execution_id: String,
    launched_as: ExecutionTreeLaunch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionTreeLocationError {
    EmptyTreeId,
    EmptyNodeExecutionId,
    SessionTreeRootIdentityMismatch,
}

impl AgentSessionTreeLocation {
    pub fn session_tree_root(
        agent_session_id: impl Into<String>,
    ) -> Result<Self, AgentSessionTreeLocationError> {
        let agent_session_id = agent_session_id.into();
        let agent_session_id = agent_session_id.trim();
        if agent_session_id.is_empty() {
            return Err(AgentSessionTreeLocationError::EmptyTreeId);
        }
        Ok(Self {
            tree_id: agent_session_id.to_string(),
            node_execution_id: agent_session_id.to_string(),
            launched_as: ExecutionTreeLaunch::Session,
        })
    }

    pub(crate) fn for_agent_session(
        tree_id: impl Into<String>,
        node_execution_id: impl Into<String>,
        launched_as: ExecutionTreeLaunch,
        agent_session_id: &str,
    ) -> Result<Self, AgentSessionTreeLocationError> {
        let tree_id = tree_id.into();
        let node_execution_id = node_execution_id.into();
        Self::validate_session_root_identity(
            &tree_id,
            &node_execution_id,
            launched_as,
            agent_session_id,
        )?;
        Self::new(tree_id, node_execution_id, launched_as)
    }

    pub fn workflow_node(
        tree_id: impl Into<String>,
        node_execution_id: impl Into<String>,
    ) -> Result<Self, AgentSessionTreeLocationError> {
        Self::new(tree_id, node_execution_id, ExecutionTreeLaunch::Workflow)
    }

    fn new(
        tree_id: impl Into<String>,
        node_execution_id: impl Into<String>,
        launched_as: ExecutionTreeLaunch,
    ) -> Result<Self, AgentSessionTreeLocationError> {
        let tree_id = tree_id.into();
        let tree_id = tree_id.trim();
        if tree_id.is_empty() {
            return Err(AgentSessionTreeLocationError::EmptyTreeId);
        }
        let node_execution_id = node_execution_id.into();
        let node_execution_id = node_execution_id.trim();
        if node_execution_id.is_empty() {
            return Err(AgentSessionTreeLocationError::EmptyNodeExecutionId);
        }
        Ok(Self {
            tree_id: tree_id.to_string(),
            node_execution_id: node_execution_id.to_string(),
            launched_as,
        })
    }

    fn validate_agent_session_identity(
        &self,
        agent_session_id: &str,
    ) -> Result<(), AgentSessionTreeLocationError> {
        Self::validate_session_root_identity(
            &self.tree_id,
            &self.node_execution_id,
            self.launched_as,
            agent_session_id,
        )
    }

    fn validate_session_root_identity(
        tree_id: &str,
        node_execution_id: &str,
        launched_as: ExecutionTreeLaunch,
        agent_session_id: &str,
    ) -> Result<(), AgentSessionTreeLocationError> {
        if launched_as == ExecutionTreeLaunch::Session
            && (tree_id != agent_session_id || node_execution_id != agent_session_id)
        {
            return Err(AgentSessionTreeLocationError::SessionTreeRootIdentityMismatch);
        }
        Ok(())
    }

    pub(crate) fn tree_id(&self) -> &str {
        &self.tree_id
    }

    pub(crate) fn node_execution_id(&self) -> &str {
        &self.node_execution_id
    }

    pub(crate) fn launched_as(&self) -> ExecutionTreeLaunch {
        self.launched_as
    }

    /// AgentSession が属する WorkflowExecution の ID。AgentSession が、その ID を自分のプロセスに伝えるかを決める。
    ///
    /// workflow として始めた実行木に属する AgentSession では、その実行木の ID を返す。
    /// Session として始めた実行木の root である単独の AgentSession は、WorkflowExecution に属さないので、
    /// None を返す。失敗しない。
    pub(crate) fn workflow_execution_id(&self) -> Option<&str> {
        (self.launched_as == ExecutionTreeLaunch::Workflow).then_some(self.tree_id())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionCreationError {
    Identity,
    Workspace,
    Worktree,
    SessionTreeRootIdentityMismatch,
    /// 単独の AgentSession に、Session の定義の model か権限を渡した。
    StandaloneLaunchOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionMutationOutcome {
    Applied,
    AlreadyApplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionRecoveryResult {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionInitialInstructionOutcome {
    Admitted,
    AlreadyAdmitted,
}

/// 続きの指示を、AgentSession に配送するか（`AgentSession::continuation_delivery`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContinuationDelivery {
    /// まだ受理していない。プロセスを起こして、受理し、書き込む。
    Required,
    /// すでに受理している。もう一度は書き込まない。そのためにプロセスを起こすことも要らない。
    AlreadyAdmitted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionInitialInstructionError {
    NotWorkflowOwned,
    /// lifecycle が `Open` でない。
    NotOpen,
    /// 指示の本文が空か、空白だけである。
    EmptyInstruction,
    /// 続きの指示の対象の NodeExecution が、AgentSession をいま使っている NodeExecution でない。
    NodeExecutionMismatch,
}

/// 事実から導いた項目が、AgentSession として成り立たない理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionRestoreError {
    Creation(AgentSessionCreationError),
    ProviderSession(AgentSessionAssociationError),
    DisplayName(AgentSessionDisplayNameError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionAssociationError {
    EmptyProviderSessionId,
    EmptyTranscriptReference,
    ProviderSessionMismatch,
    TranscriptMismatch,
}

/// AgentSession のプロセスが、会話が始まる前の異常終了で止まったという判定。
///
/// 会話が始まる前の異常終了は、provider の会話が記録されていない AgentSession のプロセスが、
/// 0 以外の終了コードで終わることである。判定するのは `AgentSession::observe_provider_process_exit`
/// だけであり、この値を作れるのも、そこだけである。
/// 実行木は、この値を受け取ったときだけ、その Session の NodeExecution を、会話が始まる前の異常終了を
/// 理由に新しい attempt に置き換える（`AttemptRestartGrounds::AbnormalExitBeforeConversation`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbnormalExitBeforeConversation {
    agent_session_id: String,
}

impl AbnormalExitBeforeConversation {
    /// 判定を下した AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionProcessExitOutcome {
    Paused,
    /// `Paused` にした。その終了は、会話が始まる前の異常終了である。値は、その判定である。
    AbnormallyExitedBeforeConversation(AbnormalExitBeforeConversation),
    AlreadyPaused,
    AlreadyArchived,
    GcRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionRecoveryError {
    WorkflowOwned,
    NotArchived,
    /// Archive された AgentSession は再開できない。
    Archived,
    ProviderSessionUnknown,
    /// AgentSession の作業場所が無い。プロセスを起こせない。
    WorktreeMissing,
}

/// AgentSession が認可した、同じ会話でプロセスを起こす再開。
///
/// 認可した AgentSession の ID と、会話を再開する起動の内容を持つ。作れるのは
/// `AgentSession::resume_launch` だけで、新しい会話で始める起動の内容は持てない。
/// プロセスを起こした結果は、この値と一緒に、認可した AgentSession へ返す（`AgentSession::complete_resume`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizedResume {
    agent_session_id: String,
    launch: ProviderSessionLaunch,
}

impl AuthorizedResume {
    /// この再開を認可した AgentSession の ID。プロセスを起こす側は、起動先をこの ID から引く。
    pub(crate) fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }

    /// 会話を再開する起動の内容。
    pub(crate) fn launch(&self) -> &ProviderSessionLaunch {
        &self.launch
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentSessionExecutionTreeNodeStopError {
    NodeExecutionMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionRemovalAuthorization {
    ExplicitDelete,
    GarbageCollection,
    WorkflowLaunchRollback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagedPtyPresence {
    ConfirmedAbsent,
    Live,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionAvailability {
    Open,
    Paused,
    Indeterminate,
    Archived,
}

/// AgentSession のプロセスを使うためにすること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentSessionProcessAction {
    /// プロセスが居る。そのまま使う。
    Attach,
    /// プロセスが居ない。プロセスを起こす。
    Resume,
}

/// AgentSession のプロセスを使えない理由。
///
/// プロセスが居るかを観測した値から、プロセスを使えるか、使えないならなぜかを分類した結果である。
/// 分類は [`AgentSession::process_state`] だけが決める。
/// 同じ会話でプロセスを起こすことを受け付けない理由は、[`AgentSessionRecoveryError`] が表す
/// （[`AgentSession::authorize_resume`]）。Archive されているかは、どちらも lifecycle から読む。分岐点から、
/// 分類と再開の認可の両方が lifecycle を確かめる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionProcessUnavailable {
    /// Archive されている。
    Archived,
    /// プロセスが居るかどうかを確かめられない。
    PresenceIndeterminate,
    /// 会話を持たない単独の AgentSession で、プロセスが居ない。
    NoConversation,
}

/// workflow のために AgentSession のプロセスを用意できない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionProcessRejection {
    /// 名指しされた NodeExecution が、AgentSession をいま使っている NodeExecution でない。
    NodeExecutionMismatch,
    /// プロセスを使えない。理由は [`AgentSession::process_state`] が決めた値である。
    Unavailable(AgentSessionProcessUnavailable),
}

/// Session が新しい指示を受け付けられない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentSessionInstructionError {
    NotOpen,
}

/// 利用者が Terminal を開いた AgentSession にすること。
///
/// プロセスを使えないときの値は、使えない理由（[`AgentSessionProcessUnavailable`]）ではなく、
/// そのときにすることを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentSessionOpenAction {
    /// プロセスを使う。
    Process(AgentSessionProcessAction),
    /// 何もしない。Archive されたままにする。
    RemainArchived,
    /// 何もしない。プロセスが居るかどうかを確かめられるまで待つ。
    Indeterminate,
    /// この AgentSession を取り除く。
    GarbageCollect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSessionOperations {
    pub can_archive: bool,
    pub can_restore: bool,
    pub can_delete: bool,
}

pub(crate) fn derive_agent_session_operations(
    launched_as: ExecutionTreeLaunch,
    archived: bool,
) -> AgentSessionOperations {
    let user_owned = launched_as == ExecutionTreeLaunch::Session;
    AgentSessionOperations {
        can_archive: user_owned && !archived,
        can_restore: user_owned && archived,
        can_delete: user_owned && archived,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSessionRemovalError {
    NotWorkflowOwned,
    WorkflowOwned,
    NotArchived,
    NotOpen,
    ProviderSessionKnown,
    PtyNotConfirmedAbsent,
    /// 名指しされた NodeExecution が、AgentSession を用意したときの NodeExecution でない。
    NodeExecutionMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSession {
    id: String,
    workspace: WorkspaceIdentity,
    worktree_path: String,
    provider: ProviderKind,
    tree_location: AgentSessionTreeLocation,
    lifecycle: AgentSessionLifecycle,
    manual_name: Option<AgentSessionDisplayName>,
    provider_session_title: Option<AgentSessionDisplayName>,
    provider_session_id: Option<String>,
    transcript_ref: Option<String>,
    initial_instruction_admitted: bool,
    admitted_continuations: BTreeSet<String>,
    last_exit_code: Option<i32>,
    /// provider を起動するときの model と権限。Session の定義の値で、作るときに受け取る。
    /// 最初の起動も、会話の再開も、この値で起動する。単独の AgentSession では、どちらも持たない。
    launch_options: ProviderLaunchOptions,
    uncommitted_events: Vec<AgentSessionLifecycleEvent>,
}

impl AgentSession {
    /// AgentSession を作る。
    ///
    /// `launch_options` は、Session の定義が持つ model と権限である。単独の AgentSession
    /// （`tree_location` が、Session として始めた実行木の root）は Session の定義を持たない。
    /// 単独の AgentSession に model か権限を渡すと、`AgentSessionCreationError::StandaloneLaunchOptions` で失敗する。
    pub fn create(
        id: impl Into<String>,
        workspace: WorkspaceIdentity,
        worktree_path: impl Into<String>,
        provider: ProviderKind,
        launch_options: ProviderLaunchOptions,
        tree_location: AgentSessionTreeLocation,
    ) -> Result<Self, AgentSessionCreationError> {
        let id = id.into();
        if id.trim().is_empty() || id.contains('\0') {
            return Err(AgentSessionCreationError::Identity);
        }
        tree_location
            .validate_agent_session_identity(&id)
            .map_err(|_| AgentSessionCreationError::SessionTreeRootIdentityMismatch)?;
        if tree_location.launched_as() == ExecutionTreeLaunch::Session
            && launch_options != ProviderLaunchOptions::default()
        {
            return Err(AgentSessionCreationError::StandaloneLaunchOptions);
        }
        if workspace.as_str().trim().is_empty() || workspace.as_str().contains('\0') {
            return Err(AgentSessionCreationError::Workspace);
        }
        let worktree_path = worktree_path.into();
        if worktree_path.trim().is_empty() {
            return Err(AgentSessionCreationError::Worktree);
        }
        let worktree_path = normalize_repo_path(&worktree_path);
        let created = AgentSessionLifecycleEvent::Created {
            id: id.clone(),
            workspace: workspace.clone(),
            worktree_path: worktree_path.clone(),
            provider,
            tree_location: tree_location.clone(),
        };
        Ok(Self {
            id,
            workspace,
            worktree_path,
            provider,
            tree_location,
            lifecycle: AgentSessionLifecycle::Open,
            manual_name: None,
            provider_session_title: None,
            provider_session_id: None,
            transcript_ref: None,
            initial_instruction_admitted: false,
            admitted_continuations: BTreeSet::new(),
            last_exit_code: None,
            launch_options,
            uncommitted_events: vec![created],
        })
    }

    /// 最初の起動の内容。新しい会話で始める起動の内容 `launch` に、この AgentSession の model と権限を
    /// 持たせて返す。起動の内容に model と権限を持たせられるのは、AgentSession だけである。
    /// 受け取る型は会話の ID を持たないので、ほかの AgentSession が再開のために作った起動の内容は渡せない。
    pub(crate) fn initial_launch(&self, launch: InitialSessionLaunch) -> ProviderSessionLaunch {
        ProviderSessionLaunch::initial(launch).with_options(self.launch_options.clone())
    }

    /// 同じ会話でプロセスを起こす起動の内容。記録された provider の会話の ID と、この AgentSession の
    /// model と権限を持つ。会話を再開する起動の内容を作れるのは、この操作だけである。
    ///
    /// `worktree_exists` は、作業場所（[`Self::worktree_path`]）が在るかを観測した値である。最初に、
    /// 同じ会話でプロセスを起こせるかを [`Self::authorize_resume`] で確かめ、起こせないときは、その失敗を返す。
    /// 利用者が Terminal を開いたときも、workflow が入力を渡すときも、provider の履歴から選んだ会話で
    /// 始めるときも、ここを通る。確かめずに再開の起動の内容を作る入口は無い。
    pub(crate) fn resume_launch(
        &self,
        worktree_exists: bool,
    ) -> Result<AuthorizedResume, AgentSessionRecoveryError> {
        self.authorize_resume(worktree_exists)?;
        let launch = ProviderSessionLaunch::resume(self.provider_session_id_for_recovery()?)
            .map(|launch| launch.with_options(self.launch_options.clone()))
            .map_err(|_| AgentSessionRecoveryError::ProviderSessionUnknown)?;
        Ok(AuthorizedResume {
            agent_session_id: self.id.clone(),
            launch,
        })
    }

    /// 事実から導いた項目 `fields`（`session_fields_from_facts`）から、AgentSession を復元する。
    ///
    /// Session の ID、接続先、lifecycle、活動、会話の関連付け、受理済みの指示、表示名を、どれも `fields` から読む。
    /// `fields` は、同じ事実から導いた値を 1 つに閉じているので、別の Session の ID や状態を組み合わせて
    /// 復元することはできない。復元した AgentSession は、記録していない事実を持たない。
    /// 事実から導いた状態を AgentSession に書き込む入口は、ここだけである。
    /// 項目が AgentSession として成り立たないときは、その理由で失敗する。
    pub(crate) fn restore(
        fields: crate::domain::agent_session::services::DerivedAgentSessionFields,
    ) -> Result<Self, AgentSessionRestoreError> {
        let crate::domain::agent_session::services::DerivedAgentSessionFields {
            session_id,
            tree_location,
            provider,
            launch_options,
            workspace_identity,
            worktree_path,
            session_facts,
        } = fields;
        let lifecycle = session_facts.lifecycle();
        let display_name = |name: Option<&str>| {
            name.map(AgentSessionDisplayName::new)
                .transpose()
                .map_err(AgentSessionRestoreError::DisplayName)
        };
        let manual_name = display_name(session_facts.manual_name())?;
        let provider_session_title = display_name(session_facts.provider_session_title())?;
        let mut session = Self::create(
            session_id,
            WorkspaceIdentity::new(&workspace_identity),
            worktree_path,
            provider,
            launch_options,
            tree_location,
        )
        .map_err(AgentSessionRestoreError::Creation)?;
        if let Some(provider_session_id) = session_facts.provider_session_id() {
            session
                .associate_provider_session(
                    provider_session_id.to_owned(),
                    session_facts.transcript_ref(),
                )
                .map_err(AgentSessionRestoreError::ProviderSession)?;
        }
        if session_facts.initial_instruction_admitted() {
            let _ = session.admit_initial_instruction();
        }
        session.uncommitted_events.clear();
        session.admitted_continuations = session_facts
            .admitted_continuations()
            .iter()
            .cloned()
            .collect();
        session.lifecycle = lifecycle;
        session.last_exit_code = None;
        session.manual_name = manual_name;
        session.provider_session_title = provider_session_title;
        Ok(session)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn workspace(&self) -> &WorkspaceIdentity {
        &self.workspace
    }

    pub fn worktree_path(&self) -> &str {
        &self.worktree_path
    }

    pub fn provider(&self) -> ProviderKind {
        self.provider
    }

    pub fn tree_location(&self) -> &AgentSessionTreeLocation {
        &self.tree_location
    }

    pub fn lifecycle(&self) -> AgentSessionLifecycle {
        self.lifecycle
    }

    pub fn rename(
        &mut self,
        name: impl Into<String>,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionDisplayNameError> {
        let name = AgentSessionDisplayName::new(name)?;
        if self.manual_name.as_ref() == Some(&name) {
            return Ok(AgentSessionMutationOutcome::AlreadyApplied);
        }
        self.manual_name = Some(name.clone());
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::SessionNodeRenamed { name });
        Ok(AgentSessionMutationOutcome::Applied)
    }

    /// provider のタイトルの観測を反映する。
    ///
    /// lifecycle が観測を受け付けないとき（[`AgentSessionLifecycle::accepts_provider_session_title`]）は、
    /// 何も変えず、何も記録せずに `AlreadyApplied` を返す。事実からの導出も、同じ判断で観測を採否する。
    pub fn observe_provider_session_title(
        &mut self,
        title: impl Into<String>,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionDisplayNameError> {
        let title = AgentSessionDisplayName::new(title)?;
        if !self.lifecycle.accepts_provider_session_title()
            || self.provider_session_title.as_ref() == Some(&title)
        {
            return Ok(AgentSessionMutationOutcome::AlreadyApplied);
        }
        self.provider_session_title = Some(title.clone());
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::ProviderSessionTitleObserved { title });
        Ok(AgentSessionMutationOutcome::Applied)
    }

    pub fn manual_name(&self) -> Option<&str> {
        self.manual_name
            .as_ref()
            .map(AgentSessionDisplayName::as_str)
    }

    pub fn provider_session_title(&self) -> Option<&str> {
        self.provider_session_title
            .as_ref()
            .map(AgentSessionDisplayName::as_str)
    }

    pub fn operations(&self) -> AgentSessionOperations {
        derive_agent_session_operations(
            self.tree_location.launched_as,
            self.lifecycle == AgentSessionLifecycle::Archived,
        )
    }

    pub fn uncommitted_events(&self) -> &[AgentSessionLifecycleEvent] {
        &self.uncommitted_events
    }

    pub fn take_uncommitted_events(&mut self) -> Vec<AgentSessionLifecycleEvent> {
        std::mem::take(&mut self.uncommitted_events)
    }

    pub(crate) fn terminal_surface_owner(&self) -> TerminalSurfaceOwner {
        TerminalSurfaceOwner::session_from_validated(self.workspace.clone(), &self.id)
    }

    /// provider の会話 ID と会話ファイルのパスを、この AgentSession に関連付ける。
    ///
    /// 会話 ID が未記録なら、会話 ID と `transcript_ref` を記録して `ProviderSessionAssociated` を出す。
    /// 会話 ID が記録済みのものと同じで、パスが未記録のところに `transcript_ref` が付くときも、パスを記録して
    /// `ProviderSessionAssociated` を出す。この場合の `ProviderSessionAssociated` は、新しい会話 ID の
    /// 関連付けではない。
    /// 会話 ID が同じで、`transcript_ref` が無いか、記録済みのパスと同じなら、何も変えずに `AlreadyApplied` を返す。
    /// 記録済みと違う会話 ID、記録済みと違うパス、空の値は失敗にする。
    pub fn associate_provider_session(
        &mut self,
        provider_session_id: impl Into<String>,
        transcript_ref: Option<&str>,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionAssociationError> {
        let provider_session_id = provider_session_id.into();
        if provider_session_id.trim().is_empty() {
            return Err(AgentSessionAssociationError::EmptyProviderSessionId);
        }
        if transcript_ref.is_some_and(|reference| reference.trim().is_empty()) {
            return Err(AgentSessionAssociationError::EmptyTranscriptReference);
        }
        if self
            .provider_session_id
            .as_deref()
            .is_some_and(|current| current != provider_session_id)
        {
            return Err(AgentSessionAssociationError::ProviderSessionMismatch);
        }
        if matches!(
            (self.transcript_ref.as_deref(), transcript_ref),
            (Some(current), Some(candidate)) if current != candidate
        ) {
            return Err(AgentSessionAssociationError::TranscriptMismatch);
        }
        if self.provider_session_id.as_deref() == Some(provider_session_id.as_str())
            && (transcript_ref.is_none() || self.transcript_ref.as_deref() == transcript_ref)
        {
            return Ok(AgentSessionMutationOutcome::AlreadyApplied);
        }
        let transcript_ref = transcript_ref.map(str::to_string);
        self.provider_session_id = Some(provider_session_id.clone());
        self.transcript_ref = transcript_ref.clone();
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::ProviderSessionAssociated {
                provider_session_id,
                transcript_ref,
            });
        Ok(AgentSessionMutationOutcome::Applied)
    }

    pub fn provider_session_id(&self) -> Option<&str> {
        self.provider_session_id.as_deref()
    }

    pub fn transcript_ref(&self) -> Option<&str> {
        self.transcript_ref.as_deref()
    }

    pub fn initial_instruction_admitted(&self) -> bool {
        self.initial_instruction_admitted
    }

    pub(crate) fn last_exit_code(&self) -> Option<i32> {
        self.last_exit_code
    }

    pub(crate) fn availability(&self, presence: ManagedPtyPresence) -> AgentSessionAvailability {
        if self.lifecycle == AgentSessionLifecycle::Archived {
            return AgentSessionAvailability::Archived;
        }
        match presence {
            ManagedPtyPresence::Live => AgentSessionAvailability::Open,
            ManagedPtyPresence::Unknown => AgentSessionAvailability::Indeterminate,
            ManagedPtyPresence::ConfirmedAbsent => AgentSessionAvailability::Paused,
        }
    }

    /// availability が Open のときに指示を受け付ける。
    pub(crate) fn authorize_instruction(
        &self,
        presence: ManagedPtyPresence,
    ) -> Result<(), AgentSessionInstructionError> {
        if self.availability(presence) == AgentSessionAvailability::Open {
            Ok(())
        } else {
            Err(AgentSessionInstructionError::NotOpen)
        }
    }

    /// プロセスが要る AgentSession を、プロセスについて分類する。
    /// `pty_presence` は、プロセスが居るかを観測した値である。
    ///
    /// 状態の分類は [`Self::availability`] だけが決め、ここでは分類し直さない。その値から、次のとおりに決める。
    /// `Archived` は `Err(Archived)`、`Open` は `Ok(Attach)`、`Indeterminate` は `Err(PresenceIndeterminate)` にする。
    /// `Paused` は、lifecycle が `Open` でも `Paused` でも `Ok(Resume)` にする。
    /// ただし、取り除いてよい AgentSession（[`Self::authorize_gc`]）は、`Err(NoConversation)` にする。
    /// 単独の AgentSession で、lifecycle が `Open` で、provider の会話が記録されていないものである。
    /// 取り除いてよいかを決める規則は `authorize_gc` だけが持ち、ここでは決め直さない。
    /// Terminal を開いたときに取り除く（[`Self::open_action`] の `GarbageCollect`）のは、`authorize_gc` が
    /// 認める AgentSession だけになる。
    fn process_state(
        &self,
        pty_presence: ManagedPtyPresence,
    ) -> Result<AgentSessionProcessAction, AgentSessionProcessUnavailable> {
        match self.availability(pty_presence) {
            AgentSessionAvailability::Archived => Err(AgentSessionProcessUnavailable::Archived),
            AgentSessionAvailability::Open => Ok(AgentSessionProcessAction::Attach),
            AgentSessionAvailability::Indeterminate => {
                Err(AgentSessionProcessUnavailable::PresenceIndeterminate)
            }
            AgentSessionAvailability::Paused if self.authorize_gc(pty_presence).is_ok() => {
                Err(AgentSessionProcessUnavailable::NoConversation)
            }
            AgentSessionAvailability::Paused => Ok(AgentSessionProcessAction::Resume),
        }
    }

    /// 利用者が Terminal を開いた AgentSession に、何をするかを決める。
    /// `pty_presence` は、プロセスが居るかを観測した値である。
    ///
    /// 使えるか、使えないならなぜかは [`Self::process_state`] が決める。ここでは、使えないときに
    /// 何をするかだけを決める。Archive されているときと、プロセスが居るかを確かめられないときは、
    /// 何もしない。会話を持たない単独の AgentSession は、取り除く。
    pub(crate) fn open_action(&self, pty_presence: ManagedPtyPresence) -> AgentSessionOpenAction {
        match self.process_state(pty_presence) {
            Ok(action) => AgentSessionOpenAction::Process(action),
            Err(AgentSessionProcessUnavailable::Archived) => AgentSessionOpenAction::RemainArchived,
            Err(AgentSessionProcessUnavailable::PresenceIndeterminate) => {
                AgentSessionOpenAction::Indeterminate
            }
            Err(AgentSessionProcessUnavailable::NoConversation) => {
                AgentSessionOpenAction::GarbageCollect
            }
        }
    }

    /// provider のプロセスの終了を受け付ける。
    ///
    /// Archive されていれば `AlreadyArchived`、すでに `Paused` なら `AlreadyPaused` を返す。
    /// 単独の AgentSession で provider の会話が記録されていないものは、`GcRequired` を返す。
    /// それ以外は `Paused` にし、`ProcessExited` を記録する。活動は変えない。
    /// `Paused` にしたときに返す値は、その終了が会話が始まる前の異常終了かで決める。
    /// provider の会話が記録されておらず（[`Self::has_recoverable_conversation`] が false）、`exit_code` が
    /// 0 以外の終了コードなら、この AgentSession の ID を持つ判定を入れた
    /// `AbnormallyExitedBeforeConversation` を、そうでなければ `Paused` を返す。
    /// 終了コードが分からない終了（`exit_code` が None）と、終了コード 0 の終了は、provider の会話が
    /// 記録されていなくても `Paused` を返す。
    /// サーバが止めた AgentSession（[`Self::stop_for_terminal_execution_tree_node`]）は、すでに `Paused` なので、
    /// 後から届いたプロセスの終了には `AlreadyPaused` を返す。
    pub fn observe_provider_process_exit(
        &mut self,
        exit_code: Option<i32>,
    ) -> AgentSessionProcessExitOutcome {
        if self.lifecycle == AgentSessionLifecycle::Archived {
            return AgentSessionProcessExitOutcome::AlreadyArchived;
        }
        if self.lifecycle == AgentSessionLifecycle::Paused {
            return AgentSessionProcessExitOutcome::AlreadyPaused;
        }
        if !self.has_recoverable_conversation()
            && self.tree_location.launched_as == ExecutionTreeLaunch::Session
        {
            return AgentSessionProcessExitOutcome::GcRequired;
        }
        self.lifecycle = self.lifecycle.process_exited();
        let last_exit_abnormal = crate::domain::workflow::ProcessExitedFact {
            exit_code,
            result_summary: None,
            failure_reason: None,
            failure_kind: None,
        }
        .is_abnormal();
        self.last_exit_code = exit_code;
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::ProcessExited { last_exit_abnormal });
        if last_exit_abnormal && exit_code.is_some() && !self.has_recoverable_conversation() {
            AgentSessionProcessExitOutcome::AbnormallyExitedBeforeConversation(
                AbnormalExitBeforeConversation {
                    agent_session_id: self.id().to_owned(),
                },
            )
        } else {
            AgentSessionProcessExitOutcome::Paused
        }
    }

    /// 同じ会話でプロセスを起こした結果を受け付ける。
    ///
    /// `resume` は、この AgentSession が認可した再開（[`Self::resume_launch`]）である。結果は、その再開の
    /// 結果として受け付ける。認可した再開を持たない呼び出し元は、結果を渡せない。
    /// `resume` を認可したのがほかの AgentSession のときと、`resume` が再開する会話が、いま記録されている
    /// provider の会話でないときは `ProviderSessionUnknown`、Archive されていれば `Archived` で失敗し、
    /// 成功でも記録しない。
    /// 成功なら `Open` にし、`Resumed` を記録する。活動は `SessionActivity::resumed` で進める。
    /// 活動は変わらず、会話を再開してから活動をまだ観測していないことになる。lifecycle が `Open` のまま、プロセスだけが居なくなっていた
    /// AgentSession でも同じである。失敗なら何も変えない。
    pub fn complete_resume(
        &mut self,
        resume: &AuthorizedResume,
        result: AgentSessionRecoveryResult,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionRecoveryError> {
        if self.lifecycle == AgentSessionLifecycle::Archived {
            return Err(AgentSessionRecoveryError::Archived);
        }
        if resume.agent_session_id != self.id
            || resume.launch.provider_session_id() != self.provider_session_id.as_deref()
        {
            return Err(AgentSessionRecoveryError::ProviderSessionUnknown);
        }
        match result {
            AgentSessionRecoveryResult::Succeeded => {
                self.lifecycle = self.lifecycle.resumed();
                self.last_exit_code = None;
                self.uncommitted_events
                    .push(AgentSessionLifecycleEvent::Resumed);
                Ok(AgentSessionMutationOutcome::Applied)
            }
            AgentSessionRecoveryResult::Failed => Ok(AgentSessionMutationOutcome::AlreadyApplied),
        }
    }

    pub(crate) fn authorize_restore(&self) -> Result<(), AgentSessionRecoveryError> {
        if self.tree_location.launched_as == ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionRecoveryError::WorkflowOwned);
        }
        if self.lifecycle != AgentSessionLifecycle::Archived {
            return Err(AgentSessionRecoveryError::NotArchived);
        }
        Ok(())
    }

    /// 同じ会話でプロセスを起こしてよいかを決める。`worktree_exists` は、AgentSession の作業場所
    /// （[`Self::worktree_path`]）が在るかを観測した値である。
    ///
    /// Archive されていれば `Archived` で失敗する。それ以外は、会話を使い続けられるか
    /// （`ConversationContinuity::observed`）で決める。作業場所が無ければ `WorktreeMissing`、作業場所は
    /// 在るが provider の会話が記録されていなければ `ProviderSessionUnknown` で失敗する。
    /// 使い続けられるかと、理由の優先順を決める規則は、実行木が attempt の作り直しを決めるときと同じ
    /// 1 つである。ここでは、その結果から、起動を受け付けるかだけを決める。
    /// lifecycle が `Open` でも `Paused` でも受け付ける。
    /// 実行木が起こすと決めたときも、実行木に頼らずに起こすときも、プロセスを起こす前にここを通る。
    /// 通すのは、起動の内容を作る [`Self::resume_launch`] だけである。
    fn authorize_resume(&self, worktree_exists: bool) -> Result<(), AgentSessionRecoveryError> {
        use crate::domain::agent_session::ConversationContinuity;
        if self.lifecycle == AgentSessionLifecycle::Archived {
            return Err(AgentSessionRecoveryError::Archived);
        }
        match ConversationContinuity::observed(self.has_recoverable_conversation(), worktree_exists)
        {
            ConversationContinuity::Resumable => Ok(()),
            ConversationContinuity::ConversationLost => {
                Err(AgentSessionRecoveryError::ProviderSessionUnknown)
            }
            ConversationContinuity::WorktreeMissing => {
                Err(AgentSessionRecoveryError::WorktreeMissing)
            }
        }
    }

    /// provider の会話が記録されていて、同じ会話を再開できるか。
    ///
    /// 再開できる会話が有るかは、ここだけが決める。再開の認可（[`Self::authorize_resume`]）も、
    /// 取り除いてよいかの判断（[`Self::authorize_gc`]）も、プロセスの終了の扱い
    /// （[`Self::observe_provider_process_exit`]）も、実行木が会話を使い続けられるかを決めるときの観測
    /// （`ConversationContinuity::observed`）も、この値を読む。会話が無いときに何をするかは、それぞれが決める。
    pub(crate) fn has_recoverable_conversation(&self) -> bool {
        self.provider_session_id.is_some()
    }

    pub(crate) fn provider_session_id_for_recovery(
        &self,
    ) -> Result<&str, AgentSessionRecoveryError> {
        self.provider_session_id
            .as_deref()
            .ok_or(AgentSessionRecoveryError::ProviderSessionUnknown)
    }

    /// workflow が NodeExecution の Session として用意したこの AgentSession を、宛先と結び付けた値にする。
    ///
    /// 宛先は、この AgentSession を用意したときの実行木と NodeExecution（[`AgentSessionTreeLocation`]）である。
    /// 実行木は、この値で接続を記録する（`ExecutionTree::attach_prepared_session`）。接続を記録する
    /// NodeExecution と、起動を認める NodeExecution（[`Self::authorize_workflow_activation`]）は、同じ値から決まる。
    /// 値を作れるのは、用意しただけの AgentSession である。最初の指示を受け付けた後
    /// （[`Self::admit_initial_instruction`]）は None を返す。会話を引き継いで、いま使っている
    /// NodeExecution が変わった AgentSession からは、値を作れない。
    /// workflow が起動した AgentSession でないときと、位置が実行木と NodeExecution の ID として
    /// 成り立たないときも None を返す。
    pub fn prepared_node_session(&self) -> Option<crate::domain::workflow::PreparedNodeSession> {
        if self.tree_location.launched_as != ExecutionTreeLaunch::Workflow
            || self.initial_instruction_admitted
        {
            return None;
        }
        Some(crate::domain::workflow::PreparedNodeSession::new(
            crate::domain::workflow::ExecutionTreeId::new(self.tree_location.tree_id.clone())
                .ok()?,
            crate::domain::workflow::NodeExecutionId::new(
                self.tree_location.node_execution_id.clone(),
            )
            .ok()?,
            self.id.clone(),
        ))
    }

    /// workflow が、用意したこの AgentSession を、NodeExecution `node_execution_id` の Session として
    /// 起動してよいかを決める。
    ///
    /// `node_execution_id` が、この AgentSession を用意したときの NodeExecution
    /// （[`AgentSessionTreeLocation`]）でなければ `NodeExecutionMismatch` で失敗する。実行木が接続を認めた
    /// NodeExecution と、用意した AgentSession の対応は、ここだけが確かめる。
    pub(crate) fn authorize_workflow_activation(
        &self,
        node_execution_id: &str,
    ) -> Result<(), AgentSessionProcessRejection> {
        if self.tree_location.node_execution_id != node_execution_id {
            return Err(AgentSessionProcessRejection::NodeExecutionMismatch);
        }
        Ok(())
    }

    /// workflow が NodeExecution `node_execution_id` を名指しして AgentSession のプロセスを要るときに、
    /// 何をするかを決める。`pty_presence` は、プロセスが居るかを観測した値である。
    ///
    /// `node_execution_id` が、AgentSession をいま使っている NodeExecution（[`AgentSessionTreeLocation`]）で
    /// なければ、プロセスが居るかどうかを見ずに `NodeExecutionMismatch` で失敗する。別の呼び出しが
    /// AgentSession を引き継いだ後に、前の呼び出しのためにプロセスを起こさないためである。
    /// それ以外は、[`Self::process_state`] が決めた値を使う。使えないときは、その理由を
    /// `Unavailable` に入れて失敗する。利用者が Terminal を開いたとき（[`Self::open_action`]）と違い、
    /// AgentSession を取り除かず、何もしない場合も失敗にする。workflow は、プロセスが居る
    /// AgentSession にしか入力を渡せないからである。
    pub(crate) fn workflow_process_action(
        &self,
        node_execution_id: &str,
        pty_presence: ManagedPtyPresence,
    ) -> Result<AgentSessionProcessAction, AgentSessionProcessRejection> {
        self.authorize_workflow_activation(node_execution_id)?;
        self.process_state(pty_presence)
            .map_err(AgentSessionProcessRejection::Unavailable)
    }

    pub fn admit_initial_instruction(
        &mut self,
    ) -> Result<AgentSessionInitialInstructionOutcome, AgentSessionInitialInstructionError> {
        if self.tree_location.launched_as != ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionInitialInstructionError::NotWorkflowOwned);
        }
        if self.initial_instruction_admitted {
            return Ok(AgentSessionInitialInstructionOutcome::AlreadyAdmitted);
        }
        self.initial_instruction_admitted = true;
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::InitialInstructionAdmitted);
        Ok(AgentSessionInitialInstructionOutcome::Admitted)
    }

    /// 続きの指示 `continuation` を、一度だけ受理する。
    /// 続きの指示は、会話を引き継いだ Session への今回の呼び出しの指示である。
    ///
    /// 宛先、指示の対象、本文は、実行木が 1 つの値にして作る（`SessionContinuation`）。指示の対象
    /// （`node_execution_id()`）と、受理の識別子（`request_id()`）は、どちらもその値から導く。
    /// 受理してよいかは、この操作が全部決める。呼び出し元は、先に別に確かめない。
    /// 宛先と本文は、[`Self::continuation_delivery`] と同じ規則（`continuation_request_id`）で確かめる。
    /// workflow の AgentSession でなければ `NotWorkflowOwned`、本文が空か空白だけなら `EmptyInstruction`
    /// で失敗する。
    /// 宛先がこの AgentSession でないときと、指示の対象が、AgentSession をいま使っている NodeExecution
    /// （[`AgentSessionTreeLocation`]）でないときは、`NodeExecutionMismatch` で失敗し、受理を記録しない。
    /// 指示を作った後に、別の呼び出しが AgentSession を引き継いだときに、前の呼び出しへの指示を
    /// 受け付けないためである。
    /// 受理済みの識別子なら、何も記録せずに `AlreadyAdmitted` を返す。lifecycle は問わない。
    /// `continuation_delivery` が `AlreadyAdmitted` を返すのと同じ条件である。
    /// まだ受理していない指示は、lifecycle が `Open` でなければ `NotOpen` で失敗する。
    /// それ以外は、`ContinuationAdmitted` を記録して `Admitted` を返す。
    /// 受理の永続化後に provider へ書くため、書く前に中断した続きの指示は再送されない。
    pub fn admit_continuation(
        &mut self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<AgentSessionInitialInstructionOutcome, AgentSessionInitialInstructionError> {
        let request_id = self.continuation_request_id(continuation)?;
        if self.admitted_continuations.contains(&request_id) {
            return Ok(AgentSessionInitialInstructionOutcome::AlreadyAdmitted);
        }
        if self.lifecycle != AgentSessionLifecycle::Open {
            return Err(AgentSessionInitialInstructionError::NotOpen);
        }
        self.admitted_continuations.insert(request_id.clone());
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::ContinuationAdmitted { request_id });
        Ok(AgentSessionInitialInstructionOutcome::Admitted)
    }

    /// 続きの指示 `continuation` を、この AgentSession に配送するかを決める。状態は変えない。
    ///
    /// 宛先と本文を [`Self::admit_continuation`] と同じ規則で確かめ、同じ失敗を返す。
    /// 成り立つ指示は、受理済みなら `AlreadyAdmitted`、まだなら `Required` を返す。
    /// 呼び出し元は、`Required` のときだけ、プロセスを起こして `admit_continuation` に進む。
    /// lifecycle は問わない。プロセスが居ない AgentSession への指示は、プロセスを起こしてから受理する。
    pub fn continuation_delivery(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<ContinuationDelivery, AgentSessionInitialInstructionError> {
        let request_id = self.continuation_request_id(continuation)?;
        Ok(if self.admitted_continuations.contains(&request_id) {
            ContinuationDelivery::AlreadyAdmitted
        } else {
            ContinuationDelivery::Required
        })
    }

    /// 続きの指示 `continuation` が、この AgentSession への指示として成り立つかを確かめて、受理の識別子を返す。
    ///
    /// 続きの指示の宛先と本文の規則は、ここだけが持つ。
    fn continuation_request_id(
        &self,
        continuation: &crate::domain::workflow::entities::workflow_execution::SessionContinuation,
    ) -> Result<String, AgentSessionInitialInstructionError> {
        if self.tree_location.launched_as != ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionInitialInstructionError::NotWorkflowOwned);
        }
        if continuation.instruction().trim().is_empty() {
            return Err(AgentSessionInitialInstructionError::EmptyInstruction);
        }
        if continuation.session_id() != self.id
            || self.tree_location.node_execution_id != continuation.node_execution_id().as_str()
        {
            return Err(AgentSessionInitialInstructionError::NodeExecutionMismatch);
        }
        Ok(continuation.request_id())
    }

    pub fn authorize_delete(
        &self,
    ) -> Result<AgentSessionRemovalAuthorization, AgentSessionRemovalError> {
        if self.tree_location.launched_as == ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionRemovalError::WorkflowOwned);
        }
        if self.lifecycle != AgentSessionLifecycle::Archived {
            return Err(AgentSessionRemovalError::NotArchived);
        }
        Ok(AgentSessionRemovalAuthorization::ExplicitDelete)
    }

    pub(crate) fn authorize_gc(
        &self,
        pty_presence: ManagedPtyPresence,
    ) -> Result<AgentSessionRemovalAuthorization, AgentSessionRemovalError> {
        if pty_presence != ManagedPtyPresence::ConfirmedAbsent {
            return Err(AgentSessionRemovalError::PtyNotConfirmedAbsent);
        }
        if self.tree_location.launched_as == ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionRemovalError::WorkflowOwned);
        }
        if self.lifecycle != AgentSessionLifecycle::Open {
            return Err(AgentSessionRemovalError::NotOpen);
        }
        if self.has_recoverable_conversation() {
            return Err(AgentSessionRemovalError::ProviderSessionKnown);
        }
        Ok(AgentSessionRemovalAuthorization::GarbageCollection)
    }

    pub(crate) fn authorize_execution_tree_node_stop(
        &self,
        node_execution_id: &str,
    ) -> Result<(), AgentSessionExecutionTreeNodeStopError> {
        if self.tree_location.node_execution_id != node_execution_id {
            return Err(AgentSessionExecutionTreeNodeStopError::NodeExecutionMismatch);
        }
        Ok(())
    }

    /// 実行木が、NodeExecution `node_execution_id` の AgentSession のプロセスを止めることを受け付ける。
    ///
    /// `node_execution_id` が、AgentSession をいま使っている NodeExecution でなければ失敗する。
    /// `Open` でなければ `AlreadyApplied` を返す。`Open` なら `Paused` にし、
    /// 正常な `ProcessExited` を記録する。活動は変えない。
    pub(crate) fn stop_for_terminal_execution_tree_node(
        &mut self,
        node_execution_id: &str,
    ) -> Result<AgentSessionMutationOutcome, AgentSessionExecutionTreeNodeStopError> {
        self.authorize_execution_tree_node_stop(node_execution_id)?;
        if self.lifecycle != AgentSessionLifecycle::Open {
            return Ok(AgentSessionMutationOutcome::AlreadyApplied);
        }
        self.lifecycle = self.lifecycle.process_exited();
        self.last_exit_code = None;
        self.uncommitted_events
            .push(AgentSessionLifecycleEvent::ProcessExited {
                last_exit_abnormal: false,
            });
        Ok(AgentSessionMutationOutcome::Applied)
    }

    /// workflow が、NodeExecution `node_execution_id` のために用意したこの AgentSession の起動を
    /// 取り消してよいかを決める。
    ///
    /// workflow の AgentSession でなければ `NotWorkflowOwned`、`node_execution_id` が、この AgentSession を
    /// 用意したときの NodeExecution（[`AgentSessionTreeLocation`]）でなければ `NodeExecutionMismatch` で
    /// 失敗する。別の NodeExecution の名前で、この AgentSession の Terminal を片付けさせない。
    pub(crate) fn authorize_workflow_launch_rollback(
        &self,
        node_execution_id: &str,
    ) -> Result<AgentSessionRemovalAuthorization, AgentSessionRemovalError> {
        if self.tree_location.launched_as != ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionRemovalError::NotWorkflowOwned);
        }
        if self.tree_location.node_execution_id != node_execution_id {
            return Err(AgentSessionRemovalError::NodeExecutionMismatch);
        }
        Ok(AgentSessionRemovalAuthorization::WorkflowLaunchRollback)
    }
}

#[cfg(test)]
#[path = "agent_session_test.rs"]
mod agent_session_tests;
