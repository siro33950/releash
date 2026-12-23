use crate::domain::provider_usage::UsageError;
use std::sync::Arc;

use crate::domain::agent_session::aggregates::AgentSessionMutationOutcome;
use crate::domain::agent_session::repository::{
    AgentSessionRepositoryError, VersionedAgentSession,
};
use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::provider_lifecycle::{
    ProviderLifecycleIngressResult, ProviderLifecycleSignal, ProviderLifecycleSignalKind,
    ProviderLifecycleSlotId, ScopedProviderLifecycleEvent,
};
use crate::usecase::agent_session::{AgentSessionUsecase, AgentSessionUsecaseError};
use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};

use super::{
    ProviderHookHealthUsecase, ProviderHookHealthUsecaseError, ProviderLifecycleUsecase,
    ProviderLifecycleUsecaseError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderLifecycleIngressUsecaseError {
    Technical(crate::domain::failure::TechnicalFailure),
    Store(crate::domain::failure::StorageFailure),
    Payload(crate::domain::provider_lifecycle::ProviderPayloadError),
    InvalidInput,
    Conflict,
    StorageUnavailable,
    Corrupt,
}

#[async_trait::async_trait]
pub trait ProviderSessionStartTransaction: Send + Sync {
    async fn commit_session_started(
        &self,
        session: VersionedAgentSession,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderExecutionTreeStopCommand {
    pub agent_session_id: String,
    pub tree_id: String,
    pub node_execution_id: String,
    pub binding_id: String,
}

/// provider の Stop を記録したあとに行う、実行木を先へ進める処理。
pub type ProviderStopFollowUp = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<(), ProviderLifecycleIngressUsecaseError>> + Send>,
>;

#[async_trait::async_trait]
pub trait ProviderExecutionTreeStopTransaction: Send + Sync {
    fn begin_worktree_mutation(
        &self,
        path: &str,
    ) -> Result<
        crate::usecase::worktree_operation::WorktreeMutationGuard,
        ProviderLifecycleIngressUsecaseError,
    >;

    /// provider の Stop を実行木に記録し、続けて provider lifecycle の event を記録して、実行木を先へ進める処理を返す。
    /// 実行木への記録が確定した後に lifecycle の event の記録が失敗しても、Stop の受理は成功のままにする。
    /// 返した処理が失敗を返すのは、実行木を先へ進められなかったときだけ。
    /// 返した処理は、呼び出し側が provider lifecycle slot の lock を放してから待つ。
    async fn commit_provider_stop(
        &self,
        command: ProviderExecutionTreeStopCommand,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
    ) -> Result<ProviderStopFollowUp, ProviderLifecycleIngressUsecaseError>;
}

impl From<ProviderLifecycleUsecaseError> for ProviderLifecycleIngressUsecaseError {
    fn from(error: ProviderLifecycleUsecaseError) -> Self {
        map_lifecycle_error(error)
    }
}

pub struct ProviderLifecycleIngressUsecase {
    interpreter: Arc<dyn crate::domain::provider_lifecycle::ProviderPayloadInterpreter>,
    identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
    lifecycle: Arc<ProviderLifecycleUsecase>,
    sessions: Arc<AgentSessionUsecase>,
    hook_health: Arc<ProviderHookHealthUsecase>,
    session_start_transaction: Arc<dyn ProviderSessionStartTransaction>,
    execution_tree_stop_transaction: Arc<dyn ProviderExecutionTreeStopTransaction>,
    subscriptions: StateSubscriptionUsecase,
    usage: Option<Arc<crate::usecase::provider_usage::ProviderUsageUsecase>>,
}

pub struct ProviderPayloadInput<'a> {
    pub provider: crate::domain::provider_lifecycle::ProviderKind,
    pub binding_id: &'a str,
    pub scope: crate::domain::provider_lifecycle::ProviderLifecycleScope,
    pub payload: &'a [u8],
}

#[async_trait::async_trait]
pub trait ProviderPayloadReceiver: Send + Sync {
    async fn receive_usage(
        &self,
        slot: &ProviderLifecycleSlotId,
        capability: &str,
        binding: &str,
        scope: &crate::domain::provider_lifecycle::ProviderLifecycleScope,
        payload: &[u8],
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleIngressUsecaseError>;
    /// provider の通知を解釈し、Session に反映する。
    ///
    /// Session に反映しない通知（`ProviderPayloadInterpretation` の `Signal` 以外）は、何も変えずに
    /// `(Ignored, false)` を返す。反映する通知は、signal を受けた結果と、その signal が開始通知かを返す。
    async fn receive_payload(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        input: ProviderPayloadInput<'_>,
    ) -> Result<(ProviderLifecycleIngressResult, bool), ProviderLifecycleIngressUsecaseError>;
}

impl ProviderLifecycleIngressUsecase {
    pub fn new(
        interpreter: Arc<dyn crate::domain::provider_lifecycle::ProviderPayloadInterpreter>,
        identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
        lifecycle: Arc<ProviderLifecycleUsecase>,
        sessions: Arc<AgentSessionUsecase>,
        hook_health: Arc<ProviderHookHealthUsecase>,
        transactions: (
            Arc<dyn ProviderSessionStartTransaction>,
            Arc<dyn ProviderExecutionTreeStopTransaction>,
        ),
        subscriptions: StateSubscriptionUsecase,
    ) -> Self {
        let (session_start_transaction, execution_tree_stop_transaction) = transactions;
        Self {
            interpreter,
            identities,
            lifecycle,
            sessions,
            hook_health,
            session_start_transaction,
            execution_tree_stop_transaction,
            subscriptions,
            usage: None,
        }
    }

    pub(crate) fn with_usage(
        mut self,
        usage: Arc<crate::usecase::provider_usage::ProviderUsageUsecase>,
    ) -> Self {
        self.usage = Some(usage);
        self
    }

    pub async fn receive(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        signal: ProviderLifecycleSignal,
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleIngressUsecaseError> {
        let provider = signal.provider();
        let agent_session_id = signal.scope().agent_session_id().to_string();
        let _mutation = self.begin_session_mutation(&agent_session_id).await?;
        let binding_id = signal.binding_id().to_string();
        let kind = signal.clone().into_kind();
        match kind {
            ProviderLifecycleSignalKind::SessionStarted {
                provider_session_id,
                transcript_ref,
            } => {
                let _operation = self
                    .sessions
                    .lock_operation(&agent_session_id)
                    .await
                    .map_err(map_session_error)?;
                let prepared = self
                    .sessions
                    .prepare_provider_session_association(
                        &agent_session_id,
                        &provider_session_id,
                        transcript_ref.as_deref(),
                    )
                    .await
                    .map_err(map_session_error)?;
                let has_session_changes = !prepared.session().uncommitted_events().is_empty();
                let transaction = self.session_start_transaction.clone();
                let caller_request_id = format!("provider-session-associated.{binding_id}");
                let (result, _) = self
                    .lifecycle
                    .receive_with_commit(
                        slot_id,
                        capability,
                        signal,
                        move |lifecycle_events| async move {
                            if lifecycle_events.is_empty() && !has_session_changes {
                                return Ok(());
                            }
                            transaction
                                .commit_session_started(
                                    prepared,
                                    lifecycle_events,
                                    &caller_request_id,
                                )
                                .await
                                .map(|_| ())
                                .map_err(map_session_repository_error)
                        },
                    )
                    .await?;
                if matches!(
                    result,
                    ProviderLifecycleIngressResult::Applied
                        | ProviderLifecycleIngressResult::Duplicate
                ) {
                    let caller_request_id = format!(
                        "provider-session-started.{binding_id}.{}",
                        self.identities.issue()
                    );
                    self.hook_health
                        .record_session_started(provider, slot_id.as_str(), &caller_request_id)
                        .await
                        .map_err(map_hook_health_error)?;
                }
                Ok(result)
            }
            ProviderLifecycleSignalKind::StopObserved { .. } => {
                let (result, follow_up) = {
                    let _operation = self
                        .sessions
                        .lock_operation(&agent_session_id)
                        .await
                        .map_err(map_session_error)?;
                    let session = self
                        .sessions
                        .find(&agent_session_id)
                        .await
                        .map_err(map_session_error)?
                        .ok_or(ProviderLifecycleIngressUsecaseError::InvalidInput)?;
                    let tree_location = session.session().tree_location().clone();
                    let transaction = self.execution_tree_stop_transaction.clone();
                    let command = ProviderExecutionTreeStopCommand {
                        agent_session_id,
                        tree_id: tree_location.tree_id().to_string(),
                        node_execution_id: tree_location.node_execution_id().to_string(),
                        binding_id,
                    };
                    self.lifecycle
                        .receive_with_commit(
                            slot_id,
                            capability,
                            signal,
                            move |lifecycle_events| async move {
                                transaction
                                    .commit_provider_stop(command, lifecycle_events)
                                    .await
                            },
                        )
                        .await?
                };
                if let Some(follow_up) = follow_up {
                    follow_up.await?;
                }
                Ok(result)
            }
            ProviderLifecycleSignalKind::StopFailed { .. } => {
                self.receive_activity_observation(
                    slot_id,
                    capability,
                    signal,
                    AgentSessionActivity::AwaitingInstruction,
                    "provider-stop-failed-activity",
                )
                .await
            }
            ProviderLifecycleSignalKind::ActivityObserved { activity, .. } => {
                self.receive_activity_observation(
                    slot_id,
                    capability,
                    signal,
                    activity,
                    "provider-activity",
                )
                .await
            }
        }
    }

    async fn receive_activity_observation(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        signal: ProviderLifecycleSignal,
        activity: AgentSessionActivity,
        caller_request_id_prefix: &str,
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleIngressUsecaseError> {
        let agent_session_id = signal.scope().agent_session_id().to_string();
        let binding_id = signal.binding_id().to_string();
        let _operation = self
            .sessions
            .lock_operation(&agent_session_id)
            .await
            .map_err(map_session_error)?;
        let result = self
            .lifecycle
            .receive(slot_id, capability, signal)
            .await
            .map_err(map_lifecycle_error)?;
        if !matches!(
            result,
            ProviderLifecycleIngressResult::Applied | ProviderLifecycleIngressResult::Duplicate
        ) {
            return Ok(result);
        }
        let observation = self
            .sessions
            .observe_activity(
                &agent_session_id,
                activity,
                &format!(
                    "{caller_request_id_prefix}.{binding_id}.{}",
                    self.identities.issue()
                ),
            )
            .await
            .map_err(map_session_error)?;
        if observation.outcome == AgentSessionMutationOutcome::Applied {
            self.subscriptions.notify(StateChangeSource::Worktree(
                observation.worktree_path.clone(),
            ));
        }
        Ok(merge_activity_outcome(result, observation.outcome))
    }

    async fn begin_session_mutation(
        &self,
        id: &str,
    ) -> Result<
        Vec<crate::usecase::worktree_operation::WorktreeMutationGuard>,
        ProviderLifecycleIngressUsecaseError,
    > {
        let Some(session) = self.sessions.find(id).await.map_err(map_session_error)? else {
            return Ok(Vec::new());
        };
        Ok(vec![
            self.execution_tree_stop_transaction
                .begin_worktree_mutation(session.session().workspace().as_str())?,
            self.execution_tree_stop_transaction
                .begin_worktree_mutation(session.session().worktree_path())?,
        ])
    }
}

fn merge_activity_outcome(
    lifecycle_result: ProviderLifecycleIngressResult,
    activity_outcome: AgentSessionMutationOutcome,
) -> ProviderLifecycleIngressResult {
    if activity_outcome == AgentSessionMutationOutcome::Applied {
        ProviderLifecycleIngressResult::Applied
    } else {
        lifecycle_result
    }
}

#[async_trait::async_trait]
impl ProviderPayloadReceiver for ProviderLifecycleIngressUsecase {
    async fn receive_usage(
        &self,
        slot: &ProviderLifecycleSlotId,
        capability: &str,
        binding: &str,
        scope: &crate::domain::provider_lifecycle::ProviderLifecycleScope,
        payload: &[u8],
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleIngressUsecaseError> {
        let authorization = self
            .lifecycle
            .authorize_usage(
                slot,
                capability,
                binding,
                crate::domain::provider_lifecycle::ProviderKind::Claude,
                scope,
            )
            .await
            .map_err(ProviderLifecycleIngressUsecaseError::from)?;
        if let Err(reason) = authorization {
            return Ok(ProviderLifecycleIngressResult::Rejected(reason));
        }
        let usage = self
            .usage
            .as_ref()
            .ok_or(ProviderLifecycleIngressUsecaseError::StorageUnavailable)?;
        usage.receive_claude(payload).map_err(|error| match error {
            UsageError::Invalid => ProviderLifecycleIngressUsecaseError::InvalidInput,
            UsageError::Technical(error) => ProviderLifecycleIngressUsecaseError::Technical(error),
        })?;
        Ok(ProviderLifecycleIngressResult::Applied)
    }

    async fn receive_payload(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        input: ProviderPayloadInput<'_>,
    ) -> Result<(ProviderLifecycleIngressResult, bool), ProviderLifecycleIngressUsecaseError> {
        use crate::domain::provider_lifecycle::ProviderPayloadInterpretation;
        match self
            .interpreter
            .interpret(input.provider, input.binding_id, input.scope, input.payload)
            .map_err(ProviderLifecycleIngressUsecaseError::Payload)?
        {
            ProviderPayloadInterpretation::Subagent
            | ProviderPayloadInterpretation::SessionStartWithoutTranscript => {
                Ok((ProviderLifecycleIngressResult::Ignored, false))
            }
            ProviderPayloadInterpretation::Signal(signal) => {
                let started = signal.is_session_started();
                let codex_session = match signal.clone().into_kind() {
                    ProviderLifecycleSignalKind::SessionStarted {
                        provider_session_id,
                        ..
                    } if input.provider
                        == crate::domain::provider_lifecycle::ProviderKind::Codex =>
                    {
                        Some(provider_session_id)
                    }
                    _ => None,
                };
                let result = self.receive(slot_id, capability, signal).await?;
                if matches!(
                    result,
                    ProviderLifecycleIngressResult::Applied
                        | ProviderLifecycleIngressResult::Duplicate
                ) {
                    if let (Some(usage), Some(id)) = (&self.usage, codex_session) {
                        usage.start_codex_session(&id);
                    }
                }
                Ok((result, started))
            }
        }
    }
}

fn map_lifecycle_error(
    error: ProviderLifecycleUsecaseError,
) -> ProviderLifecycleIngressUsecaseError {
    match error {
        ProviderLifecycleUsecaseError::InvalidInput => {
            ProviderLifecycleIngressUsecaseError::InvalidInput
        }
        ProviderLifecycleUsecaseError::StorageUnavailable => {
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        }
        ProviderLifecycleUsecaseError::Conflict => ProviderLifecycleIngressUsecaseError::Conflict,
        ProviderLifecycleUsecaseError::Store(kind) => {
            ProviderLifecycleIngressUsecaseError::Store(kind)
        }
        ProviderLifecycleUsecaseError::Corrupt => ProviderLifecycleIngressUsecaseError::Corrupt,
    }
}

fn map_hook_health_error(
    error: ProviderHookHealthUsecaseError,
) -> ProviderLifecycleIngressUsecaseError {
    match error {
        ProviderHookHealthUsecaseError::Technical(failure) => {
            ProviderLifecycleIngressUsecaseError::Technical(failure)
        }
        ProviderHookHealthUsecaseError::InvalidInput => {
            ProviderLifecycleIngressUsecaseError::InvalidInput
        }
        ProviderHookHealthUsecaseError::StorageUnavailable => {
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        }
        ProviderHookHealthUsecaseError::Conflict => ProviderLifecycleIngressUsecaseError::Conflict,
        ProviderHookHealthUsecaseError::Store(kind) => {
            ProviderLifecycleIngressUsecaseError::Store(kind)
        }
        ProviderHookHealthUsecaseError::Corrupt => ProviderLifecycleIngressUsecaseError::Corrupt,
    }
}

fn map_session_error(error: AgentSessionUsecaseError) -> ProviderLifecycleIngressUsecaseError {
    match error {
        AgentSessionUsecaseError::NotFound | AgentSessionUsecaseError::InvalidOperation => {
            ProviderLifecycleIngressUsecaseError::InvalidInput
        }
        AgentSessionUsecaseError::Conflict => ProviderLifecycleIngressUsecaseError::Conflict,
        AgentSessionUsecaseError::ProviderSessionAlreadyOwned { agent_session_id } => {
            ProviderLifecycleIngressUsecaseError::Store(
                AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id }
                    .into(),
            )
        }
        AgentSessionUsecaseError::Unavailable => {
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        }
        AgentSessionUsecaseError::Store(kind) => ProviderLifecycleIngressUsecaseError::Store(kind),
        AgentSessionUsecaseError::Corrupt => ProviderLifecycleIngressUsecaseError::Corrupt,
    }
}

fn map_session_repository_error(
    error: AgentSessionRepositoryError,
) -> ProviderLifecycleIngressUsecaseError {
    match error {
        AgentSessionRepositoryError::Conflict => ProviderLifecycleIngressUsecaseError::Conflict,
        error @ AgentSessionRepositoryError::ProviderSessionAlreadyOwned { .. } => {
            ProviderLifecycleIngressUsecaseError::Store(error.into())
        }
        AgentSessionRepositoryError::InvalidRequest => {
            ProviderLifecycleIngressUsecaseError::InvalidInput
        }
        AgentSessionRepositoryError::Unavailable => {
            ProviderLifecycleIngressUsecaseError::StorageUnavailable
        }
        AgentSessionRepositoryError::Store(kind) => {
            ProviderLifecycleIngressUsecaseError::Store(kind)
        }
        AgentSessionRepositoryError::Corrupt => ProviderLifecycleIngressUsecaseError::Corrupt,
    }
}

#[cfg(test)]
#[path = "ingress_test.rs"]
mod ingress_tests;

impl std::fmt::Display for ProviderLifecycleIngressUsecaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Technical(error) => error.fmt(f),
            Self::Store(error) => error.fmt(f),
            Self::Payload(error) => error.fmt(f),
            Self::InvalidInput => f.write_str("Invalid provider lifecycle input"),
            Self::Conflict => f.write_str("Provider lifecycle conflict"),
            Self::StorageUnavailable => f.write_str("Provider lifecycle storage unavailable"),
            Self::Corrupt => f.write_str("Provider lifecycle state is corrupt"),
        }
    }
}
