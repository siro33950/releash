use super::*;
use crate::domain::workflow::contract as workflow_contract;
use crate::domain::workflow::services::prompt_composition::delegate_continuation_instruction;
use crate::domain::workflow::services::secret_masker;
use crate::domain::workflow::services::{prompt_composition, reference};
use crate::domain::workflow::{
    ContractValidationResult, IsolatedWorktree, NodeExecutionFailureKind, NodeExecutionId,
    NodeProcessPresence, ResolvedWorkflowDefinition, RuntimeFailureObservedFact, SessionSpec,
    WorkflowError, WorkflowFacetContents, WorkflowValue,
};

/// delegate の子の結果を、親の Session へ渡す内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegateContinuation {
    /// 結果を受け取る親の Session の ID。
    pub session_id: String,
    /// 親の Session に渡す続きの指示。
    pub instruction: String,
}

/// 起動の再試行で、失敗した NodeExecution をどう起動し直すか。
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "再試行の結果はスタブが定める値の型で返す"
)]
pub enum StartupRetryRestart {
    /// 起動し直さない。
    NotRestarted,
    /// 専用の worktree を持つ合成子を、子の起動の準備からやり直す。
    PrepareComposite(CompositePreparation),
    /// 葉を新しい attempt に置き換えて起動し直す。
    Restarted(RestartedNodeAttempt),
}

/// Node を起動する前に、その Node の worktree をどう用意するか。
#[derive(Debug, Clone, PartialEq)]
pub enum NodeWorktreePreparation {
    /// 今は起動の準備をしない Node である。
    Skip,
    /// 親の worktree をそのまま使う。
    Inherited,
    /// 専用の worktree `worktree` を、親の worktree `parent_worktree_path` から分けて用意する。
    Isolated {
        worktree: IsolatedWorktree,
        parent_worktree_path: String,
    },
}

/// 前進が返した起動のうち、準備してから起動するもの。
#[derive(Debug, Clone, PartialEq)]
pub enum NodePreparation {
    /// 葉を起動する。
    Leaf(LeafStart),
    /// 専用の worktree を持つ合成子の、子の起動を準備する。
    Composite(CompositePreparation),
}

impl NodePreparation {
    /// 準備する NodeExecution の ID。
    pub fn node_execution_id(&self) -> &NodeExecutionId {
        match self {
            Self::Leaf(leaf) => &leaf.node_execution_id,
            Self::Composite(composite) => &composite.node_execution_id,
        }
    }
}

impl NodeStart {
    /// 前進が返した起動 `starts` を、準備してから起動するものと、親の Session へ渡す delegate の結果に分ける。
    ///
    /// どちらも `starts` の並びを保つ。
    pub fn partition(starts: Vec<NodeStart>) -> (Vec<NodePreparation>, Vec<DelegateInjection>) {
        let mut preparations = Vec::new();
        let mut injections = Vec::new();
        for start in starts {
            match start {
                NodeStart::Leaf(leaf) => preparations.push(NodePreparation::Leaf(leaf)),
                NodeStart::PrepareComposite(composite) => {
                    preparations.push(NodePreparation::Composite(composite))
                }
                NodeStart::InjectDelegate(injection) => injections.push(injection),
            }
        }
        (preparations, injections)
    }
}

/// 葉の NodeExecution を起動する内容。
#[derive(Debug, Clone, PartialEq)]
pub enum LeafLaunch {
    /// Command を起動する。
    Command {
        /// Command を動かす worktree の path。
        worktree_path: String,
        /// 入力パラメータの参照を埋めた Command。
        command: String,
        /// 定義の `env` を解決した環境変数。
        definition_env: Vec<(String, String)>,
        /// 起動する NodeExecution の attempt。
        attempt: u32,
        /// Node が出す Artifact の契約。
        contract: Option<String>,
    },
    /// この葉は起動せず、値を Node の失敗として記録する。
    ///
    /// ほかの葉の起動は続ける。
    FailNode(WorkflowError),
    /// Session を起動する。
    Session {
        /// Session の定義。
        spec: SessionSpec,
        /// Session が作業する worktree の path。
        worktree_path: String,
        /// Session に最初に渡す指示。
        initial_instruction: String,
    },
}

/// 葉を起動する内容を決められなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafLaunchRejection {
    /// 起動する Node `node_name` が workflow 定義に無い。
    Undefined { node_name: String },
    /// 起動する worktree の path を決められない。
    WorktreeUnavailable,
    /// Command として起動する Node `node_name` が Command の定義でない。
    NotCommand { node_name: String },
    /// Session として起動する Node `node_name` が Session の定義でない。
    NotSessionNode { node_name: String },
    /// Session に最初に渡す指示を作れない。値はその失敗の文言。
    InitialInstruction(String),
}

impl std::fmt::Display for LeafLaunchRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undefined { node_name } => write!(f, "node '{node_name}' is undefined"),
            Self::WorktreeUnavailable => f.write_str("execution worktree is unavailable"),
            Self::NotCommand { node_name } => write!(f, "node '{node_name}' is not a command"),
            Self::NotSessionNode { node_name } => {
                write!(f, "Node '{node_name}' is not a Session Node")
            }
            Self::InitialInstruction(reason) => f.write_str(reason),
        }
    }
}

impl From<LeafLaunchRejection> for WorkflowError {
    /// worktree を決められない、Command の定義でないときは `InvalidState`、
    /// 定義が正しくないときは `Validation` にする。文言は [`LeafLaunchRejection`] の表示である。
    fn from(rejection: LeafLaunchRejection) -> Self {
        match rejection {
            LeafLaunchRejection::WorktreeUnavailable | LeafLaunchRejection::NotCommand { .. } => {
                Self::invalid_state(rejection.to_string())
            }
            LeafLaunchRejection::Undefined { .. }
            | LeafLaunchRejection::NotSessionNode { .. }
            | LeafLaunchRejection::InitialInstruction(_) => Self::validation(rejection.to_string()),
        }
    }
}

/// Submit で受け取った成果。値は契約で検証し、秘密を伏せた後のものである。
///
/// [`SubmittedOutput::validate`] だけが作り、検証に使った定義の ID を持つ。
#[derive(Debug, Clone, PartialEq)]
pub struct SubmittedOutput {
    definition_id: NodeDefinitionId,
    contract: String,
    artifact: WorkflowValue,
    result: Option<String>,
}

impl SubmittedOutput {
    /// 定義 `definition_id` の Node に提出された成果 `value` を、Contract `contract` で検証し、
    /// 秘密の値 `secrets` を伏せた成果にする。
    ///
    /// 先に、提出された Contract が定義の宣言と合うかを `workflow` で確かめ、合わなければ
    /// `ResolvedWorkflowDefinition::check_artifact_contract` の失敗をそのまま返す。
    /// 次に、秘密を伏せた値を `workflow` の schema で検証する。Contract の schema が無いか、
    /// 値が schema を満たさないときは、その違反を `WorkflowError` にして失敗する。
    pub fn validate(
        workflow: &ResolvedWorkflowDefinition,
        definition_id: &NodeDefinitionId,
        contract: String,
        value: WorkflowValue,
        secrets: &[String],
    ) -> Result<Self, WorkflowError> {
        workflow.check_artifact_contract(definition_id, &contract)?;
        let redacted = secret_masker::mask_sensitive_artifact(&contract, value, secrets);
        match workflow_contract::validate_artifact_value(workflow.schemas(), &contract, redacted) {
            ContractValidationResult::Valid { artifact, result } => Ok(Self {
                definition_id: definition_id.clone(),
                contract,
                artifact,
                result,
            }),
            ContractValidationResult::Invalid(violation) => Err(violation.into()),
        }
    }
}

/// Submit を受け付けた結果。
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedSubmission {
    /// 記録する事実。Submit、成果、完了の握手の順に並ぶ。
    pub facts: Vec<PendingNodeFact>,
    /// 完了の握手による実行木の前進。握手をしないときと、握手で前進しないときは持たない。
    pub advance: Option<ExecutionAdvanceDecision>,
}

impl ProviderStopRejection {
    /// 実行木 `tree_id` の NodeExecution `node_execution_id` への、AgentSession `agent_session_id` の
    /// Stop を受け付けなかった失敗にする。
    ///
    /// NodeExecution が無いとき、AgentSession が NodeExecution の持ち主でないときは
    /// `WorkflowError::InvalidState`、それ以外は元の失敗をそのまま返す。
    pub fn into_workflow_error(
        self,
        tree_id: &str,
        node_execution_id: &NodeExecutionId,
        agent_session_id: &str,
    ) -> WorkflowError {
        match self {
            Self::NodeExecutionNotFound => WorkflowError::invalid_state(format!(
                "node execution '{node_execution_id}' is not part of workflow '{tree_id}'"
            )),
            Self::SessionDoesNotOwnAttempt => WorkflowError::invalid_state(format!(
                "AgentSession '{agent_session_id}' does not own node execution '{node_execution_id}'"
            )),
            Self::Workflow(error) => error,
        }
    }
}

/// サーバの起動時の続きで、途切れた前進を 1 つ進めた結果。
#[derive(Debug, Clone, PartialEq)]
pub enum ReconciliationStep {
    /// 専用の worktree を持つ合成子なので、前進を適用せず、子の起動の準備に回す。
    PrepareComposite(CompositePreparation),
    /// 前進を適用した。
    Applied(AppliedAdvance),
}

impl ExecutionTree {
    /// 開始した実行木が進んでいることを確かめる。
    ///
    /// 進まない実行木では `WorkflowError::InvalidState`
    /// （`execution tree '<実行木の ID>' is not active`）で失敗する。
    pub fn ensure_active(&self) -> Result<(), WorkflowError> {
        if !self.is_active() {
            return Err(WorkflowError::invalid_state(format!(
                "execution tree '{}' is not active",
                self.runtime.id
            )));
        }
        Ok(())
    }

    /// 版を読んだときの実行木 `before` から作ったこの候補を、遷移の結果 `outcome` と事実 `facts` とともに
    /// 記録してよいかを決め、記録した後に止める Session を返す。
    ///
    /// 遷移を適用した（`TransitionOutcome::Applied`）のに状態が `before` から変わらず、事実があるときは
    /// 記録できず、`WorkflowError::InvalidState`
    /// （`invalid control-plane transaction preparation: EventWithoutStateChange`）で失敗する。
    /// 止める Session は [`Self::newly_terminal_sessions_since`] が返すものである。
    pub fn admit_recorded_transition(
        &self,
        before: &ExecutionTree,
        outcome: &TransitionOutcome,
        facts: &[PendingNodeFact],
    ) -> Result<Vec<NewlyTerminalSession>, WorkflowError> {
        if before == self && *outcome == TransitionOutcome::Applied && !facts.is_empty() {
            return Err(WorkflowError::invalid_state(
                "invalid control-plane transaction preparation: EventWithoutStateChange",
            ));
        }
        Ok(self.newly_terminal_sessions_since(before))
    }

    /// Session を接続している NodeExecution の ID と、その Session の ID を、NodeExecution の並びで返す。
    pub fn attached_sessions(&self) -> impl Iterator<Item = (&NodeExecutionId, &str)> {
        self.node_executions.iter().filter_map(|node| {
            node.session_id
                .as_deref()
                .map(|session_id| (&node.id, session_id))
        })
    }

    /// NodeExecution `node_execution_id` の、利用者による再実行で、在るかを確かめる worktree の path を返す。
    ///
    /// `presence` は、その NodeExecution の process の有無である。終わっていない Command で
    /// process が無いものでなければ `WorkflowError::InvalidState`
    /// （`Only an unfinished Command without a process can be retried`）、worktree の path を
    /// 決められないときは `WorkflowError::InvalidState`（`execution worktree is unavailable`）で失敗する。
    pub fn retry_worktree_path(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
    ) -> Result<&str, WorkflowError> {
        if !self
            .node_execution(node_execution_id)
            .is_some_and(|node| node.can_retry(presence))
        {
            return Err(WorkflowError::invalid_state(
                "Only an unfinished Command without a process can be retried",
            ));
        }
        self.execution_worktree_path(node_execution_id)
            .ok_or_else(|| WorkflowError::invalid_state("execution worktree is unavailable"))
    }

    /// NodeExecution `node_execution_id` の、利用者による再実行を受け付けるかを決める。
    ///
    /// `presence` は、その NodeExecution の process の有無、`worktree_exists` は
    /// [`Self::retry_worktree_path`] が返した worktree が在るかである。
    /// `retry_worktree_path` が受け付けないときは、その失敗をそのまま返す。
    /// worktree が無ければ `WorkflowError::InvalidState`（`execution worktree does not exist`）で失敗する。
    pub fn admit_retry(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
        worktree_exists: bool,
    ) -> Result<(), WorkflowError> {
        self.retry_worktree_path(node_execution_id, presence)?;
        if !worktree_exists {
            return Err(WorkflowError::invalid_state(
                "execution worktree does not exist",
            ));
        }
        Ok(())
    }

    /// 利用者の再実行か Resume で、NodeExecution `node_execution_id` を新しい attempt
    /// `new_node_execution_id` に置き換える。
    ///
    /// 置き換えられない NodeExecution は `WorkflowError::InvalidState`
    /// （`node execution '<ID>' is not retryable`）で失敗する。事実を作れないときは
    /// `restart_node_attempt_at` の失敗をそのまま返す。
    pub fn restart_attempt(
        &mut self,
        node_execution_id: &NodeExecutionId,
        new_node_execution_id: NodeExecutionId,
        timestamp: f64,
    ) -> Result<RestartedNodeAttempt, WorkflowError> {
        self.restart_node_attempt_at(node_execution_id, new_node_execution_id, timestamp)?
            .ok_or_else(|| {
                WorkflowError::invalid_state(format!(
                    "node execution '{node_execution_id}' is not retryable"
                ))
            })
    }

    /// NodeExecution `node_execution_id` への Submit と、成果 `output` を受け付ける。
    ///
    /// Submit の合図を受け付けず、成果も無いときは None を返す。成果があれば成果の事実を足す。
    /// Submit の合図を受け付けたときと、delegate の親のときは、続けて完了の握手をする。
    /// 提出先の表示名 `node_name`、attempt、Session は成果の事実に使う。
    /// 成果が提出先の NodeExecution の定義とは別の定義で検証されたものなら、何も変えずに
    /// `WorkflowError::InvalidState`（`submitted output was validated for node definition '<成果の定義の ID>',
    /// but node execution '<node_execution_id>' runs node definition '<提出先の定義の ID>'`）で失敗する。
    /// ほかの失敗は `record_node_submit`、`apply_submitted_output`、`apply_node_completion_handshake` の
    /// 失敗をそのまま返す。
    #[allow(clippy::too_many_arguments)]
    pub fn accept_submission(
        &mut self,
        node_execution_id: &NodeExecutionId,
        node_name: String,
        attempt: u32,
        session_id: Option<String>,
        output: Option<SubmittedOutput>,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<Option<AppliedSubmission>, WorkflowError> {
        if let (Some(output), Some(node)) = (&output, self.node_execution(node_execution_id)) {
            if output.definition_id != node.definition_id {
                return Err(WorkflowError::invalid_state(format!(
                    "submitted output was validated for node definition '{}', but node execution '{node_execution_id}' runs node definition '{}'",
                    output.definition_id, node.definition_id
                )));
            }
        }
        let submit_fact = self.record_node_submit(node_execution_id, timestamp)?;
        let submit_signal_applied = submit_fact.is_some();
        if !submit_signal_applied && output.is_none() {
            return Ok(None);
        }
        let mut facts = Vec::from_iter(submit_fact);
        if let Some(output) = output {
            facts.push(self.apply_submitted_output(
                node_name,
                node_execution_id,
                attempt,
                session_id,
                output.contract,
                output.artifact,
                output.result,
                timestamp,
            )?);
        }
        let advance = if submit_signal_applied || self.is_delegate_parent(node_execution_id) {
            let applied = self.apply_node_completion_handshake(
                node_execution_id,
                new_id,
                new_definition_id,
                timestamp,
            )?;
            facts.extend(applied.facts);
            applied.advance
        } else {
            None
        };
        Ok(Some(AppliedSubmission { facts, advance }))
    }

    /// Command の NodeExecution `node_execution_id` の process を今起動してよいかを決める。
    ///
    /// `presence` は、その NodeExecution の process の有無である。
    /// Node の process を起動できる状態で、process がまだ動いていないときだけ起動してよい。
    pub fn admits_command_start(
        &self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
    ) -> bool {
        self.can_start_node_process(node_execution_id) && presence != NodeProcessPresence::Live
    }

    /// 葉 `leaf` を今起動してよいかを決め、Command か Session として起動する内容を返す。
    ///
    /// Node の定義は実行木が持つ workflow 定義から、Session の facet の中身は `facets` から引く。
    /// `Err` は、まとめて起動する葉すべての起動を中断する失敗である。
    /// [`LeafLaunch::FailNode`] は、この葉だけを Node の失敗として記録し、ほかの葉の起動は続ける結果である。
    ///
    /// 起動する Node の定義は、NodeExecution が持つ定義の ID で引く。
    /// 実行木が workflow 定義を持たない（終わった実行木）ときと、NodeExecution が無いときは、
    /// 起動できる状態でないので None を返す。
    /// 定義に無い Node は [`LeafLaunchRejection::Undefined`] で失敗する。
    /// Node の process を起動できる状態でなければ None を返す。
    /// 起動できる状態で worktree の path を決められないときは [`LeafLaunchRejection::WorktreeUnavailable`]、
    /// 葉の種類と定義の種類が合わないときは [`LeafLaunchRejection::NotCommand`] か
    /// [`LeafLaunchRejection::NotSessionNode`]、Session に最初に渡す指示を作れないときは
    /// [`LeafLaunchRejection::InitialInstruction`] で失敗する。指示の失敗は種類の不一致より先に確かめる。
    /// Command の attempt は NodeExecution の attempt である。
    /// Command の定義の `env` を束縛で解決できないときは、`WorkflowError::Validation`
    /// （`failed to prepare command environment: <理由>`）を持つ [`LeafLaunch::FailNode`] を返す。
    pub fn leaf_launch(
        &self,
        leaf: &LeafStart,
        facets: &WorkflowFacetContents,
    ) -> Result<Option<LeafLaunch>, LeafLaunchRejection> {
        let Some(workflow) = self.runtime.workflow.as_ref() else {
            return Ok(None);
        };
        let Some(execution) = self.node_execution(&leaf.node_execution_id) else {
            return Ok(None);
        };
        let node = workflow.node(&execution.definition_id).ok_or_else(|| {
            LeafLaunchRejection::Undefined {
                node_name: leaf.node_name.clone(),
            }
        })?;
        if !self.can_start_node_process(&leaf.node_execution_id) {
            return Ok(None);
        }
        let worktree_path = self
            .execution_worktree_path(&leaf.node_execution_id)
            .map(str::to_string)
            .ok_or(LeafLaunchRejection::WorktreeUnavailable)?;
        Ok(Some(match leaf.kind {
            LeafKind::Command => {
                let command =
                    node.command_spec()
                        .ok_or_else(|| LeafLaunchRejection::NotCommand {
                            node_name: leaf.node_name.clone(),
                        })?;
                match reference::resolve_command_environment(&command.env, &leaf.bindings) {
                    Ok(definition_env) => LeafLaunch::Command {
                        worktree_path,
                        command: prompt_composition::render_parameter_references(
                            &command.command,
                            &leaf.bindings,
                        ),
                        definition_env,
                        attempt: execution.attempt,
                        contract: node.artifact.clone(),
                    },
                    Err(error) => LeafLaunch::FailNode(WorkflowError::validation(format!(
                        "failed to prepare command environment: {error}"
                    ))),
                }
            }
            LeafKind::Session => {
                let initial_instruction = prompt_composition::session_initial_instruction(
                    node,
                    facets.for_node(workflow, &node.id),
                    &leaf.node_execution_id,
                    &leaf.bindings,
                    workflow.schemas(),
                )
                .map_err(|rejection| {
                    LeafLaunchRejection::InitialInstruction(rejection.to_string())
                })?;
                let spec = node
                    .session()
                    .ok_or_else(|| LeafLaunchRejection::NotSessionNode {
                        node_name: node.name.clone(),
                    })?
                    .clone();
                LeafLaunch::Session {
                    spec,
                    worktree_path,
                    initial_instruction,
                }
            }
        }))
    }

    /// 用意した Session `session_id` を、NodeExecution `node_execution_id` の Session として接続し、記録する事実を返す。
    ///
    /// Node の process を起動できる状態でないとき、接続を受け付けないときは `WorkflowError::InvalidState`
    /// （`NodeExecution '<ID>' does not admit AgentSession attachment`）で失敗する。
    /// 接続の事実を作れないときは、その失敗の文言を持つ `WorkflowError::InvalidState` で失敗する。
    pub fn attach_prepared_session(
        &mut self,
        node_execution_id: &NodeExecutionId,
        session_id: String,
        timestamp: f64,
    ) -> Result<PendingNodeFact, WorkflowError> {
        let attached = if self.can_start_node_process(node_execution_id) {
            self.attach_node_session(node_execution_id, session_id, timestamp)
                .map_err(|error| WorkflowError::InvalidState(error.to_string()))?
        } else {
            None
        };
        attached.ok_or_else(|| {
            WorkflowError::InvalidState(format!(
                "NodeExecution '{node_execution_id}' does not admit AgentSession attachment"
            ))
        })
    }

    /// NodeExecution `node_execution_id` を起動する前に、その worktree をどう用意するかを決める。
    ///
    /// worktree を用意できる状態でない NodeExecution は `Skip` にする。専用の worktree を持つのに
    /// 親の worktree の path を決められないときは `WorkflowError::InvalidState`
    /// （`parent execution worktree is unavailable`）で失敗する。
    pub fn worktree_preparation(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<NodeWorktreePreparation, WorkflowError> {
        let Some(node) = self
            .node_execution(node_execution_id)
            .filter(|node| self.can_prepare_node_worktree(&node.id))
        else {
            return Ok(NodeWorktreePreparation::Skip);
        };
        let Some(worktree) = node.worktree.clone() else {
            return Ok(NodeWorktreePreparation::Inherited);
        };
        let parent_worktree_path = self
            .parent_worktree_path(&node.id)
            .map(str::to_string)
            .ok_or_else(|| {
                WorkflowError::invalid_state("parent execution worktree is unavailable")
            })?;
        Ok(NodeWorktreePreparation::Isolated {
            worktree,
            parent_worktree_path,
        })
    }

    /// 専用の worktree を用意した合成子 `scope_id` の子の実行を始める。
    ///
    /// 合成子が worktree を用意できる状態でなければ None を返す。子の実行を始められないときは、
    /// `start_prepared_composite` の失敗の文言を持つ `WorkflowError::InvalidState` で失敗する。
    pub fn start_prepared_composite_if_preparable(
        &mut self,
        scope_id: &NodeExecutionId,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<Option<AppliedAdvance>, WorkflowError> {
        if !self.can_prepare_node_worktree(scope_id) {
            return Ok(None);
        }
        self.start_prepared_composite(scope_id, new_id, new_definition_id, timestamp)
            .map(Some)
            .map_err(|error| WorkflowError::InvalidState(error.to_string()))
    }

    /// delegate の子の結果 `injection` を、今親の Session に渡してよいかを決め、渡す内容を返す。
    ///
    /// 渡す結果として保留されているのが `injection` でなければ None を返す。
    /// 親の Session が無ければ `WorkflowError::InvalidState`（`delegate parent has no provider session`）、
    /// 親の Artifact が無ければ `WorkflowError::InvalidState`（`delegate parent has no Artifact`）で失敗する。
    pub fn delegate_continuation(
        &self,
        injection: &DelegateInjection,
    ) -> Result<Option<DelegateContinuation>, WorkflowError> {
        let Some(node) = self
            .node_execution(&injection.node_execution_id)
            .filter(|_| {
                self.pending_delegate_injection(&injection.node_execution_id)
                    .as_ref()
                    == Some(injection)
            })
        else {
            return Ok(None);
        };
        let session_id = node.session_id.clone().ok_or_else(|| {
            WorkflowError::invalid_state("delegate parent has no provider session")
        })?;
        let artifact = node
            .artifact
            .as_ref()
            .ok_or_else(|| WorkflowError::invalid_state("delegate parent has no Artifact"))?;
        Ok(Some(DelegateContinuation {
            session_id,
            instruction: delegate_continuation_instruction(artifact),
        }))
    }

    /// Session `session_id` の NodeExecution `node_execution_id` の会話を、今再開してよいかを決める。
    ///
    /// 受け付けたときは、再開の代わりに親の Session へ渡す delegate の結果があれば、それを返す。
    /// `presence` は、その NodeExecution の process の有無を観測した値である。
    /// NodeExecution が無ければ `WorkflowError::InvalidState`（`Session attempt no longer exists`）、
    /// 会話を再開できる attempt でないか、Session が `session_id` でなければ
    /// `WorkflowError::InvalidState`（`Session attempt cannot be resumed`）で失敗する。
    pub fn admit_session_resume(
        &self,
        node_execution_id: &NodeExecutionId,
        session_id: &str,
        presence: NodeProcessPresence,
    ) -> Result<Option<DelegateInjection>, WorkflowError> {
        if self.node_execution(node_execution_id).is_none() {
            return Err(WorkflowError::invalid_state(
                "Session attempt no longer exists",
            ));
        }
        match self.session_resume_action(node_execution_id, presence, true, true) {
            Ok(SessionResumeAction::ResumeConversation {
                session_id: current_session_id,
                injection,
            }) if current_session_id == session_id => Ok(injection),
            _ => Err(WorkflowError::invalid_state(
                "Session attempt cannot be resumed",
            )),
        }
    }

    /// 起動の再試行で、同じ attempt の NodeExecution `node_execution_id` をどう起動し直すかを決める。
    ///
    /// 進まない実行木では None を返す。専用の worktree を持つ合成子は子の起動の準備から、
    /// 葉は今のスコープの状態で解決し直した束縛で起動し直す。
    /// 葉の起動を作れないときは、`leaf_start_for` の失敗をそのまま返す。
    pub fn startup_retry_start(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Result<Option<NodeStart>, WorkflowError> {
        if !self.is_active() {
            return Ok(None);
        }
        if let Some(composite) = self.isolated_composite_start(node_execution_id) {
            return Ok(Some(NodeStart::PrepareComposite(composite)));
        }
        self.leaf_start_for(node_execution_id)
            .map(|leaf| Some(NodeStart::Leaf(leaf)))
    }

    /// 起動の再試行で、process の有無を確かめる NodeExecution `node_execution_id` を返す。
    ///
    /// 進まない実行木、専用の worktree を持つ合成子、NodeExecution が無いときは、process の有無を
    /// 使わないので None を返す。
    pub fn startup_retry_process_target(
        &self,
        node_execution_id: &NodeExecutionId,
    ) -> Option<&RuntimeNodeExecution> {
        if !self.is_active() || self.isolated_composite_start(node_execution_id).is_some() {
            return None;
        }
        self.node_execution(node_execution_id)
    }

    /// 起動の再試行で、NodeExecution `node_execution_id` を新しい attempt に置き換えて起動し直すかを決める。
    ///
    /// 進まない実行木、NodeExecution が無いとき、process が無いと確かめられないときは起動し直さない。
    /// 専用の worktree を持つ合成子は、子の起動の準備からやり直す。`presence` は、その NodeExecution の
    /// process の有無を観測した値である。再実行の事実を作れないときは、その失敗の文言を持つ
    /// `WorkflowError::InvalidState` で失敗する。
    pub fn restart_for_startup_retry(
        &mut self,
        node_execution_id: &NodeExecutionId,
        presence: NodeProcessPresence,
        new_node_execution_id: &mut dyn FnMut() -> NodeExecutionId,
        timestamp: f64,
    ) -> Result<StartupRetryRestart, WorkflowError> {
        if !self.is_active() {
            return Ok(StartupRetryRestart::NotRestarted);
        }
        if let Some(composite) = self.isolated_composite_start(node_execution_id) {
            return Ok(StartupRetryRestart::PrepareComposite(composite));
        }
        if self.node_execution(node_execution_id).is_none()
            || presence != NodeProcessPresence::ConfirmedAbsent
        {
            return Ok(StartupRetryRestart::NotRestarted);
        }
        Ok(
            match self
                .restart_node_attempt_at(node_execution_id, new_node_execution_id(), timestamp)
                .map_err(|error| WorkflowError::InvalidState(error.to_string()))?
            {
                Some(restarted) => StartupRetryRestart::Restarted(restarted),
                None => StartupRetryRestart::NotRestarted,
            },
        )
    }

    /// Command の NodeExecution `node_execution_id` の実行が、理由 `reason` で失敗したことの事実を作る。
    ///
    /// 失敗の種類は `NodeExecutionFailureKind::InfrastructureCrash` である。実行木の状態は変えない。
    /// 事実を作れないときは `node_fact` の失敗をそのまま返す。
    pub fn command_runtime_failure_fact(
        &self,
        node_execution_id: &NodeExecutionId,
        reason: String,
        timestamp: f64,
    ) -> Result<PendingNodeFact, WorkflowError> {
        self.node_fact(
            node_execution_id,
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason,
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
            timestamp,
        )
    }

    /// 次に適用する前進を決める。
    ///
    /// この実行木から導いた前進のうち、起動を決めた `starts` のどれかと同じ ID を進めるものを除く。
    /// 進まない実行木では、前進しない。空なら、前進は終わりである。
    pub fn advances_to_apply(&self, starts: &[NodeStart]) -> Vec<PendingAdvance> {
        if !self.is_active() {
            return Vec::new();
        }
        self.derive_pending_advances()
            .into_iter()
            .filter(|advance| {
                let scope_id = advance.scope_id();
                !starts
                    .iter()
                    .any(|start| start.node_execution_id() == scope_id)
            })
            .collect()
    }

    /// サーバの起動時の続きで、途切れた前進 `advance` を 1 つ進める。
    ///
    /// 前進が進めるのが専用の worktree を持つ合成子なら、前進を適用せず子の起動の準備に回す。
    /// それ以外は前進を適用する。適用できないときは `apply_pending_advance` の失敗をそのまま返す。
    pub fn apply_reconciliation_advance(
        &mut self,
        advance: &PendingAdvance,
        new_id: &mut dyn FnMut() -> NodeExecutionId,
        new_definition_id: &mut dyn FnMut() -> NodeDefinitionId,
        timestamp: f64,
    ) -> Result<ReconciliationStep, WorkflowError> {
        if let Some(start) = self.isolated_composite_start(advance.scope_id()) {
            return Ok(ReconciliationStep::PrepareComposite(start));
        }
        self.apply_pending_advance(advance, new_id, new_definition_id, timestamp)
            .map(ReconciliationStep::Applied)
    }
}

#[cfg(test)]
#[path = "progress_test.rs"]
mod progress_tests;
