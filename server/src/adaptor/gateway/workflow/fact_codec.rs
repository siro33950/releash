use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::workflow::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NodeFactDecodeError {
    #[error("unknown node fact event type: {0}")]
    UnknownEventType(String),
    #[error("node fact detail does not match event type {event_type}: {reason}")]
    DetailMismatch { event_type: String, reason: String },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRestartCount {
    count: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredArchiveFact {
    archived_at: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRepositoryRootFact {
    repository_root: String,
}

/// 保存した JSON の値を、domain の値にする。
pub(crate) fn workflow_value_from_json(value: serde_json::Value) -> WorkflowValue {
    use serde_json::Value;
    match value {
        Value::Null => WorkflowValue::Null,
        Value::Bool(v) => WorkflowValue::Boolean(v),
        Value::String(v) => WorkflowValue::String(v),
        Value::Array(v) => {
            WorkflowValue::List(v.into_iter().map(workflow_value_from_json).collect())
        }
        Value::Object(v) => WorkflowValue::Object(
            v.into_iter()
                .map(|(k, v)| (k, workflow_value_from_json(v)))
                .collect(),
        ),
        Value::Number(n) => {
            if let Some(v) = n.as_i64() {
                WorkflowValue::Integer(v.into())
            } else if let Some(v) = n.as_u64() {
                WorkflowValue::Integer(v.into())
            } else {
                WorkflowValue::Number(
                    FiniteNumber::new(n.as_f64().expect("JSON number"))
                        .expect("finite JSON number"),
                )
            }
        }
    }
}

/// domain の値を、保存する JSON の値にする。
pub(crate) fn workflow_value_to_json(value: &WorkflowValue) -> serde_json::Value {
    use serde_json::Value;
    match value {
        WorkflowValue::Null => Value::Null,
        WorkflowValue::Boolean(v) => Value::Bool(*v),
        WorkflowValue::String(v) => Value::String(v.clone()),
        WorkflowValue::Integer(n) => n
            .as_i64()
            .map(Value::from)
            .unwrap_or_else(|| Value::from(n.as_u64().expect("unsigned integer"))),
        WorkflowValue::Number(n) => Value::from(n.get()),
        WorkflowValue::List(v) => Value::Array(v.iter().map(workflow_value_to_json).collect()),
        WorkflowValue::Object(v) => Value::Object(
            v.iter()
                .map(|(k, v)| (k.clone(), workflow_value_to_json(v)))
                .collect(),
        ),
    }
}

pub(crate) fn terminal_event_types() -> &'static [&'static str] {
    &["execution_completed"]
}

pub(super) fn started_inheritance(
    inheritance: Option<ConversationInheritance>,
    worktree: Option<IsolatedWorktree>,
) -> ConversationInheritance {
    inheritance.unwrap_or(ConversationInheritance::Never { worktree })
}

pub(crate) fn activity_event_types() -> [&'static str; 3] {
    [
        AGENT_ACTIVITY_OBSERVED_EVENT_TYPE,
        STOP_RECEIVED_EVENT_TYPE,
        event_type(&NodeFact::ResumeRequested),
    ]
}

const PROCESS_EXITED_EVENT_TYPE: &str = "process_exited";
const AGENT_ACTIVITY_OBSERVED_EVENT_TYPE: &str = "agent_activity_observed";
const STOP_RECEIVED_EVENT_TYPE: &str = "stop_received";

/// event_type カラムの値。語彙の正はこの列挙のみが持つ。
pub fn event_type(fact: &NodeFact) -> &'static str {
    match fact {
        NodeFact::Started(_) => "started",
        NodeFact::ItemDefinitionsCreated(_) => "item_definitions_created",
        NodeFact::RepositoryRootObserved(_) => "repository_root_observed",
        NodeFact::SessionAttached(_) => "session_attached",
        NodeFact::SessionInherited(_) => "session_inherited",
        NodeFact::CommandSpawned(_) => "command_spawned",
        NodeFact::ProcessExited(_) => PROCESS_EXITED_EVENT_TYPE,
        NodeFact::RuntimeFailureObserved(_) => "runtime_failure_observed",
        NodeFact::AgentActivityObserved(_) => AGENT_ACTIVITY_OBSERVED_EVENT_TYPE,
        NodeFact::SessionNodeRenamed(_) => "session_node_renamed",
        NodeFact::ProviderSessionTitleObserved(_) => "provider_session_title_observed",
        NodeFact::SubmitReceived(_) => "submit_received",
        NodeFact::StopReceived(_) => STOP_RECEIVED_EVENT_TYPE,
        NodeFact::SessionContinuationAdmitted(_) => "session_continuation_admitted",
        NodeFact::ArtifactProduced(_) => "artifact_produced",
        NodeFact::ApprovalGranted(_) => "approval_granted",
        NodeFact::RetryRequested => "retry_requested",
        NodeFact::AbnormalExitRestartCounted(_) => "abnormal_exit_restart_counted",
        NodeFact::ResumeRequested => "resume_requested",
        NodeFact::StandaloneSessionNodeCompleted => "standalone_session_node_completed",
        NodeFact::ExecutionCompleted => "execution_completed",
        NodeFact::ArchiveRequested(_) => "archive_requested",
        NodeFact::RestoreRequested => "restore_requested",
    }
}

/// detail カラムの JSON。payload を持たない事実は空 object。
pub fn encode_detail(fact: &NodeFact) -> Result<String, serde_json::Error> {
    match fact {
        NodeFact::Started(fact) => serde_json::to_string(fact),
        NodeFact::ItemDefinitionsCreated(records) => serde_json::to_string(records),
        NodeFact::RepositoryRootObserved(root) => {
            serde_json::to_string(&StoredRepositoryRootFact {
                repository_root: root.clone(),
            })
        }
        NodeFact::SessionAttached(fact) => serde_json::to_string(fact),
        NodeFact::SessionInherited(fact) => serde_json::to_string(fact),
        NodeFact::CommandSpawned(fact) => serde_json::to_string(fact),
        NodeFact::ProcessExited(fact) => serde_json::to_string(fact),
        NodeFact::RuntimeFailureObserved(fact) => serde_json::to_string(fact),
        NodeFact::AgentActivityObserved(fact) => serde_json::to_string(fact),
        NodeFact::SessionNodeRenamed(fact) => serde_json::to_string(fact),
        NodeFact::ProviderSessionTitleObserved(fact) => serde_json::to_string(fact),
        NodeFact::SubmitReceived(fact) => serde_json::to_string(fact),
        NodeFact::StopReceived(fact) => serde_json::to_string(fact),
        NodeFact::SessionContinuationAdmitted(fact) => serde_json::to_string(fact),
        NodeFact::ArtifactProduced(fact) => serde_json::to_string(fact),
        NodeFact::ApprovalGranted(fact) => serde_json::to_string(fact),
        NodeFact::ArchiveRequested(fact) => serde_json::to_string(&StoredArchiveFact {
            archived_at: fact.archived_at,
        }),
        NodeFact::ExecutionCompleted
        | NodeFact::StandaloneSessionNodeCompleted
        | NodeFact::RetryRequested
        | NodeFact::ResumeRequested
        | NodeFact::RestoreRequested => Ok("{}".to_string()),
        NodeFact::AbnormalExitRestartCounted(count) => {
            serde_json::to_string(&StoredRestartCount { count: count.get() })
        }
    }
}

/// (event_type, detail) からの復元。
pub fn decode(event_type: &str, detail: &str) -> Result<NodeFact, NodeFactDecodeError> {
    fn parse<T: serde::de::DeserializeOwned>(
        event_type: &str,
        detail: &str,
    ) -> Result<T, NodeFactDecodeError> {
        serde_json::from_str(detail).map_err(|error| NodeFactDecodeError::DetailMismatch {
            event_type: event_type.to_string(),
            reason: error.to_string(),
        })
    }

    /// payload を持たない事実の `detail` 契約は JSON object である
    /// （`encode_detail` は `{}` を書く）。object 以外は破損として拒否する。
    fn empty(event_type: &str, detail: &str) -> Result<(), NodeFactDecodeError> {
        parse::<serde_json::Map<String, serde_json::Value>>(event_type, detail).map(|_| ())
    }

    match event_type {
        "item_definitions_created" => {
            parse(event_type, detail).map(NodeFact::ItemDefinitionsCreated)
        }
        "started" => {
            #[derive(Deserialize)]
            struct LegacyWorktree {
                worktree: Option<IsolatedWorktree>,
                inheritance: Option<serde::de::IgnoredAny>,
            }
            let mut fact: StartedFact = parse(event_type, detail)?;
            let legacy: LegacyWorktree = parse(event_type, detail)?;
            fact.inheritance = started_inheritance(
                legacy.inheritance.map(|_| fact.inheritance),
                legacy.worktree,
            );
            Ok(NodeFact::Started(fact))
        }
        "repository_root_observed" => {
            let fact: StoredRepositoryRootFact = parse(event_type, detail)?;
            if fact.repository_root.trim().is_empty() {
                return Err(NodeFactDecodeError::DetailMismatch {
                    event_type: event_type.into(),
                    reason: "repositoryRoot is required".into(),
                });
            }
            Ok(NodeFact::RepositoryRootObserved(fact.repository_root))
        }
        "session_inherited" => parse(event_type, detail).map(NodeFact::SessionInherited),
        "session_attached" => parse(event_type, detail).map(NodeFact::SessionAttached),
        "command_spawned" => parse(event_type, detail).map(NodeFact::CommandSpawned),
        PROCESS_EXITED_EVENT_TYPE => parse(event_type, detail).map(NodeFact::ProcessExited),
        "runtime_failure_observed" => {
            parse(event_type, detail).map(NodeFact::RuntimeFailureObserved)
        }
        AGENT_ACTIVITY_OBSERVED_EVENT_TYPE => {
            parse(event_type, detail).map(NodeFact::AgentActivityObserved)
        }
        "session_node_renamed" => parse(event_type, detail).map(NodeFact::SessionNodeRenamed),
        "provider_session_title_observed" => {
            parse(event_type, detail).map(NodeFact::ProviderSessionTitleObserved)
        }
        "submit_received" => parse(event_type, detail).map(NodeFact::SubmitReceived),
        STOP_RECEIVED_EVENT_TYPE => parse(event_type, detail).map(NodeFact::StopReceived),
        "session_continuation_admitted" => {
            parse(event_type, detail).map(NodeFact::SessionContinuationAdmitted)
        }
        "artifact_produced" => parse(event_type, detail).map(NodeFact::ArtifactProduced),
        "approval_granted" => parse(event_type, detail).map(NodeFact::ApprovalGranted),
        "abnormal_exit_restart_counted" => {
            let stored: StoredRestartCount = parse(event_type, detail)?;
            crate::domain::workflow::value_objects::AbnormalExitRestartCount::new(stored.count)
                .map(NodeFact::AbnormalExitRestartCounted)
                .ok_or_else(|| NodeFactDecodeError::DetailMismatch {
                    event_type: event_type.into(),
                    reason: format!("invalid restart count: {}", stored.count),
                })
        }
        "retry_requested" => empty(event_type, detail).map(|()| NodeFact::RetryRequested),
        "resume_requested" => empty(event_type, detail).map(|()| NodeFact::ResumeRequested),
        "standalone_session_node_completed" => {
            empty(event_type, detail).map(|()| NodeFact::StandaloneSessionNodeCompleted)
        }
        "execution_completed" => empty(event_type, detail).map(|()| NodeFact::ExecutionCompleted),
        "archive_requested" => {
            empty(event_type, detail)?;
            parse::<StoredArchiveFact>(event_type, detail).map(|fact| {
                NodeFact::ArchiveRequested(ArchiveRequestedFact {
                    archived_at: fact.archived_at,
                })
            })
        }
        "restore_requested" => empty(event_type, detail).map(|()| NodeFact::RestoreRequested),
        other => Err(NodeFactDecodeError::UnknownEventType(other.to_string())),
    }
}

use crate::domain::workflow::value_objects::ConversationInheritance;

#[derive(Serialize, Deserialize)]
#[serde(remote = "ConversationInheritance", rename_all = "snake_case")]
enum StoredInheritance {
    Never {
        worktree: Option<IsolatedWorktree>,
    },
    Fresh {
        worktree: Option<IsolatedWorktree>,
    },
    Successor {
        #[serde(with = "stored_node_id")]
        source: NodeExecutionId,
        worktree: Option<IsolatedWorktree>,
    },
}

mod stored_node_id {
    use super::*;
    pub(super) fn serialize<S: serde::Serializer>(
        id: &NodeExecutionId,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        s.serialize_str(id.as_str())
    }
    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<NodeExecutionId, D::Error> {
        NodeExecutionId::new(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "StartedFact")]
#[serde(rename_all = "camelCase")]
struct StartedFactDetail {
    #[serde(with = "node_definition_id_serde")]
    pub definition_id: NodeDefinitionId,
    #[serde(default, with = "StoredInheritance")]
    pub inheritance: crate::domain::workflow::value_objects::ConversationInheritance,
    /// 実行木上の親参照。root の started のみ None。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub parent: Option<ExecutionParentRef>,
    /// root の started のみが持つ、木の実行構成。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub root: Option<Box<TreeRootFact>>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ExecutionTreeLaunch")]
#[serde(rename_all = "snake_case")]
enum ExecutionTreeLaunchDetail {
    Workflow,
    Session,
}

#[derive(Serialize)]
#[serde(remote = "TreeRootFact")]
#[serde(rename_all = "camelCase")]
struct TreeRootFactDetail {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub repository_root: Option<String>,
    /// workspace の同定子。terminal surface の owner 鍵になるため、呼び出し側が
    /// 指定した値を保持し、worktree_path から復元時に導出しない。
    pub workspace_identity: String,
    /// 実行木が所属する worktree の正規化済みパス。
    pub worktree_path: String,
    pub request: String,
    #[serde(with = "workflow_definition_snapshot_serde")]
    pub definition: Option<ResolvedWorkflowDefinition>,
    #[serde(default)]
    pub workflow_name: String,
    pub launched_as: ExecutionTreeLaunch,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionInheritedFact", rename_all = "camelCase")]
struct SessionInheritedFactDetail {
    session_id: String,
    #[serde(with = "stored_node_id")]
    source: NodeExecutionId,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionAttachedFact")]
#[serde(rename_all = "camelCase")]
struct SessionAttachedFactDetail {
    pub session_id: String,
    /// provider CLI 側の session 識別子（実世界突合の鍵）。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provider_session_id: Option<String>,
    /// 会話の正本（provider transcript）への参照。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub transcript_ref: Option<String>,
    /// attach 時に初回指示の送信が受理済みか（workflow の子 node のみ真になりうる）。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub initial_instruction_admitted: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionContinuationAdmittedFact")]
#[serde(rename_all = "camelCase")]
struct SessionContinuationAdmittedFactDetail {
    pub session_id: String,
    /// 続行指示の識別子。同じ識別子の再送を session 側で拒む鍵。
    pub request_id: String,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "CommandSpawnedFact")]
#[serde(rename_all = "camelCase")]
struct CommandSpawnedFactDetail {
    pub display_command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProcessExitedFact")]
#[serde(rename_all = "camelCase")]
struct ProcessExitedFactDetail {
    /// OS の exit code。reconciliation の突合で喪失を発見した場合は None。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub exit_code: Option<i32>,
    /// 正常終了した command の結果 summary（出力本体は store が所有）。
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub result_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub failure_kind: Option<NodeExecutionFailureKind>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "RuntimeFailureObservedFact")]
#[serde(rename_all = "camelCase")]
struct RuntimeFailureObservedFactDetail {
    pub reason: String,
    pub failure_kind: NodeExecutionFailureKind,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "AgentSessionActivity")]
#[serde(rename_all = "snake_case")]
enum AgentSessionActivityDetail {
    Working,
    AwaitingAnswer,
    AwaitingInstruction,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "AgentActivityObservedFact")]
#[serde(rename_all = "camelCase")]
struct AgentActivityObservedFactDetail {
    pub activity: AgentSessionActivity,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SessionNodeRenamedFact")]
struct SessionNodeRenamedFactDetail {
    pub name: String,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ProviderSessionTitleObservedFact")]
struct ProviderSessionTitleObservedFactDetail {
    pub title: String,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "SubmitReceivedFact")]
#[serde(rename_all = "camelCase")]
struct SubmitReceivedFactDetail {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub request_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "StopReceivedFact")]
#[serde(rename_all = "camelCase")]
struct StopReceivedFactDetail {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub result_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub token_usage: Option<TokenUsage>,
    #[serde(default)]
    pub activity_after_stop: AgentSessionActivity,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ArtifactProducedFact")]
#[serde(rename_all = "camelCase")]
struct ArtifactProducedFactDetail {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub contract: Option<String>,
    #[serde(with = "workflow_value_serde")]
    pub value: WorkflowValue,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub request_id: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ApprovalGrantedFact")]
#[serde(rename_all = "camelCase")]
struct ApprovalGrantedFactDetail {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub comment: Option<String>,
}

macro_rules! payload_serde {
    ($payload:ty, $detail:ident) => {
        impl Serialize for $payload {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                $detail::serialize(self, serializer)
            }
        }
        impl<'de> Deserialize<'de> for $payload {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                $detail::deserialize(deserializer)
            }
        }
    };
}
payload_serde!(StartedFact, StartedFactDetail);
payload_serde!(ExecutionTreeLaunch, ExecutionTreeLaunchDetail);
impl Serialize for TreeRootFact {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        TreeRootFactDetail::serialize(self, serializer)
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RootRecord {
    #[serde(default)]
    repository_root: Option<String>,
    workspace_identity: String,
    worktree_path: String,
    request: String,
    #[serde(default)]
    workflow_name: String,
    definition: Box<serde_json::value::RawValue>,
    launched_as: ExecutionTreeLaunch,
}

impl RootRecord {
    pub(super) fn restore(self) -> Result<TreeRootFact, String> {
        use crate::domain::workflow::{NodeDefinitionId, ResolvedWorkflowDefinition};
        let definition = match self.launched_as {
            ExecutionTreeLaunch::Workflow => {
                let mut deserializer = serde_json::Deserializer::from_str(self.definition.get());
                workflow_definition_snapshot_serde::deserialize(&mut deserializer)
                    .map_err(|e| e.to_string())?
            }
            ExecutionTreeLaunch::Session => {
                #[derive(Deserialize)]
                struct Snapshot {
                    nodes: [Node; 1],
                }
                #[derive(Deserialize)]
                struct Node {
                    id: NodeDefinitionId,
                    kind: Kind,
                }
                #[derive(Deserialize)]
                struct Kind {
                    session: Session,
                }
                #[derive(Deserialize)]
                struct Session {
                    provider: String,
                }
                let Snapshot { nodes: [node] } =
                    serde_json::from_str(self.definition.get()).map_err(|e| e.to_string())?;
                let provider = super::schema::provider_kind(&node.kind.session.provider)
                    .ok_or("invalid session provider")?;
                Some(ResolvedWorkflowDefinition::single_session(
                    node.id, provider,
                ))
            }
        };
        Ok(self.into_root(definition))
    }
    pub(super) fn into_root(
        self,
        definition: Option<crate::domain::workflow::ResolvedWorkflowDefinition>,
    ) -> TreeRootFact {
        TreeRootFact {
            repository_root: self.repository_root,
            workspace_identity: self.workspace_identity,
            worktree_path: self.worktree_path,
            request: self.request,
            workflow_name: self.workflow_name,
            definition,
            launched_as: self.launched_as,
        }
    }
}

impl<'de> Deserialize<'de> for TreeRootFact {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let record = RootRecord::deserialize(deserializer)?;
        let mut root = record.restore().map_err(serde::de::Error::custom)?;
        if root.workflow_name.is_empty() {
            root.workflow_name = root
                .definition
                .as_ref()
                .map(|definition| definition.name().to_string())
                .unwrap_or_default();
        }
        Ok(root)
    }
}
payload_serde!(ConversationInheritance, StoredInheritance);
payload_serde!(SessionInheritedFact, SessionInheritedFactDetail);
payload_serde!(SessionAttachedFact, SessionAttachedFactDetail);
payload_serde!(
    SessionContinuationAdmittedFact,
    SessionContinuationAdmittedFactDetail
);
payload_serde!(CommandSpawnedFact, CommandSpawnedFactDetail);
payload_serde!(ProcessExitedFact, ProcessExitedFactDetail);
payload_serde!(RuntimeFailureObservedFact, RuntimeFailureObservedFactDetail);
payload_serde!(AgentSessionActivity, AgentSessionActivityDetail);
payload_serde!(AgentActivityObservedFact, AgentActivityObservedFactDetail);
payload_serde!(SessionNodeRenamedFact, SessionNodeRenamedFactDetail);
payload_serde!(
    ProviderSessionTitleObservedFact,
    ProviderSessionTitleObservedFactDetail
);
payload_serde!(SubmitReceivedFact, SubmitReceivedFactDetail);
payload_serde!(StopReceivedFact, StopReceivedFactDetail);
payload_serde!(ArtifactProducedFact, ArtifactProducedFactDetail);
payload_serde!(ApprovalGrantedFact, ApprovalGrantedFactDetail);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ItemDefinitionRecord", rename_all = "camelCase")]
struct StoredItemDefinitionRecord {
    #[serde(with = "node_definition_id_serde")]
    id: NodeDefinitionId,
    #[serde(with = "node_definition_id_serde")]
    source: NodeDefinitionId,
    child_index: usize,
    item_index: usize,
}
payload_serde!(ItemDefinitionRecord, StoredItemDefinitionRecord);

mod node_definition_id_serde {
    use serde::{Deserializer, Serializer};

    use super::NodeDefinitionId;

    pub(super) fn serialize<S>(id: &NodeDefinitionId, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(id.as_str())
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<NodeDefinitionId, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        NodeDefinitionId::new(value).map_err(serde::de::Error::custom)
    }
}

mod workflow_value_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{workflow_value_from_json, workflow_value_to_json, WorkflowValue};

    pub(super) fn serialize<S>(value: &WorkflowValue, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        workflow_value_to_json(value).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<WorkflowValue, D::Error>
    where
        D: Deserializer<'de>,
    {
        serde_json::Value::deserialize(deserializer).map(workflow_value_from_json)
    }
}

use std::collections::BTreeMap;
#[derive(Serialize, Deserialize)]
#[serde(
    remote = "ResolvedNodeDefinition",
    rename_all = "camelCase",
    deny_unknown_fields
)]
struct StoredResolvedNodeDefinition {
    id: NodeDefinitionId,
    name: String,
    source: Option<NodeDefinitionId>,
    kind: ResolvedNodeKind,
    input: Vec<InputParam>,
}
payload_serde!(ResolvedNodeDefinition, StoredResolvedNodeDefinition);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedNodeKind", rename_all = "camelCase")]
enum StoredResolvedNodeKind {
    Command {
        #[serde(flatten)]
        spec: CommandSpec,
        artifact: Option<String>,
    },
    Session {
        #[serde(flatten, deserialize_with = "deserialize_stored_session")]
        spec: SessionSpec,
        artifact: Option<String>,
    },
    Fanout(ResolvedFanoutSpec),
    Sequence(ResolvedSequenceSpec),
}
payload_serde!(ResolvedNodeKind, StoredResolvedNodeKind);

fn deserialize_stored_session<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<SessionSpec, D::Error> {
    let fields = serde_json::Value::deserialize(deserializer)?;
    SessionSpec::deserialize(fields).map_err(serde::de::Error::custom)
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedFanoutSpec", rename_all = "camelCase")]
struct StoredResolvedFanoutSpec {
    children: Vec<ResolvedFanoutChild>,
}
payload_serde!(ResolvedFanoutSpec, StoredResolvedFanoutSpec);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedFanoutChild", rename_all = "camelCase")]
struct StoredResolvedFanoutChild {
    node: NodeDefinitionId,
    name: String,
    inputs: Vec<(String, ResolvedInputSource)>,
    each: Option<InputParameterRef>,
    options: PlacementOptions,
}
payload_serde!(ResolvedFanoutChild, StoredResolvedFanoutChild);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedSequenceSpec", rename_all = "camelCase")]
struct StoredResolvedSequenceSpec {
    children: Vec<ResolvedSequenceChild>,
}
payload_serde!(ResolvedSequenceSpec, StoredResolvedSequenceSpec);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedSequenceChild", rename_all = "camelCase")]
struct StoredResolvedSequenceChild {
    node: NodeDefinitionId,
    name: String,
    inputs: Vec<(String, ResolvedInputSource)>,
    next: ResolvedNext,
    loop_guard: Option<ResolvedLoopGuard>,
    placement: CallPlacement,
}
payload_serde!(ResolvedSequenceChild, StoredResolvedSequenceChild);
#[derive(Serialize, Deserialize)]
#[serde(remote = "CallPlacement", rename_all = "camelCase")]
struct StoredCallPlacement {
    options: PlacementOptions,
    #[serde(with = "stored_session_lifetime")]
    lifetime: crate::domain::workflow::SessionLifetime,
}
payload_serde!(CallPlacement, StoredCallPlacement);
#[derive(Serialize, Deserialize)]
#[serde(remote = "PlacementOptions", rename_all = "camelCase")]
struct StoredPlacementOptions {
    approval: bool,
    isolated: bool,
}
payload_serde!(PlacementOptions, StoredPlacementOptions);

/// 保存する呼び出しの扱いの、会話を引き継ぐ範囲。定義に書く文字列（`SessionLifetime::as_str`）で保存する。
mod stored_session_lifetime {
    use crate::domain::workflow::SessionLifetime;

    pub(super) fn serialize<S: serde::Serializer>(
        lifetime: &SessionLifetime,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(lifetime.as_str())
    }

    pub(super) fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<SessionLifetime, D::Error> {
        <String as serde::Deserialize>::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedInputSource", rename_all = "camelCase")]
enum StoredResolvedInputSource {
    Request {
        field_path: FieldPath,
    },
    Item {
        field_path: FieldPath,
    },
    ParentParameter {
        parameter: String,
        field_path: FieldPath,
    },
    NodeArtifact {
        node: NodeDefinitionId,
        field_path: FieldPath,
    },
}
payload_serde!(ResolvedInputSource, StoredResolvedInputSource);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedTarget", rename_all = "camelCase")]
enum StoredResolvedTarget {
    Node(NodeDefinitionId),
    Exit,
}
payload_serde!(ResolvedTarget, StoredResolvedTarget);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedNext", rename_all = "camelCase")]
enum StoredResolvedNext {
    To(ResolvedTarget),
    Check {
        field: FieldPath,
        pass: ResolvedTarget,
        fail: ResolvedTarget,
    },
    Match {
        field: FieldPath,
        cases: BTreeMap<String, ResolvedTarget>,
        default: ResolvedTarget,
    },
}
payload_serde!(ResolvedNext, StoredResolvedNext);
#[derive(Serialize, Deserialize)]
#[serde(remote = "ResolvedLoopGuard", rename_all = "camelCase")]
struct StoredResolvedLoopGuard {
    max_iterations: std::num::NonZeroU32,
    on_exhausted: ResolvedTarget,
}
payload_serde!(ResolvedLoopGuard, StoredResolvedLoopGuard);
payload_serde!(NodeDefinitionId, node_definition_id_serde);
payload_serde!(WorkflowValue, workflow_value_serde);

impl Serialize for FieldPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.segments().serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for FieldPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<String>::deserialize(deserializer).map(FieldPath::new)
    }
}
pub(super) mod workflow_definition_snapshot_serde {
    use serde::{Deserializer, Serializer};

    use super::{
        BTreeMap, NodeDefinitionId, ResolvedNodeDefinition, ResolvedWorkflowDefinition, SchemaDef,
    };
    use serde::{Deserialize, Serialize};
    #[derive(Serialize)]
    struct SnapshotRef<'a> {
        name: &'a str,
        description: &'a str,
        schemas: &'a BTreeMap<String, SchemaDef>,
        nodes: Vec<&'a ResolvedNodeDefinition>,
        entry: &'a NodeDefinitionId,
        prompts_fixed: bool,
    }
    #[derive(Deserialize)]
    struct Snapshot {
        name: String,
        description: String,
        schemas: BTreeMap<String, SchemaDef>,
        nodes: Vec<ResolvedNodeDefinition>,
        entry: NodeDefinitionId,
        #[serde(default)]
        prompts_fixed: bool,
    }

    pub(super) fn serialize<S>(
        definition: &Option<ResolvedWorkflowDefinition>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        definition
            .as_ref()
            .map(|workflow| SnapshotRef {
                name: workflow.name(),
                description: workflow.description(),
                schemas: workflow.schemas(),
                nodes: workflow.nodes(),
                entry: workflow.entry(),
                prompts_fixed: workflow.prompts_fixed(),
            })
            .serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D>(
        deserializer: D,
    ) -> Result<Option<ResolvedWorkflowDefinition>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Option::<Snapshot>::deserialize(deserializer)?
            .map(|snapshot| {
                ResolvedWorkflowDefinition::restore(
                    snapshot.name,
                    snapshot.description,
                    snapshot.schemas,
                    snapshot.nodes,
                    snapshot.entry,
                    snapshot.prompts_fixed,
                )
            })
            .transpose()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[path = "fact_codec_test.rs"]
mod fact_codec_tests;

#[derive(Serialize, Deserialize)]
#[serde(remote = "IsolatedWorktree")]
struct IsolatedWorktreeDetail {
    branch: String,
    path: String,
}
payload_serde!(IsolatedWorktree, IsolatedWorktreeDetail);
