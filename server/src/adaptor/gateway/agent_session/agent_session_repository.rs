use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use super::session_facts::{read_session_context, read_session_records, SessionLocation};
use crate::adaptor::gateway::local_event_store::writer::PreparedNodeEvent;
use crate::adaptor::gateway::local_event_store::LocalEventStore;
use crate::adaptor::gateway::local_event_store::{node_events, reader};
use crate::adaptor::gateway::workflow::{fact_codec, fact_log, stored_definition};
use crate::domain::agent_session::aggregates::AgentSessionTreeLocation;
use crate::domain::agent_session::aggregates::{
    AgentSession, AgentSessionLifecycleEvent, AgentSessionRemovalAuthorization,
};
use crate::domain::agent_session::repository::{
    AgentSessionRepository, AgentSessionRepositoryError, VersionedAgentSession,
};
use crate::domain::agent_session::services::SessionExecutionContext;
use crate::domain::agent_session::{AcceptedActivityObservation, SessionActivityRecording};
use crate::domain::agent_session::{
    AgentSessionHistoryGatewayError, AgentSessionOwnershipQuery, ProviderSessionOwnership,
    ProviderSessionOwnershipClaimOutcome, ProviderSessionOwnershipEvent,
};
use crate::domain::local_event::{
    AgentSessionRemovalMutation, CommitBatchError, CommitIdentity, CommitOperationKind,
    ExpectedStreamHead, IdempotencyBinding, LoadStreamRequest, LocalAtomicBatch, LocalDomainEvent,
    LocalEventQuery, LocalEventQueryResult, LocalEventTransactionRepository, LocalStateMutation,
    ProviderSessionOwnershipProjectionRecord, Revision, RevisionGuard, SessionProjectionMutation,
    SessionProjectionRecord, StreamId, StreamVersion, UncommittedDomainEvent,
};
use crate::domain::provider_lifecycle::{
    ProviderKind, ProviderLifecycleEvent, ScopedProviderLifecycleEvent,
};
use crate::domain::workflow::{
    AgentActivityObservedFact, ExecutionTreeLaunch, NodeFact, NodeFactRecord, ProcessExitedFact,
    ProviderSessionTitleObservedFact, SessionAttachedFact, SessionContinuationAdmittedFact,
    SessionExecutionTreeRootFacts, SessionNodeRenamedFact,
};
use crate::usecase::provider_lifecycle::ProviderSessionStartTransaction;

#[derive(Clone)]
struct TitleSessionTree {
    facts: crate::domain::agent_session::services::TreeSessionFacts,
    locations: BTreeMap<String, (SessionLocation, i64)>,
    candidates: Vec<VersionedAgentSession>,
}
type TitleSessionCache = BTreeMap<String, (i64, Option<TitleSessionTree>)>;

/// 統一 Node 事実ログを正とする AgentSession repository。
///
/// session の永続状態（生成・provider 参照・lifecycle・archive）は実行木の
/// 事実（node_events）として記録され、読み出しは行の走査による導出。
/// provider session の所有権（ownership）と provider lifecycle は従来の
/// commit 機構のまま（実世界突合の材料としてスコープ外で存続）。
pub struct LocalAgentSessionRepository {
    title_sessions: tokio::sync::Mutex<TitleSessionCache>,
    repository: Arc<dyn LocalEventTransactionRepository>,
    installation_id: String,
    store: Arc<LocalEventStore>,
}

pub(super) fn map_commit_batch_error(error: CommitBatchError) -> AgentSessionRepositoryError {
    match error {
        CommitBatchError::StreamHeadConflict { .. } | CommitBatchError::TreeHeadConflict => {
            AgentSessionRepositoryError::Conflict
        }
        error => AgentSessionRepositoryError::Store(error.into()),
    }
}

impl LocalAgentSessionRepository {
    pub fn new(store: Arc<LocalEventStore>) -> Self {
        let repository: Arc<dyn LocalEventTransactionRepository> = store.clone();
        let installation_id = store.installation_id().to_string();
        Self {
            title_sessions: Default::default(),
            repository,
            installation_id,
            store,
        }
    }

    #[cfg(feature = "test-support")]
    pub async fn cached_title_head_only(&self, tree_id: &str) -> bool {
        matches!(
            self.title_sessions.lock().await.get(tree_id),
            Some((_, None))
        )
    }

    async fn refresh_title_sessions(
        backend: &fact_log::FactLogReadBackend,
        tree_id: &str,
        previous: Option<TitleSessionTree>,
        rows: Vec<node_events::NodeEventRow>,
    ) -> Result<Option<TitleSessionTree>, AgentSessionRepositoryError> {
        let mut tree = previous.unwrap_or_else(|| TitleSessionTree {
            facts: crate::domain::agent_session::services::TreeSessionFacts::new(tree_id),
            locations: BTreeMap::new(),
            candidates: Vec::new(),
        });
        for record in super::session_facts::decode_session_rows(rows)? {
            tree.facts
                .push(&record)
                .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
            if record.meta.kind == crate::domain::workflow::NodeKindName::Session {
                tree.locations.insert(
                    record.meta.node_execution_id.to_string(),
                    (SessionLocation::from_meta(&record.meta), record.seq),
                );
            }
        }
        tree.candidates.clear();
        for (id, view) in tree.facts.views() {
            if view.is_open() && view.provider_session_id().is_some() {
                let node = tree
                    .facts
                    .connections()
                    .current_node(&id)
                    .ok_or(AgentSessionRepositoryError::Corrupt)?;
                let (location, seq) = tree
                    .locations
                    .get(node.as_str())
                    .ok_or(AgentSessionRepositoryError::Corrupt)?;
                let context = read_session_context(backend, location).await?;
                tree.candidates
                    .push(restore_session_view(&id, &tree.facts, &context, *seq)?);
            }
        }

        Ok((!tree.candidates.is_empty()).then_some(tree))
    }

    async fn locate(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionLocation>, AgentSessionRepositoryError> {
        super::session_facts::locate_session(
            &fact_log::FactLogReadBackend::Live(self.store.clone()),
            session_id,
        )
        .await
        .map_err(Into::into)
    }

    async fn recording_location(
        &self,
        location: &AgentSessionTreeLocation,
    ) -> Result<SessionLocation, AgentSessionRepositoryError> {
        let node_id = location.node_execution_id().to_owned();
        let row = self
            .store
            .submit_query(move |connection| {
                node_events::latest_row_for_node_with_event_types(
                    connection,
                    &node_id,
                    &["started"],
                )
                .map_err(|error| reader::storage_unavailable(&error))
            })
            .await
            .map_err(fact_log::FactReadError::Query)?
            .filter(|row| row.tree_id == location.tree_id())
            .ok_or(AgentSessionRepositoryError::Conflict)?;
        let meta =
            fact_log::node_meta_from_row(&row).map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        Ok(SessionLocation::from_meta(&meta))
    }

    fn session_event_rows(
        &self,
        location: &SessionLocation,
        session_id: &str,
        session: &AgentSession,
        events: &[AgentSessionLifecycleEvent],
    ) -> Result<Vec<PreparedNodeEvent>, AgentSessionRepositoryError> {
        let meta = location.meta();
        let timestamp_ms = now_ms();
        let mut rows = Vec::new();
        for event in events {
            let fact = match event {
                AgentSessionLifecycleEvent::Created { .. } => {
                    // 生成の事実は create 経路が root started として追記済み。
                    continue;
                }
                AgentSessionLifecycleEvent::ProviderSessionAssociated {
                    provider_session_id,
                    transcript_ref,
                } => NodeFact::SessionAttached(SessionAttachedFact {
                    session_id: session_id.to_string(),
                    provider_session_id: Some(provider_session_id.clone()),
                    transcript_ref: transcript_ref.clone(),
                    initial_instruction_admitted: session.initial_instruction_admitted(),
                }),
                AgentSessionLifecycleEvent::InitialInstructionAdmitted => {
                    NodeFact::SessionAttached(SessionAttachedFact {
                        session_id: session_id.to_string(),
                        provider_session_id: session.provider_session_id().map(str::to_string),
                        transcript_ref: session.transcript_ref().map(str::to_string),
                        initial_instruction_admitted: true,
                    })
                }
                AgentSessionLifecycleEvent::ContinuationAdmitted { request_id } => {
                    NodeFact::SessionContinuationAdmitted(SessionContinuationAdmittedFact {
                        session_id: session_id.to_string(),
                        request_id: request_id.clone(),
                    })
                }
                AgentSessionLifecycleEvent::ProcessExited { last_exit_abnormal } => {
                    NodeFact::ProcessExited(ProcessExitedFact {
                        exit_code: if *last_exit_abnormal {
                            session.last_exit_code()
                        } else {
                            Some(0)
                        },
                        result_summary: None,
                        failure_reason: last_exit_abnormal
                            .then(|| "provider process exited abnormally".to_string()),
                        failure_kind: None,
                    })
                }
                AgentSessionLifecycleEvent::Resumed => NodeFact::ResumeRequested,
                AgentSessionLifecycleEvent::SessionNodeRenamed { name } => {
                    NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                        name: name.as_str().to_string(),
                    })
                }
                AgentSessionLifecycleEvent::ProviderSessionTitleObserved { title } => {
                    NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                        title: title.as_str().to_string(),
                    })
                }
            };
            let pending = fact_log::pending_single_fact(&meta, &fact, timestamp_ms)
                .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
            rows.push(PreparedNodeEvent {
                row: pending.row,
                timestamp_ms: pending.timestamp_ms,
                expect_tree_absent: false,
            });
        }
        Ok(rows)
    }

    async fn derive_session(
        &self,
        session_id: &str,
        location: &SessionLocation,
        records: &[NodeFactRecord],
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        let backend = fact_log::FactLogReadBackend::Live(self.store.clone());
        let context = read_session_context(&backend, location)
            .await
            .map_err(AgentSessionRepositoryError::from)?;
        derive_session(session_id, location, &context, records)
    }

    /// archive からの復帰は restore_requested として記録する（Resumed の既定は
    /// resume_requested のため、呼び出し前の lifecycle で分岐する）。
    async fn commit_provider_batch(
        &self,
        session_id: &str,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        ownership: Option<OwnershipClaim>,
        node_events: Vec<PreparedNodeEvent>,
        caller_request_id: &str,
        operation: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        if lifecycle_events.is_empty() && ownership.is_none() && node_events.is_empty() {
            return Ok(());
        }
        let occurred_at_ms = now_ms();
        let mut events = Vec::new();
        let mut expected_heads = Vec::new();
        let mut mutations = Vec::new();
        if let Some(claim) = ownership {
            expected_heads.push(ExpectedStreamHead {
                stream_id: claim.stream.clone(),
                expected: stream_version(claim.previous_revision)?,
            });
            events.extend(
                claim
                    .events
                    .into_iter()
                    .map(|event| UncommittedDomainEvent {
                        stream_id: claim.stream.clone(),
                        event: LocalDomainEvent::ProviderSessionOwnership(event),
                        occurred_at_ms,
                    }),
            );
            mutations.push(LocalStateMutation::SessionProjection(
                SessionProjectionMutation {
                    session_id: claim.key,
                    projection: SessionProjectionRecord::ProviderSessionOwnership(claim.record),
                    expected: if claim.previous_revision == 0 {
                        RevisionGuard::Absent
                    } else {
                        RevisionGuard::Expected(revision(claim.previous_revision)?)
                    },
                    revision: revision(claim.next_revision)?,
                },
            ));
        }
        for scoped in lifecycle_events {
            let (scope, event) = scoped.into_parts();
            if scope.agent_session_id() != session_id {
                return Err(AgentSessionRepositoryError::InvalidRequest);
            }
            let stream_id = StreamId::provider_lifecycle(scope.agent_session_id())
                .map_err(|_| AgentSessionRepositoryError::InvalidRequest)?;
            if !expected_heads
                .iter()
                .any(|expected| expected.stream_id == stream_id)
            {
                let head = self
                    .repository
                    .load_stream(LoadStreamRequest {
                        stream_id: stream_id.clone(),
                        after: None,
                        limit: 1,
                    })
                    .await
                    .map_err(AgentSessionRepositoryError::from)?
                    .head;
                expected_heads.push(ExpectedStreamHead {
                    stream_id: stream_id.clone(),
                    expected: head,
                });
            }
            events.push(UncommittedDomainEvent {
                stream_id,
                event: LocalDomainEvent::ProviderLifecycle(event),
                occurred_at_ms,
            });
        }
        let (commit_id, payload_hash) = commit_identity(
            self.repository.as_ref(),
            caller_request_id,
            &events,
            &mutations,
            &node_events,
        )?;
        let batch = LocalAtomicBatch {
            commit_id,
            idempotency: IdempotencyBinding {
                installation_id: self.installation_id.clone(),
                operation_kind: CommitOperationKind::UserMutation,
                idempotency_key: format!("agent-session.{operation}.{caller_request_id}"),
                payload_hash,
            },
            expected_heads,
            events,
            state_mutations: mutations,
        };
        self.store
            .commit_batch_with_node_events(batch, node_events)
            .await
            .map(|_| ())
            .map_err(map_commit_batch_error)
    }

    async fn claim_ownership(
        &self,
        session: &AgentSession,
        provider_session_id: &str,
    ) -> Result<Option<OwnershipClaim>, AgentSessionRepositoryError> {
        let key = ownership_storage_key(session.provider(), provider_session_id);
        let (mut ownership, previous_revision) = self
            .load_ownership(&key, session.provider(), provider_session_id)
            .await?;
        let outcome = ownership.claim(session.id()).map_err(|owned| {
            AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                agent_session_id: owned.agent_session_id,
            }
        })?;
        let events = match outcome {
            ProviderSessionOwnershipClaimOutcome::AlreadyClaimed => return Ok(None),
            ProviderSessionOwnershipClaimOutcome::Claimed => ownership.take_uncommitted_events(),
        };
        let next_revision = previous_revision
            .checked_add(
                u64::try_from(events.len()).map_err(|_| AgentSessionRepositoryError::Corrupt)?,
            )
            .ok_or(AgentSessionRepositoryError::Corrupt)?;
        Ok(Some(OwnershipClaim {
            key,
            stream: ownership_stream(session.provider(), provider_session_id)?,
            record: ProviderSessionOwnershipProjectionRecord {
                provider: provider_record(session.provider()),
                provider_session_id: provider_session_id.to_string(),
                agent_session_id: Some(session.id().to_string()),
            },
            events,
            previous_revision,
            next_revision,
        }))
    }
}

struct OwnershipClaim {
    key: String,
    stream: StreamId,
    record: ProviderSessionOwnershipProjectionRecord,
    events: Vec<ProviderSessionOwnershipEvent>,
    previous_revision: u64,
    next_revision: u64,
}

#[async_trait::async_trait]
impl AgentSessionRepository for LocalAgentSessionRepository {
    async fn create(
        &self,
        session: AgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        self.create_with_lifecycle_events(session, Vec::new(), caller_request_id)
            .await
    }

    async fn create_with_lifecycle_events(
        &self,
        mut session: AgentSession,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        if caller_request_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let domain_events = session.take_uncommitted_events();
        if !matches!(
            domain_events.as_slice(),
            [AgentSessionLifecycleEvent::Created { .. }]
                | [
                    AgentSessionLifecycleEvent::Created { .. },
                    AgentSessionLifecycleEvent::InitialInstructionAdmitted
                ]
        ) {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        if session.tree_location().launched_as() == ExecutionTreeLaunch::Session {
            if let Some(location) = self.locate(session.id()).await? {
                let expected_id = crate::domain::agent_session::launch_resource_id(
                    "agent-session",
                    caller_request_id,
                )
                .ok_or(AgentSessionRepositoryError::InvalidRequest)?;
                if session.id() != expected_id {
                    return Err(AgentSessionRepositoryError::Conflict);
                }
                let records = read_session_records(
                    &fact_log::FactLogReadBackend::Live(self.store.clone()),
                    &location,
                )
                .await
                .map_err(AgentSessionRepositoryError::from)?;
                let existing = self
                    .derive_session(session.id(), &location, &records)
                    .await?;
                if existing.session().workspace() != session.workspace()
                    || existing.session().worktree_path() != session.worktree_path()
                    || existing.session().provider() != session.provider()
                    || existing.session().tree_location() != session.tree_location()
                {
                    return Err(AgentSessionRepositoryError::Conflict);
                }
                let rearm_request_id = format!(
                    "{caller_request_id}.rearm.{}",
                    lifecycle_binding_identity(&lifecycle_events)
                );
                self.commit_provider_batch(
                    session.id(),
                    lifecycle_events,
                    None,
                    Vec::new(),
                    &rearm_request_id,
                    "rearm",
                )
                .await?;
                return Ok(existing);
            }
        }
        if session.tree_location().launched_as() == ExecutionTreeLaunch::Workflow {
            let lifecycle_stream = StreamId::provider_lifecycle(session.id())
                .map_err(|_| AgentSessionRepositoryError::InvalidRequest)?;
            let persisted = self
                .repository
                .load_stream(LoadStreamRequest {
                    stream_id: lifecycle_stream,
                    after: None,
                    limit: 1,
                })
                .await
                .map_err(AgentSessionRepositoryError::from)?
                .head
                .value()
                > 0;
            if persisted {
                let existing = if let Some(location) = self.locate(session.id()).await? {
                    let records = read_session_records(
                        &fact_log::FactLogReadBackend::Live(self.store.clone()),
                        &location,
                    )
                    .await
                    .map_err(AgentSessionRepositoryError::from)?;
                    let existing = self
                        .derive_session(session.id(), &location, &records)
                        .await?;
                    if existing.session().workspace() != session.workspace()
                        || existing.session().worktree_path() != session.worktree_path()
                        || existing.session().provider() != session.provider()
                        || existing.session().tree_location() != session.tree_location()
                    {
                        return Err(AgentSessionRepositoryError::Conflict);
                    }
                    Some(existing)
                } else {
                    None
                };
                let rearm_request_id = format!(
                    "{caller_request_id}.rearm.{}",
                    lifecycle_binding_identity(&lifecycle_events)
                );
                self.commit_provider_batch(
                    session.id(),
                    lifecycle_events,
                    None,
                    Vec::new(),
                    &rearm_request_id,
                    "rearm",
                )
                .await?;
                return Ok(existing.unwrap_or_else(|| VersionedAgentSession::restored(session, 1)));
            }
        }
        let mut node_events = Vec::new();
        if session.tree_location().launched_as() == ExecutionTreeLaunch::Session {
            let root_facts = SessionExecutionTreeRootFacts::new(
                session.id(),
                crate::domain::workflow::NodeDefinitionIdSource::next_id(
                    &crate::adaptor::gateway::workflow::runtime_command_gateway::NodeDefinitionIds,
                ),
                session.workspace().as_str(),
                session.worktree_path(),
                session.provider(),
                crate::adaptor::gateway::repository::worktree::find_main_repo_path(
                    session.worktree_path(),
                )
                .map_err(|error| AgentSessionRepositoryError::Store(error.into()))?,
            )
            .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
            for (index, (meta, fact)) in root_facts.into_facts().into_iter().enumerate() {
                let pending = fact_log::pending_single_fact(&meta, &fact, now_ms())
                    .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
                node_events.push(PreparedNodeEvent {
                    row: pending.row,
                    timestamp_ms: pending.timestamp_ms,
                    expect_tree_absent: index == 0,
                });
            }
        }
        self.commit_provider_batch(
            session.id(),
            lifecycle_events,
            None,
            node_events,
            caller_request_id,
            "create",
        )
        .await?;
        Ok(VersionedAgentSession::restored(session, 1))
    }

    async fn find(
        &self,
        session_id: &str,
    ) -> Result<Option<VersionedAgentSession>, AgentSessionRepositoryError> {
        if session_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let Some(location) = self.locate(session_id).await? else {
            return Ok(None);
        };
        let records = read_session_records(
            &fact_log::FactLogReadBackend::Live(self.store.clone()),
            &location,
        )
        .await
        .map_err(AgentSessionRepositoryError::from)?;
        self.derive_session(session_id, &location, &records)
            .await
            .map(Some)
    }

    async fn find_for_activity(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionActivityRecording>, AgentSessionRepositoryError> {
        if session_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let Some(location) = self.locate(session_id).await? else {
            return Ok(None);
        };
        let backend = fact_log::FactLogReadBackend::Live(self.store.clone());
        let node_id = location.node_execution_id.to_string();
        let (root, mut rows) = backend
            .run_indexed(move |connection| {
                let root = node_events::first_row_of_tree(connection, &location.tree_id)
                    .map_err(|error| reader::storage_unavailable(&error))?;
                let mut rows = Vec::new();
                for kind in fact_codec::activity_event_types() {
                    if let Some(row) = node_events::latest_row_for_node_with_event_types(
                        connection,
                        &node_id,
                        &[kind],
                    )
                    .map_err(|error| reader::storage_unavailable(&error))?
                    {
                        rows.push(row);
                    }
                }
                Ok((root, rows))
            })
            .await?;
        let root = root.ok_or(AgentSessionRepositoryError::Corrupt)?;
        let header = stored_definition::read_tree_header(&root.detail)
            .map_err(|_| AgentSessionRepositoryError::Corrupt)?
            .ok_or(AgentSessionRepositoryError::Corrupt)?;
        let target = AgentSessionTreeLocation::for_agent_session(
            root.tree_id,
            location.node_execution_id.to_string(),
            header.launched_as,
            session_id,
        )
        .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        rows.sort_by_key(|row| row.seq);
        let records = super::session_facts::decode_session_rows(rows)?;
        Ok(Some(SessionActivityRecording::restore(
            session_id.to_owned(),
            target,
            crate::domain::workspace_tree::WorkspaceIdentity::new(header.workspace_identity),
            records.iter().map(|record| &record.fact),
        )))
    }

    async fn list_open_for_provider_session_title(
        &self,
    ) -> Result<Vec<VersionedAgentSession>, AgentSessionRepositoryError> {
        let backend = fact_log::FactLogReadBackend::Live(self.store.clone());
        let mut cache = self.title_sessions.lock().await;
        let heads = backend
            .run_indexed(|connection| {
                node_events::provider_session_tree_heads(connection)
                    .map_err(|error| reader::storage_unavailable(&error))
            })
            .await?;
        let mut changes = BTreeMap::new();
        let mut unchanged = Vec::new();
        for (tree_id, head) in heads {
            let (after, previous) = cache
                .get(&tree_id)
                .map_or((0, None), |(seq, tree)| (*seq, tree.as_ref()));
            if after == head {
                unchanged.push((tree_id, head));
                continue;
            }
            let id = tree_id.clone();
            let rebuild = after > 0 && previous.is_none();
            let rows = backend
                .run_indexed(move |connection| {
                    let read = |from| {
                        node_events::title_session_delta(connection, &id, from, head)
                            .map_err(|error| reader::storage_unavailable(&error))
                    };
                    let rows = read(after)?;
                    if rebuild && !rows.is_empty() {
                        read(0)
                    } else {
                        Ok(rows)
                    }
                })
                .await?;
            if rows.is_empty() {
                unchanged.push((tree_id, head));
                continue;
            }
            match Self::refresh_title_sessions(&backend, &tree_id, previous.cloned(), rows).await {
                Ok(current) => {
                    changes.insert(tree_id, (head, current));
                }
                Err(AgentSessionRepositoryError::Corrupt) => {
                    log::warn!("corrupt provider session title records for {tree_id}")
                }
                Err(error) => return Err(error),
            }
        }
        for (tree_id, head) in unchanged {
            if let Some((_, tree)) = cache.remove(&tree_id) {
                changes.insert(tree_id, (head, tree));
            }
        }
        *cache = changes;
        let mut sessions: Vec<_> = cache
            .values()
            .filter_map(|(_, tree)| tree.as_ref())
            .flat_map(|tree| tree.candidates.iter().cloned())
            .collect();
        sessions.sort_by(|left, right| left.session().id().cmp(right.session().id()));
        Ok(sessions)
    }

    async fn save(
        &self,
        session: VersionedAgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        self.commit_session_started(session, Vec::new(), caller_request_id)
            .await
    }

    async fn save_activity(
        &self,
        observation: AcceptedActivityObservation,
        caller_request_id: &str,
    ) -> Result<SessionActivityRecording, AgentSessionRepositoryError> {
        if caller_request_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let location = self.recording_location(observation.location()).await?;
        let fact = NodeFact::AgentActivityObserved(AgentActivityObservedFact {
            activity: observation.activity(),
        });
        let pending = fact_log::pending_single_fact(&location.meta(), &fact, now_ms())
            .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        self.commit_provider_batch(
            observation.agent_session_id(),
            vec![],
            None,
            vec![PreparedNodeEvent {
                row: pending.row,
                timestamp_ms: pending.timestamp_ms,
                expect_tree_absent: false,
            }],
            caller_request_id,
            "activity",
        )
        .await?;
        Ok(SessionActivityRecording::restore(
            observation.agent_session_id().to_owned(),
            observation.location().clone(),
            observation.workspace().clone(),
            [&fact],
        ))
    }

    async fn save_provider_session_title(
        &self,
        session: VersionedAgentSession,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        if caller_request_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let previous_revision = session.revision();
        let mut session = session.into_session();
        let pending = session.take_uncommitted_events();
        if !matches!(
            pending.as_slice(),
            [AgentSessionLifecycleEvent::ProviderSessionTitleObserved { .. }]
        ) {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let location = self.recording_location(session.tree_location()).await?;
        let rows = self.session_event_rows(&location, session.id(), &session, &pending)?;
        self.commit_provider_batch(
            session.id(),
            Vec::new(),
            None,
            rows,
            caller_request_id,
            "provider-title",
        )
        .await?;
        Ok(VersionedAgentSession::restored(
            session,
            previous_revision.saturating_add(1),
        ))
    }

    async fn remove(
        &self,
        session: VersionedAgentSession,
        _authorization: AgentSessionRemovalAuthorization,
        caller_request_id: &str,
    ) -> Result<(), AgentSessionRepositoryError> {
        if caller_request_id.trim().is_empty() || !session.session().uncommitted_events().is_empty()
        {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let session = session.into_session();
        if session.tree_location().launched_as() == ExecutionTreeLaunch::Workflow {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let tree_id = session.tree_location().tree_id().to_string();
        let mut removal = AgentSessionRemovalMutation {
            node_event_tree_id: tree_id,
            ownership_projection_id: None,
            ownership_stream: None,
            ownership_expected: None,
        };
        // 所有権の解放（provider session を他 session が取り込めるように）。
        if let Some(provider_session_id) = session.provider_session_id() {
            let ownership_key = ownership_storage_key(session.provider(), provider_session_id);
            let (ownership, ownership_revision) = self
                .load_ownership(&ownership_key, session.provider(), provider_session_id)
                .await?;
            if ownership.agent_session_id() == Some(session.id()) {
                removal.ownership_projection_id = Some(ownership_key);
                removal.ownership_stream =
                    Some(ownership_stream(session.provider(), provider_session_id)?);
                removal.ownership_expected = Some(revision(ownership_revision)?);
            }
        }
        let mutations = vec![LocalStateMutation::AgentSessionRemoval(removal)];
        let (commit_id, payload_hash) = commit_identity(
            self.repository.as_ref(),
            caller_request_id,
            &[],
            &mutations,
            &[],
        )?;
        let batch = LocalAtomicBatch {
            commit_id,
            idempotency: IdempotencyBinding {
                installation_id: self.installation_id.clone(),
                operation_kind: CommitOperationKind::UserMutation,
                idempotency_key: format!("agent-session.remove.{caller_request_id}"),
                payload_hash,
            },
            expected_heads: Vec::new(),
            events: Vec::new(),
            state_mutations: mutations,
        };
        self.repository
            .commit_batch(batch)
            .await
            .map(|_| ())
            .map_err(map_commit_batch_error)
    }
}

#[async_trait::async_trait]
impl ProviderSessionStartTransaction for LocalAgentSessionRepository {
    async fn commit_session_started(
        &self,
        session: VersionedAgentSession,
        lifecycle_events: Vec<ScopedProviderLifecycleEvent>,
        caller_request_id: &str,
    ) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
        if caller_request_id.trim().is_empty() {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let previous_revision = session.revision();
        let mut session = session.into_session();
        let pending = session.take_uncommitted_events();
        if (pending.is_empty() && lifecycle_events.is_empty())
            || pending
                .iter()
                .any(|event| matches!(event, AgentSessionLifecycleEvent::Created { .. }))
        {
            return Err(AgentSessionRepositoryError::InvalidRequest);
        }
        let location = self.recording_location(session.tree_location()).await?;
        // 会話 ID の関連付けを保存する前に所有を求める。同じ AgentSession が所有していれば所有の記録は足さない。
        let associated_provider_session_id = pending.iter().find_map(|event| match event {
            AgentSessionLifecycleEvent::ProviderSessionAssociated {
                provider_session_id,
                ..
            } => Some(provider_session_id.clone()),
            _ => None,
        });
        let ownership = match &associated_provider_session_id {
            Some(provider_session_id) => {
                self.claim_ownership(&session, provider_session_id).await?
            }
            None => None,
        };
        let commit_result = self
            .commit_provider_batch(
                session.id(),
                lifecycle_events,
                ownership,
                self.session_event_rows(&location, session.id(), &session, &pending)?,
                caller_request_id,
                "save",
            )
            .await;
        if let Err(error) = commit_result {
            // CAS 敗北は勝者を読み直し、所有者付きの決定的な拒否として返す。
            if matches!(error, AgentSessionRepositoryError::Conflict) {
                if let Some(provider_session_id) = &associated_provider_session_id {
                    let (current, _) = self
                        .load_ownership(
                            &ownership_storage_key(session.provider(), provider_session_id),
                            session.provider(),
                            provider_session_id,
                        )
                        .await?;
                    if let Some(owner) = current.agent_session_id() {
                        if owner != session.id() {
                            return Err(AgentSessionRepositoryError::ProviderSessionAlreadyOwned {
                                agent_session_id: owner.to_string(),
                            });
                        }
                    }
                }
            }
            return Err(error);
        }
        let revision_value = previous_revision.saturating_add(
            u64::try_from(pending.len()).map_err(|_| AgentSessionRepositoryError::Corrupt)?,
        );
        Ok(VersionedAgentSession::restored(session, revision_value))
    }
}

#[async_trait::async_trait]
impl AgentSessionOwnershipQuery for LocalAgentSessionRepository {
    async fn is_owned(
        &self,
        provider: ProviderKind,
        provider_session_id: &str,
    ) -> Result<bool, AgentSessionHistoryGatewayError> {
        if provider_session_id.trim().is_empty() {
            return Err(AgentSessionHistoryGatewayError::InvalidRequest);
        }
        self.load_ownership(
            &ownership_storage_key(provider, provider_session_id),
            provider,
            provider_session_id,
        )
        .await
        .map(|(ownership, _)| ownership.agent_session_id().is_some())
        .map_err(map_ownership_error)
    }
}

pub(super) fn map_ownership_error(
    error: AgentSessionRepositoryError,
) -> AgentSessionHistoryGatewayError {
    match error {
        AgentSessionRepositoryError::InvalidRequest => {
            AgentSessionHistoryGatewayError::InvalidRequest
        }
        AgentSessionRepositoryError::Corrupt => AgentSessionHistoryGatewayError::Corrupt,
        AgentSessionRepositoryError::Unavailable => {
            AgentSessionHistoryGatewayError::Technical(crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::Transient,
                message: "agent session storage is unavailable".into(),
            })
        }
        AgentSessionRepositoryError::Conflict => AgentSessionHistoryGatewayError::Conflict,
        AgentSessionRepositoryError::ProviderSessionAlreadyOwned { agent_session_id } => {
            AgentSessionHistoryGatewayError::ProviderSessionAlreadyOwned { agent_session_id }
        }
        AgentSessionRepositoryError::Store(failure) => {
            AgentSessionHistoryGatewayError::Store(failure)
        }
    }
}

impl LocalAgentSessionRepository {
    async fn load_ownership(
        &self,
        storage_key: &str,
        provider: ProviderKind,
        provider_session_id: &str,
    ) -> Result<(ProviderSessionOwnership, u64), AgentSessionRepositoryError> {
        let result = self
            .repository
            .query(LocalEventQuery::SessionProjectionByIdentity {
                session_id: storage_key.to_string(),
            })
            .await
            .map_err(AgentSessionRepositoryError::from)?;
        let LocalEventQueryResult::SessionProjectionByIdentity(view) = result else {
            return Err(AgentSessionRepositoryError::Corrupt);
        };
        let Some(view) = view else {
            return ProviderSessionOwnership::restore(provider, provider_session_id, None)
                .map(|ownership| (ownership, 0))
                .map_err(|_| AgentSessionRepositoryError::Corrupt);
        };
        let SessionProjectionRecord::ProviderSessionOwnership(projection) = view.projection else {
            return Err(AgentSessionRepositoryError::Corrupt);
        };
        if projection.provider != provider_record(provider)
            || projection.provider_session_id != provider_session_id
        {
            return Err(AgentSessionRepositoryError::Corrupt);
        }
        let ownership = ProviderSessionOwnership::restore(
            provider,
            provider_session_id,
            projection.agent_session_id.as_deref(),
        )
        .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        let revision = u64::try_from(view.revision.value())
            .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        Ok((ownership, revision))
    }
}

/// 事実行列から AgentSession を導出する。
fn derive_session(
    session_id: &str,
    location: &SessionLocation,
    context: &SessionExecutionContext,
    records: &[NodeFactRecord],
) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
    let facts = super::session_facts::session_facts(&location.tree_id, records)?;
    restore_session_view(
        session_id,
        &facts,
        context,
        records.last().map_or(0, |record| record.seq),
    )
}

fn restore_session_view(
    session_id: &str,
    facts: &crate::domain::agent_session::services::TreeSessionFacts,
    context: &SessionExecutionContext,
    revision: i64,
) -> Result<VersionedAgentSession, AgentSessionRepositoryError> {
    let fields = facts
        .session_fields(session_id, context)
        .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    let session =
        AgentSession::restore(fields).map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    let revision = u64::try_from(revision).map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    Ok(VersionedAgentSession::restored(session, revision))
}

fn ownership_storage_key(provider: ProviderKind, provider_session_id: &str) -> String {
    let digest = Sha256::digest(provider_session_id.as_bytes());
    format!(
        "provider-session-ownership:{}:{}",
        provider_label(provider),
        hex::encode(digest)
    )
}

fn ownership_stream(
    provider: ProviderKind,
    provider_session_id: &str,
) -> Result<StreamId, AgentSessionRepositoryError> {
    let digest = Sha256::digest(provider_session_id.as_bytes());
    StreamId::provider_session_ownership(provider_label(provider), &hex::encode(digest))
        .map_err(|_| AgentSessionRepositoryError::Corrupt)
}

fn provider_record(
    provider: ProviderKind,
) -> crate::domain::local_event::AgentSessionProviderRecord {
    match provider {
        ProviderKind::Claude => crate::domain::local_event::AgentSessionProviderRecord::Claude,
        ProviderKind::Codex => crate::domain::local_event::AgentSessionProviderRecord::Codex,
    }
}

fn provider_label(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Claude => "claude",
        ProviderKind::Codex => "codex",
    }
}

fn revision(value: u64) -> Result<Revision, AgentSessionRepositoryError> {
    let value = i64::try_from(value).map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    Revision::new(value).map_err(|_| AgentSessionRepositoryError::Corrupt)
}

fn stream_version(value: u64) -> Result<StreamVersion, AgentSessionRepositoryError> {
    let value = i64::try_from(value).map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    StreamVersion::new(value).map_err(|_| AgentSessionRepositoryError::Corrupt)
}

fn lifecycle_binding_identity(events: &[ScopedProviderLifecycleEvent]) -> String {
    let mut material = Vec::new();
    for scoped in events {
        let (_, event) = scoped.clone().into_parts();
        let binding_id = match event {
            ProviderLifecycleEvent::BindingArmed { binding_id, .. }
            | ProviderLifecycleEvent::SessionAssociated { binding_id, .. }
            | ProviderLifecycleEvent::TranscriptAssociated { binding_id, .. }
            | ProviderLifecycleEvent::StopObserved { binding_id }
            | ProviderLifecycleEvent::StopFailed { binding_id, .. }
            | ProviderLifecycleEvent::LifecycleUnavailable { binding_id, .. }
            | ProviderLifecycleEvent::BindingExpired { binding_id } => binding_id,
        };
        material.extend_from_slice(&(binding_id.len() as u64).to_be_bytes());
        material.extend_from_slice(binding_id.as_bytes());
    }
    hex::encode(Sha256::digest(material))
}

fn commit_identity(
    repository: &dyn LocalEventTransactionRepository,
    caller_request_id: &str,
    events: &[UncommittedDomainEvent],
    mutations: &[LocalStateMutation],
    node_events: &[PreparedNodeEvent],
) -> Result<(CommitIdentity, [u8; 32]), AgentSessionRepositoryError> {
    let mut canonical = repository
        .canonical_event_batch_identity_v1(events)
        .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    for mutation in mutations {
        let identity = repository
            .canonical_mutation_identity_v1(mutation)
            .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
        canonical.extend_from_slice(&(identity.len() as u64).to_be_bytes());
        canonical.extend_from_slice(&identity);
    }
    for event in node_events {
        for value in [
            event.row.tree_id.as_bytes(),
            event.row.node_execution_id.as_bytes(),
            event
                .row
                .parent_id
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
            event.row.node_name.as_bytes(),
            event.row.kind.as_bytes(),
            event.row.event_type.as_bytes(),
            event.row.detail.as_bytes(),
        ] {
            canonical.extend_from_slice(&(value.len() as u64).to_be_bytes());
            canonical.extend_from_slice(value);
        }
        canonical.extend_from_slice(&event.row.attempt.to_be_bytes());
        canonical.push(u8::from(event.expect_tree_absent));
    }
    let payload_hash: [u8; 32] = Sha256::digest(&canonical).into();
    let identity: [u8; 32] = Sha256::digest(
        [
            b"agent-session/v1\0".as_slice(),
            caller_request_id.as_bytes(),
            b"\0",
            canonical.as_slice(),
        ]
        .concat(),
    )
    .into();
    let commit_id = CommitIdentity::parse(&hex::encode(identity))
        .map_err(|_| AgentSessionRepositoryError::Corrupt)?;
    Ok((commit_id, payload_hash))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
#[path = "agent_session_repository_test.rs"]
mod agent_session_repository_tests;
