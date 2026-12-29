use crate::adaptor::presenter::client as wire;
use crate::adaptor::presenter::connect_wire::{rpc, to_rpc};
use crate::adaptor::presenter::state_subscription::{PublishedState, StateSubscriptionEvent};
use crate::infrastructure::state_subscription::Event;
use crate::usecase::state_subscription::StateValue;

pub fn payload(value: &StateValue) -> Result<wire::StatePayload, connectrpc::ConnectError> {
    Ok(wire::StatePayload {
        value: Some(match value {
            StateValue::PullRequest(value) => wire::state_payload::Value::PullRequest(super::pull_request::snapshot(value)),
            StateValue::PullRequestBases(value) => wire::state_payload::Value::PullRequestBases(wire::PullRequestBasesSnapshot { branches: value.branches.clone(), default_branch: value.default_branch.clone() }),
            StateValue::CheckLog(value) => wire::state_payload::Value::CheckLog(wire::CheckLogSnapshot { log: value.value.clone(), read_error: value.error.as_ref().map(ToString::to_string) }),
            StateValue::ExecutionOverview((trees, failures)) => wire::state_payload::Value::ExecutionOverview(
                execution_overview(trees, failures).map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::RepositoryGroupState(collapsed) => wire::state_payload::Value::RepositoryGroupState(wire::RepositoryGroupState { collapsed: *collapsed }),
            StateValue::DaemonInfo(info) => wire::state_payload::Value::DaemonInfo(
                crate::adaptor::presenter::daemon::server_info(info.clone()),
            ),
            StateValue::Terminal(value) => wire::state_payload::Value::Terminal(
                crate::adaptor::presenter::terminal::TerminalSurfaceStreamItemV1::from(
                    value.clone(),
                )
                .into(),
            ),
            StateValue::Workspaces(value) => wire::state_payload::Value::Workspaces(
                crate::adaptor::presenter::client::value(value)
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::NodeDetail(value) => wire::state_payload::Value::NodeDetail(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::SessionTab { session, node } => {
                let session = session.as_ref().map(|session| {
                    let item: wire::AgentSessionItemDto = crate::adaptor::presenter::client::value((session.item().clone(), session.availability()))?;
                    Ok::<_, crate::adaptor::presenter::client::CommandFailure>(wire::SessionTabSession { item: Some(item), access: Some(session_access(session.access())) })
                }).transpose().map_err(crate::adaptor::presenter::connect::command_error)?;
                let node: Option<wire::WorkspaceNodeDetailDto> = node.as_deref().cloned().map(crate::adaptor::presenter::client::value).transpose()
                    .map_err(crate::adaptor::presenter::connect::command_error)?;
                wire::state_payload::Value::SessionTab(wire::SessionTabSnapshot { node: node.map(Box::new), session })
            },
            StateValue::SessionHistory(value) => wire::state_payload::Value::SessionHistory(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::ArchivedHistory(executions) => wire::state_payload::Value::ArchivedHistory(wire::ListArchivedHistoryItem {
                items: executions.iter().map(archived_history_item).collect::<Result<_, _>>()
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            }),
            StateValue::Providers(value) => wire::state_payload::Value::Providers(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::Branches(value) => wire::state_payload::Value::Branches(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::BranchStatus(value) => wire::state_payload::Value::BranchStatus(
                Ok::<_, crate::adaptor::presenter::client::CommandFailure>(crate::adaptor::presenter::client::branch_status(value.as_slice()))
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::Issues(value) => wire::state_payload::Value::Issues(wire::IssuesSnapshot {
                next_cursor: value.value.as_ref().and_then(|page| page.next_cursor.clone()),
                has_more: value.value.as_ref().is_some_and(|page| page.has_more),
                issues: value.value.as_ref().map(|issues| crate::adaptor::presenter::client::value(
                    issues.issues.iter().cloned().map(crate::usecase::git_host::IssueInfoDto::from).collect::<Vec<_>>()
                )).transpose().map_err(crate::adaptor::presenter::connect::command_error)?,
                read_error: value.error.as_ref().map(ToString::to_string),
            }),
            StateValue::IssueOptions(value) => wire::state_payload::Value::IssueOptions(wire::IssueOptionsSnapshot {
                labels: value.value.as_ref().map(|options| options.labels().to_vec()).unwrap_or_default(),
                milestones: value.value.as_ref().map(|options| options.milestones().to_vec()).unwrap_or_default(),
                read_error: value.error.as_ref().map(ToString::to_string),
            }),
            StateValue::NotionTasks(value) => wire::state_payload::Value::NotionTasks(wire::NotionTasksSnapshot {
                page: value.value.clone().map(crate::adaptor::presenter::notion::NotionTaskPageView::from).map(crate::adaptor::presenter::client::value).transpose().map_err(crate::adaptor::presenter::connect::command_error)?,
                read_error: value.error.as_ref().map(notion_read_failure),
            }),
            StateValue::NotionLabelOptions(value) => wire::state_payload::Value::NotionLabelOptions(wire::NotionLabelOptionsSnapshot {
                options: value.value.iter().flatten().map(|option| wire::NotionLabelOption {
                    property_name: option.property_name.clone(),
                    choices: option.choices.iter().map(|choice| wire::NotionLabelChoice { label: choice.label.clone(), value: choice.value.clone() }).collect(),
                }).collect(),
                read_error: value.error.as_ref().map(notion_read_failure),
            }),
            StateValue::WorktreeBases(branches, default_branch) => wire::state_payload::Value::WorktreeBases(wire::WorktreeBasesSnapshot {
                branches: branches.iter().map(|branch| branch.name.clone()).collect(),
                default_branch: default_branch.clone(),
            }),
            StateValue::WorkspaceState(version, value, failures, _) => {
                let mut value: wire::NullableWorkspaceStateDto = crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?;
                if let Some(state) = &mut value.value {
                    state.etag = Some(crate::adaptor::presenter::client::etag(*version));
                    state.read_failures = failures.iter().map(|failure| wire::WorkspaceStateReadFailure {
                        reference_id: failure.reference_id.clone(), message: failure.failure.message.clone(),
                    }).collect();
                }
                wire::state_payload::Value::WorkspaceState(value)
            },
            StateValue::Directory(entries) => wire::state_payload::Value::Directory(wire::DirectorySnapshot {
                entries: entries.iter().map(|entry| directory_entry(&entry.path, &entry.name, entry.directory, entry.ignored, entry.status)).collect(),
                removed: Vec::new(), delta: false, order: entries.iter().map(|entry| entry.path.clone()).collect(),
            }),
            StateValue::FilteredFiles(files) => wire::state_payload::Value::FilteredFiles(filtered_files(files)),
            StateValue::SourceControl(status, lines) => wire::state_payload::Value::SourceControl(source_control(status, lines)),
            StateValue::FileTab(value) => wire::state_payload::Value::FileTab(wire::FileTabView {
                view: Some(crate::adaptor::presenter::client::value(value.view.clone()).map_err(crate::adaptor::presenter::connect::command_error)?),
                patch: value.patch.clone(),
                initial_mode: value.initial_mode.as_str().into(),
            }),
            StateValue::FileThreads(threads) => wire::state_payload::Value::FileThreads(wire::FileThreadsSnapshot {
                threads: Some(crate::adaptor::presenter::client::value(threads.clone()).map_err(crate::adaptor::presenter::connect::command_error)?),
            }),
            StateValue::ReviewThreads(value) => wire::state_payload::Value::ReviewThreads(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::ThreadExcerpts(items) => wire::state_payload::Value::ThreadExcerpts(wire::ThreadExcerptsSnapshot {
                items: items.iter().map(|(thread, lines)| Ok(wire::ThreadExcerpt {
                    thread: Some(crate::adaptor::presenter::client::value(thread.clone())?),
                    lines: lines.iter().flatten().map(|line| wire::ThreadDiffLine {
                        old_line: line.line.old_number(),
                        new_line: line.line.new_number(),
                        text: line.line.text().into(),
                        targeted: line.targeted,
                    }).collect(),
                    read_error: lines.as_ref().err().map(|failure| failure.message.clone()),
                })).collect::<Result<_, wire::CommandFailure>>().map_err(crate::adaptor::presenter::connect::command_error)?,
            }),
            StateValue::WorkflowExecution(value) => wire::state_payload::Value::WorkflowExecution(wire::NullableWorkflowExecutionView {
                value: value.as_ref().map(|tree| crate::adaptor::presenter::client::value(crate::adaptor::presenter::workflow::workflow_execution_to_view(tree.clone()))).transpose().map_err(crate::adaptor::presenter::connect::command_error)?,
            }),
            StateValue::WorkflowOutput(artifact) => wire::state_payload::Value::WorkflowOutput(wire::NullableWorkflowOutputView {
                value: Some(crate::adaptor::presenter::client::value(crate::adaptor::presenter::workflow_wire::WorkflowGetOutputResponse::from(artifact.clone())).map_err(crate::adaptor::presenter::connect::command_error)?),
            }),
            StateValue::WorkflowOutputTreeNotFound => wire::state_payload::Value::WorkflowOutput(wire::NullableWorkflowOutputView { value: None }),
            StateValue::ReviewSessionThreads(value) => wire::state_payload::Value::ReviewSessionThreads(wire::NullableListReviewThreadDto {
                value: value.clone().map(crate::adaptor::presenter::client::value).transpose().map_err(crate::adaptor::presenter::connect::command_error)?,
            }),
            StateValue::ReviewSessionThread(value) => wire::state_payload::Value::ReviewSessionThread(wire::NullableReviewThreadDto {
                value: value.clone().map(crate::adaptor::presenter::client::value).transpose().map_err(crate::adaptor::presenter::connect::command_error)?,
            }),
            StateValue::ReviewSessionThreadHistory(value) => wire::state_payload::Value::ReviewSessionThreadHistory(wire::NullableListReviewHistoryEntryDto {
                value: value.as_ref().map(|entries| entries.iter().cloned().map(wire::ReviewHistoryEntryDto::try_from).collect::<Result<Vec<_>, _>>().map(|items| wire::ListReviewHistoryEntryDto { items })).transpose().map_err(|error| crate::adaptor::presenter::connect::command_error(crate::adaptor::presenter::error::AppError::new(error).into()))?,
            }),
            StateValue::Workflows(value) => wire::state_payload::Value::Workflows(crate::adaptor::presenter::client::value(value.clone()).map_err(crate::adaptor::presenter::connect::command_error)?),
            StateValue::WorkflowNames(names) => wire::state_payload::Value::WorkflowNames(wire::Liststring { items: names.clone() }),
            StateValue::Workflow(value) => wire::state_payload::Value::Workflow(wire::NullableWorkflowDto { value: value.clone().map(crate::adaptor::presenter::client::value).transpose().map_err(crate::adaptor::presenter::connect::command_error)? }),
            StateValue::Prompts(value) => wire::state_payload::Value::Prompts(crate::adaptor::presenter::client::value(value.clone()).map_err(crate::adaptor::presenter::connect::command_error)?),
            StateValue::PromptFile(value) => wire::state_payload::Value::Prompt(wire::NullablePromptDto { value: value.clone().map(crate::adaptor::presenter::client::value).transpose().map_err(crate::adaptor::presenter::connect::command_error)? }),
            StateValue::RepositoryLayer(layer) => {
                use crate::domain::workflow::RepositoryLayerUse as Usage;
                wire::state_payload::Value::RepositoryLayer(wire::RepositoryLayerView {
                    repository_path: layer.repository().into(),
                    directory: layer.directory().to_string_lossy().into_owned(),
                    r#use: match layer.usage() {
                        Usage::Absent => wire::RepositoryLayerUse::Absent,
                        Usage::Read => wire::RepositoryLayerUse::Read,
                        Usage::AwaitingDecision => wire::RepositoryLayerUse::AwaitingDecision,
                        Usage::Declined => wire::RepositoryLayerUse::Declined,
                    }.into(),
                })
            }
            StateValue::RepositoryTrust(trust) => {
                use crate::domain::workflow::RepositoryTrust as Trust;
                wire::state_payload::Value::RepositoryTrust(wire::RepositoryTrustView {
                    trust: match trust {
                        Trust::Undecided => wire::RepositoryTrust::Undecided,
                        Trust::Trusted => wire::RepositoryTrust::Trusted,
                        Trust::Declined => wire::RepositoryTrust::Declined,
                    }.into(),
                })
            }
            StateValue::Diagnostics(value) => wire::state_payload::Value::Diagnostics(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::DesktopSettings(value) => {
                wire::state_payload::Value::DesktopSettings(value.into())
            }
            StateValue::NotionConfig(value) => wire::state_payload::Value::NotionConfig(
                crate::adaptor::presenter::client::value(
                    value
                        .clone()
                        .map(crate::adaptor::presenter::notion::NotionRepoConfigView::from),
                )
                .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::ProviderAvailability(value) => {
                wire::state_payload::Value::ProviderAvailability(
                    crate::adaptor::presenter::client::value(
                        crate::adaptor::presenter::agent_session::ProviderAvailabilitySnapshotResponse::from(
                            value.clone(),
                        ),
                    )
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
                )
            }
            StateValue::ExternalEditor(value) => {
                wire::state_payload::Value::ExternalEditor(wire::ExternalEditorState {
                    selected: Some(value.selected.clone()),
                    editors: Some(
                        crate::adaptor::presenter::client::value(value.editors.clone())
                            .map_err(crate::adaptor::presenter::connect::command_error)?,
                    ),
                })
            }
            StateValue::ReleashBase(value) => wire::state_payload::Value::ReleashBase(
                crate::adaptor::presenter::client::value(value.clone())
                    .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::TerminalStartupCommand(value) => wire::state_payload::Value::TerminalStartupCommand(wire::ResultString { value: Some(value.clone()) }),
            StateValue::WorkflowConfig(value) => wire::state_payload::Value::WorkflowConfig(
                crate::adaptor::presenter::client::value(value)
                .map_err(crate::adaptor::presenter::connect::command_error)?,
            ),
            StateValue::ProviderUsage(values) => wire::state_payload::Value::ProviderUsage(wire::ProviderUsageSnapshot {
                items: values.iter().map(|value| wire::ProviderUsageEntry {
                    provider: match value.provider { crate::domain::provider_lifecycle::ProviderKind::Claude => "claude", crate::domain::provider_lifecycle::ProviderKind::Codex => "codex" }.into(),
                    windows: value.windows.iter().map(|window| wire::ProviderUsageWindow { used_percent: window.used_percent, window_minutes: window.window_minutes, resets_at: window.resets_at, warning: window.warning }).collect(),
                    plan: value.plan.clone(),
                }).collect(),
            }),
            StateValue::ProviderHookHealth(value) => {
                wire::state_payload::Value::ProviderHookHealth(wire::ProviderHookHealthSnapshot {
                    warnings: Some(crate::adaptor::presenter::client::value(
                        value.warnings.iter().cloned().map(crate::adaptor::presenter::agent_session::ProviderHookHealthWarningResponse::from).collect::<Vec<_>>()
                    ).map_err(crate::adaptor::presenter::connect::command_error)?),
                    read_errors: value.failures.iter().map(|failure| match failure {
                        crate::usecase::provider_lifecycle::ProviderHookHealthFailureQueryError::Technical(failure) => failure.message.clone(),
                        crate::usecase::provider_lifecycle::ProviderHookHealthFailureQueryError::Corrupt => "Provider Hook health record is corrupt".into(),
                    }).collect(),
                })
            }

        }),
    })
}

fn execution_overview(
    trees: &[crate::domain::workspace_tree::WorkspaceTree],
    failures: &[(String, crate::domain::workflow::WorkflowError)],
) -> Result<wire::ExecutionOverviewDto, wire::CommandFailure> {
    use crate::domain::agent_session::aggregates::AgentSessionLifecycle;
    use crate::domain::workflow::ExecutionTreeLaunch;
    use crate::domain::workspace_tree::WorkspaceNodeStatusClassification;

    let status_wire =
        |status: WorkspaceNodeStatusClassification| -> Result<_, wire::CommandFailure> {
            wire::WorkspaceStatusClassification::try_from(status.as_public_str())
                .map_err(|error| crate::adaptor::presenter::error::AppError::new(error).into())
        };
    let mut executions = Vec::new();
    let mut status = WorkspaceNodeStatusClassification::Idle;
    for tree in trees {
        for (execution, root) in tree.active_execution_roots() {
            let (name, node) = match execution.launched_as {
                ExecutionTreeLaunch::Session => {
                    let Some(session) = execution.session.as_ref() else {
                        continue;
                    };
                    if session.lifecycle() == AgentSessionLifecycle::Archived {
                        continue;
                    }
                    let name = session.provider().display_name();
                    (name, root.node())
                }
                ExecutionTreeLaunch::Workflow => (execution.workflow_name.as_str(), root.owner()),
            };
            status =
                WorkspaceNodeStatusClassification::aggregate([status, node.status_classification]);
            executions.push(wire::ExecutionOverviewEntryDto {
                worktree_path: execution.worktree_path.clone(),
                worktree_name: std::path::Path::new(&execution.worktree_path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| execution.worktree_path.clone()),
                name: name.to_string(),
                status: Some(status_wire(node.status_classification)?),
            });
        }
    }
    executions.sort_by(|left, right| left.worktree_path.cmp(&right.worktree_path));
    Ok(wire::ExecutionOverviewDto {
        status: Some(status_wire(status.with_read_failure(!failures.is_empty()))?),
        executions,
        failures: failures
            .iter()
            .map(|(id, error)| {
                use crate::adaptor::presenter::connect::ConnectFailure;
                (
                    id.clone(),
                    wire::StateReadFailure {
                        code: error.connect_code().grpc_code() as i32,
                        message: error.to_string(),
                    },
                )
            })
            .collect(),
    })
}

fn notion_read_failure(
    error: &crate::usecase::notion::error::NotionUsecaseError,
) -> wire::NotionReadFailure {
    use crate::adaptor::presenter::connect::ConnectFailure;
    wire::NotionReadFailure {
        code: error.connect_code().grpc_code() as i32,
        message: error.to_string(),
    }
}

pub(crate) fn event(
    event: StateSubscriptionEvent,
) -> Result<rpc::OpenStateStreamResponse, connectrpc::ConnectError> {
    let event = &event;
    use wire::open_state_stream_response::Event as WireEvent;
    let (subscription_id, event) = match event {
        StateSubscriptionEvent::Ready => (String::new(), WireEvent::Ready(wire::Unit {})),
        StateSubscriptionEvent::Bookmark => (String::new(), WireEvent::Bookmark(wire::Unit {})),
        StateSubscriptionEvent::Item(target, event) => {
            let event = match event {
                Event::Snapshot(_, value) => match value.as_ref() {
                    PublishedState::Failure(failure) => WireEvent::Failure(failure.clone()),
                    PublishedState::Value(value) => WireEvent::Snapshot(value.as_ref().clone()),
                },
                Event::Change(_, _, value) => match value.as_ref() {
                    PublishedState::Failure(failure) => WireEvent::Failure(failure.clone()),
                    PublishedState::Value(value) => WireEvent::Change(wire::StateChange {
                        payload: Some(value.as_ref().clone()),
                    }),
                },
                Event::Bookmark(_) => WireEvent::Bookmark(wire::Unit {}),
            };
            (target.clone(), event)
        }
    };
    to_rpc(&wire::OpenStateStreamResponse {
        subscription_id,
        event: Some(event),
    })
}

fn filtered_files(
    files: &crate::domain::code::value_objects::file_list::FilteredFiles,
) -> wire::FilteredFilesSnapshot {
    use crate::domain::code::value_objects::file_list::FileNode;
    fn append(path: &str, nodes: &[FileNode], directories: &mut Vec<wire::FilteredDirectory>) {
        if nodes.is_empty() {
            return;
        }
        directories.push(wire::FilteredDirectory {
            path: path.into(),
            entries: nodes
                .iter()
                .map(|node| {
                    directory_entry(
                        &node.entry.path,
                        &node.entry.name,
                        node.entry.directory,
                        node.entry.ignored,
                        node.status,
                    )
                })
                .collect(),
        });
        for node in nodes {
            append(&node.entry.path, &node.children, directories);
        }
    }
    let mut directories = Vec::new();
    append(".", &files.roots, &mut directories);
    wire::FilteredFilesSnapshot {
        directories,
        truncated: files.truncated,
    }
}

fn directory_entry(
    path: &str,
    name: &str,
    directory: bool,
    ignored: bool,
    status: crate::domain::code::services::directory::GitStatus,
) -> wire::DirectoryEntry {
    use crate::domain::code::services::directory::GitStatus;
    wire::DirectoryEntry {
        path: path.into(),
        name: name.into(),
        directory,
        ignored,
        status: match status {
            GitStatus::None => "none",
            GitStatus::New => "new",
            GitStatus::Modified => "modified",
            GitStatus::Renamed => "renamed",
            GitStatus::Deleted => "deleted",
            GitStatus::Conflicted => "conflicted",
        }
        .into(),
    }
}

fn archived_history_item(
    entry: &crate::domain::workspace_tree::ArchivedExecution,
) -> Result<wire::ArchivedHistoryItem, wire::CommandFailure> {
    use crate::adaptor::presenter::client::value;
    use crate::domain::workspace_tree::ArchivedExecution;
    use wire::archived_history_item::Variant;
    Ok(wire::ArchivedHistoryItem {
        variant: Some(match entry {
            ArchivedExecution::Session {
                session,
                name,
                archived_at,
            } => Variant::Session(wire::ArchivedSessionHistoryItem {
                agent_session_id: session.id().to_owned(),
                name: name.clone(),
                provider: Some(value(
                    crate::usecase::provider_dto::AgentSessionProviderDto::from(session.provider()),
                )?),
                archived_at: *archived_at,
                can_delete: session.operations().can_delete,
            }),
            ArchivedExecution::Workflow(execution) => {
                Variant::Workflow(wire::WorkspaceWorkflowHistoryItem {
                    execution_id: Some(execution.execution_id.clone()),
                    worktree_path: Some(execution.worktree_path.clone()),
                    title: Some(execution.workflow_name.clone()),
                    status: Some(value(execution.status.as_str())?),
                    updated_at: Some(execution.updated_at),
                })
            }
        }),
    })
}

fn source_control(
    status: &crate::domain::git::WorktreeStatus,
    lines: &crate::domain::git::LineChanges,
) -> wire::SourceControlSnapshot {
    use crate::domain::git::{BranchState, OperationKind};
    use wire::source_control_snapshot::BranchState as State;
    let branch_state = match &status.branch().state {
        BranchState::Tracking(value) => State::Tracking(wire::SourceControlTracking {
            upstream: value.upstream.clone(),
            ahead: value.ahead,
            behind: value.behind,
            ahead_after_commit: value.ahead_after_commit(),
        }),
        BranchState::Unpublished { unpushed } => {
            State::Unpublished(wire::SourceControlUnpublished {
                unpushed_commits: *unpushed,
            })
        }
        BranchState::Operating(value) => State::Operation(wire::SourceControlOperation {
            kind: Some(match &value.kind {
                OperationKind::Merge => {
                    wire::source_control_operation::Kind::Merge(wire::SourceControlMerge {})
                }
                OperationKind::Rebase(value) => {
                    wire::source_control_operation::Kind::Rebase(wire::SourceControlRebase {
                        onto: value.onto.clone(),
                        step: value.step,
                        total: value.total,
                    })
                }
            }),
            message: value.message.clone(),
            conflict_count: status.conflict_count() as u32,
            can_continue: status.ensure_can_continue().is_ok(),
        }),
    };
    let discard: crate::domain::git::DiscardSummary = status.discard_summary(lines);
    wire::SourceControlSnapshot {
        branch: status.branch().name.clone(),
        branch_state: Some(branch_state),
        changed_file_count: status.changed_file_count() as u32,
        conflicts: status
            .conflicts()
            .into_iter()
            .map(|file: &crate::domain::git::ConflictedFile| {
                use crate::domain::git::ConflictKind as C;
                use wire::SourceControlConflictKind as W;
                let (name, directory) = source_control_path(&file.path);
                wire::SourceControlConflict {
                    path: file.path.clone(),
                    name,
                    directory,
                    kind: match file.kind {
                        C::BothModified => W::BothModified,
                        C::BothAdded => W::BothAdded,
                        C::BothDeleted => W::BothDeleted,
                        C::AddedByUs => W::AddedByUs,
                        C::AddedByThem => W::AddedByThem,
                        C::DeletedByUs => W::DeletedByUs,
                        C::DeletedByThem => W::DeletedByThem,
                    } as i32,
                }
            })
            .collect(),
        staged: status
            .staged()
            .into_iter()
            .map(|file| source_control_change(file, lines.staged_lines(&file.path)))
            .collect(),
        unstaged: status
            .unstaged()
            .into_iter()
            .map(|file| source_control_change(file, lines.unstaged_lines(&file.path)))
            .collect(),
        can_commit: status.ensure_can_commit().is_ok(),
        discard_all: Some(wire::SourceControlDiscardSummary {
            additions: discard.lines.additions,
            deletions: discard.lines.deletions,
            trashed_files: discard.trashed_files as u32,
        }),
    }
}
fn source_control_path(path: &str) -> (String, String) {
    let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
    (name.into(), directory.into())
}
fn source_control_change(
    file: &crate::domain::git::FileChange,
    lines: crate::domain::git::LineCount,
) -> wire::SourceControlChange {
    use crate::domain::git::ChangeKind as C;
    use wire::SourceControlChangeKind as W;
    let (name, directory) = source_control_path(&file.path);
    wire::SourceControlChange {
        path: file.path.clone(),
        name,
        directory,
        kind: match file.kind {
            C::Modified => W::Modified,
            C::Added => W::Added,
            C::Deleted => W::Deleted,
            C::Untracked => W::Untracked,
        } as i32,
        additions: lines.additions,
        deletions: lines.deletions,
    }
}

fn session_access(
    access: &crate::domain::agent_session::aggregates::AgentSessionAccess<
        crate::usecase::agent_session::AgentSessionLifecycleUsecaseError,
    >,
) -> wire::session_tab_session::Access {
    use crate::domain::agent_session::aggregates::{
        AgentSessionAccess as A, AgentSessionOpenFailure as F,
    };
    use crate::domain::workflow::{
        entities::workflow_execution::SessionResumeRejection, WorkflowError,
    };
    use crate::usecase::agent_session::AgentSessionLifecycleUsecaseError as Error;
    use wire::session_tab_session::Access;
    match access {
        A::Ready => Access::Ready(Default::default()),
        A::Opening | A::Unopened => Access::Pending(Default::default()),
        A::Archived => Access::Archived(Default::default()),
        A::Failed(failure) => Access::Failed(wire::AgentSessionAccessFailed {
            reason: match failure {
                F::Archived => "タブを開いたときにSessionがArchiveされていました".into(),
                F::Indeterminate => "Sessionを開けるか判定できません".into(),
                F::SuccessorNotStarted(None) => {
                    "新しいattemptのSessionを起動できませんでした".into()
                }
                F::Procedure(Error::Workflow(WorkflowError::SessionResumeRejected(
                    SessionResumeRejection::Unrecoverable,
                ))) => "会話または作業場所がないため、会話を再開できません".into(),
                F::SuccessorNotStarted(Some(Error::Workflow(
                    WorkflowError::RestartedAttemptNotStarted(reason),
                ))) => reason.clone(),
                F::SuccessorNotStarted(Some(error)) | F::Procedure(error) => {
                    super::provider_tui::lifecycle_error(error.clone()).to_string()
                }
            },
        }),
    }
}

#[cfg(test)]
#[path = "state_subscription_wire_test.rs"]
pub(crate) mod state_subscription_wire_tests;
