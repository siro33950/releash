use crate::adaptor_controller_api_mod::test_support::RecordingRuntimeGateway;
use releashd::test_support::integration::persistence::LocalEventStore;
use releashd::test_support::integration::persistence::LocalEventStoreConfig;
use releashd::test_support::integration::platform::WorktreeExecutionArchiver;
use releashd::test_support::integration::transport::admit;
use releashd::test_support::integration::wire;
use releashd::test_support::integration::workflow::ExecutionTreeArchiveFactRepository;
use std::sync::Arc;

#[tokio::test]
pub async fn test_複数作成admission_後方の削除で拒否し先行guardを解放する() {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let runtime = crate::adaptor_controller_api_mod::test_support::runtime(
        Arc::new(RecordingRuntimeGateway::default()),
        Arc::new(ExecutionTreeArchiveFactRepository::new(store)),
    );
    let deletion = runtime
        .begin_worktree_deletion("/repo-worktrees/b")
        .await
        .unwrap();
    let command = wire::command_request::Command::CreateWorktrees(wire::CreateWorktreesRequest {
        repo_path: "/repo".into(),
        branches: vec!["a".into(), "b".into()],
        ..Default::default()
    });
    assert!(admit(Some(&runtime), &command).is_err());
    for path in ["/repo", "/repo-worktrees/a"] {
        let guard = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            runtime.begin_worktree_deletion(path),
        )
        .await
        .unwrap_or_else(|_| {
            panic!("{path}: expected guard release after rejection, deletion still pending")
        })
        .unwrap();
        drop(guard);
    }
    drop(deletion);
    assert!(admit(Some(&runtime), &command).is_ok());
}

#[tokio::test]
pub async fn test_複数作成admission_全対象の削除を待たせ成功と失敗で解放する() {
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let runtime = crate::adaptor_controller_api_mod::test_support::runtime(
        Arc::new(RecordingRuntimeGateway::default()),
        Arc::new(ExecutionTreeArchiveFactRepository::new(store)),
    );
    let command = wire::command_request::Command::CreateWorktrees(wire::CreateWorktreesRequest {
        repo_path: "/repo".into(),
        branches: vec!["a".into(), "b".into()],
        ..Default::default()
    });
    for success in [true, false] {
        let guards = admit(Some(&runtime), &command).unwrap();
        assert_eq!(guards.len(), 3);
        let paths = ["/repo", "/repo-worktrees/a", "/repo-worktrees/b"];
        let mut deletions = paths.map(|path| Box::pin(runtime.begin_worktree_deletion(path)));
        for (path, deletion) in paths.into_iter().zip(&mut deletions) {
            assert!(
                futures_util::poll!(deletion.as_mut()).is_pending(),
                "{path}"
            );
        }
        let result: Result<(), &str> =
            releashd::test_support::integration::transport::scope(guards, async {
                if success {
                    Ok(())
                } else {
                    Err("creation failed")
                }
            })
            .await;
        for (path, deletion) in paths.into_iter().zip(deletions) {
            let guard = tokio::time::timeout(std::time::Duration::from_secs(1), deletion)
                .await
                .unwrap_or_else(|_| panic!("{path}: expected guard release after success={success}, deletion still pending"))
                .unwrap();
            drop(guard);
        }
        assert_eq!(result.is_ok(), success);
    }
}

#[tokio::test]
pub async fn test_worktree削除中_変更対象を共通境界で拒否して読み取りは通す() {
    use wire::command_request::Command as C;
    // Given
    let directory = tempfile::tempdir().unwrap();
    let store = LocalEventStore::open(LocalEventStoreConfig::production(
        directory.path().into(),
        std::sync::Arc::new(releashd::test_support::integration::platform::RetryLimiter::new()),
    ))
    .unwrap();
    let runtime = crate::adaptor_controller_api_mod::test_support::runtime(
        Arc::new(RecordingRuntimeGateway::default()),
        Arc::new(ExecutionTreeArchiveFactRepository::new(store)),
    );
    let path = "/repo-worktrees/feature";
    let _deletion = runtime.begin_worktree_deletion(path).await.unwrap();
    let owner = wire::TerminalSurfaceOwnerV1 {
        variant: Some(wire::terminal_surface_owner_v1::Variant::Workspace(
            wire::TerminalSurfaceOwnerV1Workspace {
                workspace_path: Some(path.into()),
            },
        )),
    };
    let mutations = [
        C::GitStage(wire::GitStageRequest {
            repo_path: Some(path.into()),
            ..Default::default()
        }),
        C::GitUnstage(wire::GitUnstageRequest {
            repo_path: Some(path.into()),
            ..Default::default()
        }),
        C::GitCreateBranch(wire::GitCreateBranchRequest {
            repo_path: Some(path.into()),
            ..Default::default()
        }),
        C::CreateReviewThread(wire::CreateReviewThreadRequest {
            worktree_name: Some(path.into()),
            ..Default::default()
        }),
        C::AppendReviewComment(wire::AppendReviewCommentRequest {
            worktree_name: Some(path.into()),
            ..Default::default()
        }),
        C::ResolveReviewThread(wire::ResolveReviewThreadRequest {
            worktree_name: Some(path.into()),
            ..Default::default()
        }),
        C::RenameWorkspaceSessionNode(wire::RenameWorkspaceSessionNodeRequest {
            worktree_path: Some(path.into()),
            ..Default::default()
        }),
        C::GetOrSpawnTerminalSurface(wire::GetOrSpawnTerminalSurfaceRequest {
            owner: Some(owner.clone()),
            ..Default::default()
        }),
        C::WriteTerminalSurface(wire::WriteTerminalSurfaceRequest {
            owner: Some(owner.clone()),
            ..Default::default()
        }),
        C::WritePathsToTerminalSurface(wire::WritePathsToTerminalSurfaceRequest {
            owner: Some(owner.clone()),
            ..Default::default()
        }),
        C::ResizeTerminalSurface(wire::ResizeTerminalSurfaceRequest {
            owner: Some(owner.clone()),
            ..Default::default()
        }),
        C::KillTerminalSurface(wire::KillTerminalSurfaceRequest { owner: Some(owner) }),
        C::SaveWorkspaceState(wire::SaveWorkspaceStateRequest {
            worktree_name: Some("feature".into()),
            ..Default::default()
        }),
    ];
    // When / Then
    for command in mutations {
        let error = admit(Some(&runtime), &command)
            .err()
            .unwrap_or_else(|| panic!("{}", wire::command_name(&command)));
        let Some(wire::command_error::Variant::Coded(error)) = error.detail.variant else {
            panic!("{}: expected coded error", wire::command_name(&command))
        };
        assert_eq!(
            error.code.as_deref(),
            Some("WORKTREE_MUTATION_REJECTED"),
            "{}",
            wire::command_name(&command)
        );
    }
    assert!(
        admit(Some(&runtime), &C::RefreshWorkspaces(Default::default()))
            .unwrap()
            .is_empty()
    );
    assert!(admit(
        Some(&runtime),
        &C::GitStage(wire::GitStageRequest {
            repo_path: Some("/other".into()),
            ..Default::default()
        })
    )
    .is_ok());
}
