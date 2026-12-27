use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex};

use thiserror::Error;
use tokio::sync::Mutex as AsyncMutex;

use crate::domain::provider_lifecycle::{
    ArmedProviderLifecycle, ProviderKind, ProviderLifecycleBinding,
    ProviderLifecycleCredentialGateway, ProviderLifecycleEvent, ProviderLifecycleEventRepository,
    ProviderLifecycleIngressResult, ProviderLifecycleOutcome, ProviderLifecycleRejection,
    ProviderLifecycleRepositoryError, ProviderLifecycleScope, ProviderLifecycleSignal,
    ProviderLifecycleSlot, ProviderLifecycleSlotId, ScopedProviderLifecycleEvent,
};

pub(crate) mod hook_health;
pub(crate) mod ingress;
mod program_status;
pub(crate) use hook_health::ProviderHookHealthWarning;
pub(crate) use hook_health::{
    ProviderHookHealthFailureObservation, ProviderHookHealthFailureQuery,
    ProviderHookHealthFailureQueryError, ProviderHookHealthReadResult,
    ProviderHookHealthReadUsecase, ProviderHookHealthUsecase, ProviderHookHealthUsecaseError,
};
pub(crate) use ingress::{
    ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
    ProviderLifecycleIngressUsecase, ProviderLifecycleIngressUsecaseError, ProviderPayloadReceiver,
    ProviderSessionStartTransaction, ProviderStopCommit,
};
pub(crate) use program_status::ProviderProgramStatusUsecase;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProviderLifecycleUsecaseError {
    #[error("provider lifecycle version conflict")]
    Conflict,
    #[error("Storage failure: {0:?}")]
    Store(crate::domain::failure::StorageFailure),
    #[error("Provider lifecycle input is invalid")]
    InvalidInput,
    #[error("Provider lifecycle persistence is unavailable")]
    StorageUnavailable,
    #[error("Provider lifecycle state is corrupt")]
    Corrupt,
}

impl From<ProviderLifecycleRepositoryError> for ProviderLifecycleUsecaseError {
    fn from(error: ProviderLifecycleRepositoryError) -> Self {
        match error {
            ProviderLifecycleRepositoryError::InvalidInput => Self::InvalidInput,
            ProviderLifecycleRepositoryError::StorageUnavailable => Self::StorageUnavailable,
            ProviderLifecycleRepositoryError::Conflict => Self::Conflict,
            ProviderLifecycleRepositoryError::Store(kind) => Self::Store(kind),
            ProviderLifecycleRepositoryError::Corrupt => Self::Corrupt,
        }
    }
}

type LiveSlot = Arc<AsyncMutex<ProviderLifecycleSlot>>;

pub struct ProviderLifecycleUsecase {
    credentials: Arc<dyn ProviderLifecycleCredentialGateway>,
    events: Arc<dyn ProviderLifecycleEventRepository>,
    slots: Mutex<HashMap<ProviderLifecycleSlotId, LiveSlot>>,
}

impl ProviderLifecycleUsecase {
    pub fn new(
        credentials: Arc<dyn ProviderLifecycleCredentialGateway>,
        events: Arc<dyn ProviderLifecycleEventRepository>,
    ) -> Self {
        Self {
            credentials,
            events,
            slots: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) async fn authorize_usage(
        &self,
        slot: &ProviderLifecycleSlotId,
        capability: &str,
        binding: &str,
        provider: ProviderKind,
        scope: &ProviderLifecycleScope,
    ) -> Result<
        Result<(), crate::domain::provider_lifecycle::ProviderLifecycleRejection>,
        ProviderLifecycleUsecaseError,
    > {
        let Some(live) = self.find_slot(slot)? else {
            return Ok(Err(
                crate::domain::provider_lifecycle::ProviderLifecycleRejection::BindingNotActive,
            ));
        };
        let current = live.lock().await;
        Ok(current.authorize_usage(&self.credentials.hash(capability), binding, provider, scope))
    }
    pub(crate) async fn provider_sessions(
        &self,
        provider: ProviderKind,
    ) -> Result<Vec<String>, ProviderLifecycleUsecaseError> {
        let slots = self
            .slots
            .lock()
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)?
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let mut ids = Vec::new();
        for slot in slots {
            if let Some(id) = slot.lock().await.current_provider_session(provider) {
                ids.push(id.to_string());
            }
        }
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    pub async fn arm(
        &self,
        slot_id: ProviderLifecycleSlotId,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
    ) -> Result<ArmedProviderLifecycle, ProviderLifecycleUsecaseError> {
        let issued = self.credentials.issue();
        let (binding_id, capability, capability_hash) = issued.into_parts();
        let binding = ProviderLifecycleBinding::arm(&binding_id, provider, scope.clone())
            .map_err(|_| ProviderLifecycleUsecaseError::InvalidInput)?;
        let live = self.slot_for_arm(&slot_id)?;
        let mut current = live.lock().await;
        let mut candidate = current.clone();
        let facts = candidate.arm(binding, capability_hash);
        if let Err(error) = self.events.append(facts).await {
            drop(current);
            self.cleanup_empty_slot(&slot_id, &live)?;
            return Err(error.into());
        }
        *current = candidate;
        drop(current);
        Ok(ArmedProviderLifecycle::new(
            slot_id, binding_id, capability, provider, scope,
        ))
    }

    pub(crate) async fn arm_with_commit<T, E, F, Fut>(
        &self,
        slot_id: ProviderLifecycleSlotId,
        provider: ProviderKind,
        scope: ProviderLifecycleScope,
        commit: F,
    ) -> Result<(ArmedProviderLifecycle, T), E>
    where
        E: From<ProviderLifecycleUsecaseError>,
        F: FnOnce(Vec<ScopedProviderLifecycleEvent>) -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let issued = self.credentials.issue();
        let (binding_id, capability, capability_hash) = issued.into_parts();
        let binding = ProviderLifecycleBinding::arm(&binding_id, provider, scope.clone())
            .map_err(|_| E::from(ProviderLifecycleUsecaseError::InvalidInput))?;
        let live = self.slot_for_arm(&slot_id).map_err(E::from)?;
        let mut current = live.lock().await;
        let mut candidate = current.clone();
        let facts = candidate.arm(binding, capability_hash);
        let committed = match commit(facts).await {
            Ok(committed) => committed,
            Err(error) => {
                drop(current);
                self.cleanup_empty_slot(&slot_id, &live).map_err(E::from)?;
                return Err(error);
            }
        };
        *current = candidate;
        drop(current);
        Ok((
            ArmedProviderLifecycle::new(slot_id, binding_id, capability, provider, scope),
            committed,
        ))
    }

    pub async fn receive(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        signal: ProviderLifecycleSignal,
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleUsecaseError> {
        let Some(live) = self.find_slot(slot_id)? else {
            return Ok(ProviderLifecycleIngressResult::Rejected(
                ProviderLifecycleRejection::BindingNotActive,
            ));
        };
        let scope = signal.scope().clone();
        let capability_hash = self.credentials.hash(capability);
        let mut current = live.lock().await;
        let mut candidate = current.clone();
        let outcome = candidate.receive(&capability_hash, signal);
        let result = self
            .persist_outcome(&mut current, candidate, scope, outcome)
            .await;
        drop(current);
        self.cleanup_empty_slot(slot_id, &live)?;
        result
    }

    /// signal を slot に適用し、slot の lock を持ったまま `commit` を待つ。
    /// `commit` が返した値は、lock を放したあとに結果と一緒に返す。signal を拒否したときは `None` を返す。
    pub(crate) async fn receive_with_commit<E, T, F, Fut>(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        capability: &str,
        signal: ProviderLifecycleSignal,
        commit: F,
    ) -> Result<(ProviderLifecycleIngressResult, Option<T>), E>
    where
        E: From<ProviderLifecycleUsecaseError>,
        F: FnOnce(Vec<ScopedProviderLifecycleEvent>) -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let Some(live) = self.find_slot(slot_id).map_err(E::from)? else {
            return Ok((
                ProviderLifecycleIngressResult::Rejected(
                    ProviderLifecycleRejection::BindingNotActive,
                ),
                None,
            ));
        };
        let scope = signal.scope().clone();
        let capability_hash = self.credentials.hash(capability);
        let mut current = live.lock().await;
        let mut candidate = current.clone();
        let outcome = candidate.receive(&capability_hash, signal);
        let result = match outcome {
            ProviderLifecycleOutcome::Applied(events) => {
                let committed = commit(scoped(scope, events)).await?;
                *current = candidate;
                (ProviderLifecycleIngressResult::Applied, Some(committed))
            }
            ProviderLifecycleOutcome::Duplicate => {
                let committed = commit(Vec::new()).await?;
                (ProviderLifecycleIngressResult::Duplicate, Some(committed))
            }
            ProviderLifecycleOutcome::Rejected(reason) => {
                (ProviderLifecycleIngressResult::Rejected(reason), None)
            }
        };
        drop(current);
        self.cleanup_empty_slot(slot_id, &live).map_err(E::from)?;
        Ok(result)
    }

    pub(crate) async fn release(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        binding_id: &str,
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleUsecaseError> {
        let Some(live) = self.find_slot(slot_id)? else {
            return Ok(ProviderLifecycleIngressResult::Duplicate);
        };
        let mut current = live.lock().await;
        let Some(scope) = current.current_scope().cloned() else {
            drop(current);
            self.cleanup_empty_slot(slot_id, &live)?;
            return Ok(ProviderLifecycleIngressResult::Duplicate);
        };
        let mut candidate = current.clone();
        let outcome = candidate.release(binding_id);
        let result = self
            .persist_outcome(&mut current, candidate, scope, outcome)
            .await;
        drop(current);
        self.cleanup_empty_slot(slot_id, &live)?;
        result
    }

    pub(crate) async fn release_scope(
        &self,
        scope: &ProviderLifecycleScope,
    ) -> Result<usize, ProviderLifecycleUsecaseError> {
        let slots = self
            .slots
            .lock()
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)?
            .iter()
            .map(|(slot_id, live)| (slot_id.clone(), live.clone()))
            .collect::<Vec<_>>();
        let mut released = 0;
        for (slot_id, live) in slots {
            let mut current = live.lock().await;
            let mut candidate = current.clone();
            let Some(outcome) = candidate.release_scope(scope) else {
                continue;
            };
            let result = self
                .persist_outcome(&mut current, candidate, scope.clone(), outcome)
                .await?;
            drop(current);
            self.cleanup_empty_slot(&slot_id, &live)?;
            if result == ProviderLifecycleIngressResult::Applied {
                released += 1;
            }
        }
        if released == 0 {
            let historical = self.events.load_scope(scope).await?;
            let mut active_bindings = HashSet::new();
            for scoped_event in historical {
                let (_, event) = scoped_event.into_parts();
                match event {
                    ProviderLifecycleEvent::BindingArmed { binding_id, .. } => {
                        active_bindings.insert(binding_id);
                    }
                    ProviderLifecycleEvent::BindingExpired { binding_id } => {
                        active_bindings.remove(&binding_id);
                    }
                    _ => {}
                }
            }
            if !active_bindings.is_empty() {
                released = active_bindings.len();
                let mut active_bindings = active_bindings.into_iter().collect::<Vec<_>>();
                active_bindings.sort();
                self.events
                    .append(
                        active_bindings
                            .into_iter()
                            .map(|binding_id| {
                                ScopedProviderLifecycleEvent::new(
                                    scope.clone(),
                                    ProviderLifecycleEvent::BindingExpired { binding_id },
                                )
                            })
                            .collect(),
                    )
                    .await?;
            }
        }
        Ok(released)
    }

    pub async fn active_launch_id(
        &self,
        provider: ProviderKind,
        scope: &ProviderLifecycleScope,
    ) -> Result<Option<ProviderLifecycleSlotId>, ProviderLifecycleUsecaseError> {
        let slots = self
            .slots
            .lock()
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)?
            .iter()
            .map(|(slot_id, live)| (slot_id.clone(), live.clone()))
            .collect::<Vec<_>>();
        let mut matching = None;
        for (slot_id, live) in slots {
            let current = live.lock().await;
            if current.current_scope() != Some(scope)
                || current.current_provider() != Some(provider)
            {
                continue;
            }
            if matching.is_some() {
                return Err(ProviderLifecycleUsecaseError::Corrupt);
            }
            matching = Some(slot_id);
        }
        Ok(matching)
    }

    async fn persist_outcome(
        &self,
        current: &mut ProviderLifecycleSlot,
        candidate: ProviderLifecycleSlot,
        scope: ProviderLifecycleScope,
        outcome: ProviderLifecycleOutcome,
    ) -> Result<ProviderLifecycleIngressResult, ProviderLifecycleUsecaseError> {
        match outcome {
            ProviderLifecycleOutcome::Applied(events) => {
                self.events.append(scoped(scope, events)).await?;
                *current = candidate;
                Ok(ProviderLifecycleIngressResult::Applied)
            }
            ProviderLifecycleOutcome::Duplicate => Ok(ProviderLifecycleIngressResult::Duplicate),
            ProviderLifecycleOutcome::Rejected(reason) => {
                Ok(ProviderLifecycleIngressResult::Rejected(reason))
            }
        }
    }

    fn slot_for_arm(
        &self,
        slot_id: &ProviderLifecycleSlotId,
    ) -> Result<LiveSlot, ProviderLifecycleUsecaseError> {
        let mut slots = self
            .slots
            .lock()
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)?;
        Ok(slots
            .entry(slot_id.clone())
            .or_insert_with(|| {
                Arc::new(AsyncMutex::new(ProviderLifecycleSlot::new(slot_id.clone())))
            })
            .clone())
    }

    fn find_slot(
        &self,
        slot_id: &ProviderLifecycleSlotId,
    ) -> Result<Option<LiveSlot>, ProviderLifecycleUsecaseError> {
        self.slots
            .lock()
            .map(|slots| slots.get(slot_id).cloned())
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)
    }

    fn cleanup_empty_slot(
        &self,
        slot_id: &ProviderLifecycleSlotId,
        live: &LiveSlot,
    ) -> Result<(), ProviderLifecycleUsecaseError> {
        let mut slots = self
            .slots
            .lock()
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)?;
        let Some(registered) = slots.get(slot_id) else {
            return Ok(());
        };
        if !Arc::ptr_eq(registered, live) || Arc::strong_count(live) != 2 {
            return Ok(());
        }
        let Ok(current) = live.try_lock() else {
            return Ok(());
        };
        if current.is_empty() {
            drop(current);
            slots.remove(slot_id);
        }
        Ok(())
    }

    #[cfg(test)]
    fn live_slot_count(&self) -> Result<usize, ProviderLifecycleUsecaseError> {
        self.slots
            .lock()
            .map(|slots| slots.len())
            .map_err(|_| ProviderLifecycleUsecaseError::Corrupt)
    }
}

fn scoped(
    scope: ProviderLifecycleScope,
    events: Vec<ProviderLifecycleEvent>,
) -> Vec<ScopedProviderLifecycleEvent> {
    events
        .into_iter()
        .map(|event| ScopedProviderLifecycleEvent::new(scope.clone(), event))
        .collect()
}

#[cfg(test)]
#[path = "mod_test.rs"]
mod mod_tests;

#[cfg(test)]
pub(crate) mod test_helpers;
