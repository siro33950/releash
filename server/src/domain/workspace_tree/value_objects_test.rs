use super::*;

#[test]
fn test_表示状態集約_空ならidle() {
    // Given
    let statuses = [];
    // When
    let status = WorkspaceNodeStatusClassification::aggregate(statuses);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態集約_idleのみならidle() {
    use WorkspaceNodeStatusClassification as C;
    // Given
    let statuses = [C::Idle, C::Idle];
    // When
    let status = C::aggregate(statuses);
    // Then
    assert_eq!(status, C::Idle);
}

#[test]
fn test_表示状態集約_activeを含むとactive() {
    use WorkspaceNodeStatusClassification as C;
    // Given
    for statuses in [[C::Active, C::Idle], [C::Idle, C::Active]] {
        // When
        let status = C::aggregate(statuses);
        // Then
        assert_eq!(status, C::Active);
    }
}

#[test]
fn test_表示状態集約_attentionを含むとattention() {
    use WorkspaceNodeStatusClassification as C;
    // Given
    for statuses in [
        [C::Attention, C::Active, C::Idle],
        [C::Active, C::Attention, C::Idle],
        [C::Idle, C::Active, C::Attention],
    ] {
        // When
        let status = C::aggregate(statuses);
        // Then
        assert_eq!(status, C::Attention);
    }
}

fn node(kind: WorkspaceNodeKind, status: WorkspaceNodeStatus) -> WorkspaceTreeNode {
    WorkspaceTreeNode {
        process_presence: NodeProcessPresence::Unknown,
        worktree: None,
        id: "node".into(),
        parent_id: Some("workflow".into()),
        sibling_order: 0,
        kind,
        title: "node".into(),
        status,
        status_classification: WorkspaceNodeStatusClassification::Idle,
        delegate_waits_for_child: false,
        background_failure: false,
        activity: None,
        error_reason: None,
        updated_at_bits: 1.0_f64.to_bits(),
        execution_id: Some("workflow".into()),
        node_execution_id: Some("node-execution".into()),
        node_name: Some("node".into()),
        attempt: Some(1),
        retry_predecessor_id: None,
        past_attempt_ids: Vec::new(),
        is_retry_history: false,
        completion_signals: NodeCompletionSignalState::Pending,
        has_artifact: false,
        session_id: (kind == WorkspaceNodeKind::WorkflowSession).then(|| "session".into()),
        model: None,
        provider: None,
        can_rename: false,
        can_approve: false,
        can_retry: false,

        archive_stops_process: false,
        can_archive: false,
        display_command: None,
        shell: None,
        cwd: None,
        command_result: None,
        dynamic_fanout: false,
    }
}

#[test]
fn test_表示状態分類_紐づく前のsessionは青() {
    use WorkspaceNodeStatusClassification as C;
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.session_id = None;
    session.process_presence = NodeProcessPresence::ConfirmedAbsent;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingAnswer),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, C::Active);
}

#[test]
fn test_表示状態分類_実行中の紐づき済みsessionがworkingなら青() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.process_presence = NodeProcessPresence::Live;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::Working),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_実行中の紐づき済みsessionがawaiting_answerなら黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.process_presence = NodeProcessPresence::Live;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingAnswer),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_完了済みsessionのworkingは青() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.process_presence = NodeProcessPresence::Live;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::Working),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_完了済みsessionの回答待ちは黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.process_presence = NodeProcessPresence::Live;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingAnswer),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_完了済みsessionのstopは緑() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.process_presence = NodeProcessPresence::Live;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態分類_完了済みsessionの記録上workingでもプロセス消失なら黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::Working),
    );
    session.process_presence = NodeProcessPresence::ConfirmedAbsent;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_完了済みsessionの記録上awaiting_answerでもプロセス消失なら黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingAnswer),
    );
    session.process_presence = NodeProcessPresence::ConfirmedAbsent;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_実行中sessionの記録上workingでもプロセス消失なら黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::Working),
    );
    session.process_presence = NodeProcessPresence::ConfirmedAbsent;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_完了済みsessionがstopして子がなければ緑() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    session.process_presence = NodeProcessPresence::Live;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態分類_実行中sessionがstopしてsubmitがなければ黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    session.completion_signals = NodeCompletionSignalState::StopReceived;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_承認待ちは黄() {
    // Given
    let session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Waiting,
    );
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_裏の失敗は黄() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    session.background_failure = true;
    // When
    let status = session.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_delegate親は動作中の子を青として反映する() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.delegate_waits_for_child = true;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    // When
    let status = session.classify_status([WorkspaceNodeStatusClassification::Active]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_delegate親は回答待ちの子を黄として反映する() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    );
    session.delegate_waits_for_child = true;
    session.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    // When
    let status = session.classify_status([WorkspaceNodeStatusClassification::Attention]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_実行中commandは青() {
    // Given
    let command = node(
        WorkspaceNodeKind::WorkflowCommand,
        WorkspaceNodeStatus::Running,
    );
    // When
    let status = command.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_実行中commandのプロセス消失は黄() {
    // Given
    let mut command = node(
        WorkspaceNodeKind::WorkflowCommand,
        WorkspaceNodeStatus::Running,
    );
    command.process_presence = NodeProcessPresence::ConfirmedAbsent;
    // When
    let status = command.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_完了済みcommandは緑() {
    // Given
    let command = node(
        WorkspaceNodeKind::WorkflowCommand,
        WorkspaceNodeStatus::Completed,
    );
    // When
    let status = command.classify_status([]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態分類_sequenceの青い子は青として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Sequence, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([WorkspaceNodeStatusClassification::Active]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_sequenceの緑の子は緑として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Sequence, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([WorkspaceNodeStatusClassification::Idle]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態分類_sequenceの子に黄があれば黄として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Sequence, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([
        WorkspaceNodeStatusClassification::Active,
        WorkspaceNodeStatusClassification::Attention,
    ]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_fanoutの青い子は青として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Fanout, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([WorkspaceNodeStatusClassification::Active]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Active);
}

#[test]
fn test_表示状態分類_fanoutの緑の子は緑として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Fanout, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([WorkspaceNodeStatusClassification::Idle]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Idle);
}

#[test]
fn test_表示状態分類_fanoutの子に黄があれば黄として反映する() {
    // Given
    let branch = node(WorkspaceNodeKind::Fanout, WorkspaceNodeStatus::Completed);
    // When
    let status = branch.classify_status([
        WorkspaceNodeStatusClassification::Active,
        WorkspaceNodeStatusClassification::Attention,
    ]);
    // Then
    assert_eq!(status, WorkspaceNodeStatusClassification::Attention);
}

#[test]
fn test_表示状態分類_青の公開値はactive() {
    // Given
    let classification = WorkspaceNodeStatusClassification::Active;
    // When
    let value = classification.as_public_str();
    // Then
    assert_eq!(value, "active");
}

#[test]
fn test_表示状態分類_黄の公開値はattention() {
    // Given
    let classification = WorkspaceNodeStatusClassification::Attention;
    // When
    let value = classification.as_public_str();
    // Then
    assert_eq!(value, "attention");
}

#[test]
fn test_表示状態分類_緑の公開値はidle() {
    // Given
    let classification = WorkspaceNodeStatusClassification::Idle;
    // When
    let value = classification.as_public_str();
    // Then
    assert_eq!(value, "idle");
}

#[test]
fn test_command失敗理由_非ゼロ終了を示し記録された理由を優先する() {
    // Given
    let mut command = node(
        WorkspaceNodeKind::WorkflowCommand,
        WorkspaceNodeStatus::Completed,
    );
    command.command_result = Some(WorkspaceCommandResult {
        exit_code: 0,
        duration: 1,
        stdout: "out".into(),
        stderr: "err".into(),
    });
    // When / Then
    assert_eq!(command.failure_reason(), None);
    command.command_result.as_mut().unwrap().exit_code = 2;
    assert_eq!(
        command.failure_reason().as_deref(),
        Some("Command exited with code 2")
    );
    command.error_reason = Some("process failed".into());
    assert_eq!(command.failure_reason().as_deref(), Some("process failed"));
}

#[test]
fn test_部分木の状態分類_子の状態と失敗を反映し過去の試行を含めない() {
    // Given
    let mut parent = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    )
    .classification_input();
    parent.id = "parent".into();
    parent.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    parent.has_session = true;
    let mut child = parent.clone();
    child.id = "child".into();
    child.parent_id = Some("parent".into());
    // When / Then
    for (activity, expected) in [
        (
            AgentSessionActivity::Working,
            WorkspaceNodeStatusClassification::Active,
        ),
        (
            AgentSessionActivity::AwaitingAnswer,
            WorkspaceNodeStatusClassification::Attention,
        ),
    ] {
        child.activity =
            Some(crate::domain::agent_session::SessionActivity::default().observed(activity));
        assert_eq!(
            WorkspaceNodeClassification::aggregate_all(&[parent.clone(), child.clone()])["parent"],
            expected
        );
    }
    // When
    child.activity = Some(
        crate::domain::agent_session::SessionActivity::default()
            .observed(AgentSessionActivity::AwaitingInstruction),
    );
    child.background_failure = true;
    // Then
    assert_eq!(
        WorkspaceNodeClassification::aggregate_all(&[parent.clone(), child.clone()])["parent"],
        WorkspaceNodeStatusClassification::Attention
    );
    // When
    child.hidden = true;
    // Then
    assert_eq!(
        WorkspaceNodeClassification::aggregate_all(&[parent, child])["parent"],
        WorkspaceNodeStatusClassification::Idle
    );
}

#[test]
fn test_背景失敗の観測_理由と分類を反映する() {
    // Given
    let mut target = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Completed,
    );
    target.error_reason = Some("existing".into());
    // When
    target.observe_background_failure("background");
    // Then
    assert!(target.background_failure);
    assert_eq!(target.error_reason.as_deref(), Some("background"));
    assert_eq!(
        target.status_classification,
        WorkspaceNodeStatusClassification::Attention
    );
}

#[test]
fn test_実行概要の状態_読取失敗があればattentionでなければ元の状態を保つ() {
    use WorkspaceNodeStatusClassification as C;
    // Given / When / Then
    for status in [C::Idle, C::Active, C::Attention] {
        assert_eq!(status.with_read_failure(false), status);
        assert_eq!(status.with_read_failure(true), C::Attention);
    }
}

#[test]
fn test_再開後のworkingは初回の活動観測までattentionに分類する() {
    // Given
    let mut session = node(
        WorkspaceNodeKind::WorkflowSession,
        WorkspaceNodeStatus::Running,
    )
    .classification_input();
    session.has_session = true;
    session.process_presence = NodeProcessPresence::Live;
    let working = crate::domain::agent_session::SessionActivity::default()
        .observed(AgentSessionActivity::Working);
    // When
    session.activity = Some(working.resumed());
    let resumed = session.session_classification();
    session.activity = Some(working.resumed().observed(AgentSessionActivity::Working));
    // Then
    assert_eq!(resumed, Some(WorkspaceNodeStatusClassification::Attention));
    assert_eq!(
        session.session_classification(),
        Some(WorkspaceNodeStatusClassification::Active)
    );
}
