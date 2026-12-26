use crate::adaptor::gateway::shared::git_operation;
use crate::domain::workflow::ManagedWorktree;
use std::path::PathBuf;
use std::sync::Arc;

use crate::domain::app_config::AppConfigRepository;
use crate::domain::git::GitError;
use crate::domain::workflow::{ManagedWorktreeService, WorkflowError};
use crate::usecase::git_usecase::GitUsecase;

/// [05] API / CLI 共有 helper: `worktree_path` filter input を OS レベルで canonicalize し、
/// 末尾 `/` を除去した正規化済み文字列を返す。
pub fn normalize_worktree_filter_path(worktree_path: &str) -> Result<String, String> {
    let canonical = PathBuf::from(worktree_path)
        .canonicalize()
        .map_err(|e| format!("invalid worktree_path: {e}"))?;
    canonical
        .to_str()
        .map(|p| p.trim_end_matches('/').to_string())
        .ok_or_else(|| "worktree_path has invalid encoding".to_string())
}

/// 管理対象の worktree の解決に失敗した理由。
pub(crate) enum ManagedWorktreeFailure {
    /// git の操作が技術的に止まった。
    Technical(WorkflowError),
    /// 指定された path を管理対象の worktree として解決できない。
    Rejected(String),
}

impl ManagedWorktreeFailure {
    fn into_technical(self) -> WorkflowError {
        match self {
            Self::Technical(error) => error,
            Self::Rejected(message) => WorkflowError::technical(message),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn canonicalize_managed_worktree_path_inner(
    usecase: &GitUsecase,
    repo_paths: Vec<String>,
    worktree_path: String,
) -> Result<String, WorkflowError> {
    find_managed_worktree_path(usecase, repo_paths, worktree_path)
        .map(|(path, _)| path)
        .map_err(ManagedWorktreeFailure::into_technical)
}

fn find_managed_worktree_path(
    usecase: &GitUsecase,
    repo_paths: Vec<String>,
    worktree_path: String,
) -> Result<(String, String), ManagedWorktreeFailure> {
    let requested_normalized =
        normalize_worktree_filter_path(&worktree_path).map_err(ManagedWorktreeFailure::Rejected)?;
    let requested = PathBuf::from(&requested_normalized);
    for registered in repo_paths {
        let Ok(repo_path) = PathBuf::from(&registered).canonicalize() else {
            continue;
        };
        let repo_path_str = repo_path
            .to_str()
            .ok_or_else(|| {
                ManagedWorktreeFailure::Rejected(
                    "configured repo path has invalid encoding".to_string(),
                )
            })?
            .to_string();
        let worktrees = match usecase.list_working_worktrees(&repo_path_str) {
            Ok(worktrees) => worktrees,
            Err(crate::usecase::repository_error::UsecaseError::Repository(
                GitError::Technical(stopped),
            )) => {
                return Err(ManagedWorktreeFailure::Technical(WorkflowError::Technical(
                    stopped.into(),
                )));
            }
            Err(_) => continue,
        };
        for worktree in worktrees {
            let Ok(candidate) = PathBuf::from(&worktree.path).canonicalize() else {
                continue;
            };
            if candidate == requested {
                return Ok((requested_normalized, registered));
            }
        }
    }
    Err(ManagedWorktreeFailure::Rejected(
        "worktree_path is not a configured git worktree".to_string(),
    ))
}

async fn resolve_managed_worktree(
    usecase: Arc<GitUsecase>,
    config: Arc<dyn AppConfigRepository>,
    worktree_path: String,
) -> Result<ManagedWorktree, ManagedWorktreeFailure> {
    crate::common::operation_context::spawn_blocking(move || {
        let config = config.load().map_err(|e| {
            ManagedWorktreeFailure::Technical(WorkflowError::technical(e.to_string()))
        })?;
        let (path, repository) =
            find_managed_worktree_path(&usecase, config.repo_paths().to_vec(), worktree_path)?;
        let trust = config
            .repository_trust(&repository)
            .map_err(|e| ManagedWorktreeFailure::Rejected(e.to_string()))?;
        Ok(ManagedWorktree::new(path, repository, trust))
    })
    .await
    .map_err(|e| ManagedWorktreeFailure::Rejected(format!("task join error: {e}")))?
}

async fn layer_exists(worktree: &ManagedWorktree) -> Result<bool, WorkflowError> {
    let path = worktree.layer_directory();
    let metadata =
        crate::common::operation_context::spawn_blocking(move || std::fs::metadata(path))
            .await
            .map_err(|e| WorkflowError::technical(e.to_string()))?;
    match metadata {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(WorkflowError::technical(e.to_string())),
    }
}

#[derive(Clone)]
pub(crate) struct RepositoryManagedWorktreeGateway {
    repository: Arc<GitUsecase>,
    config: Arc<dyn AppConfigRepository>,
}

impl RepositoryManagedWorktreeGateway {
    pub(crate) fn new(repository: Arc<GitUsecase>, config: Arc<dyn AppConfigRepository>) -> Self {
        Self { repository, config }
    }
}

#[async_trait::async_trait]
impl ManagedWorktreeService for RepositoryManagedWorktreeGateway {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        resolve_managed_worktree(
            self.repository.clone(),
            self.config.clone(),
            worktree_path.into(),
        )
        .await
        .map_err(ManagedWorktreeFailure::into_technical)
    }

    async fn has_repository_layer(
        &self,
        worktree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        layer_exists(worktree).await
    }
}

#[derive(Clone)]
pub struct RepositoryIsolatedWorktreeGateway;

fn isolated_worktree_error(error: GitError) -> WorkflowError {
    match error {
        GitError::Technical(stopped) => WorkflowError::Technical(stopped.into()),
        error => WorkflowError::technical(error.to_string()),
    }
}

#[async_trait::async_trait]
impl crate::domain::workflow::IsolatedWorktreeService for RepositoryIsolatedWorktreeGateway {
    async fn repository_root(&self, worktree_path: &str) -> Result<String, WorkflowError> {
        crate::adaptor::gateway::repository::worktree::get_main_repo_path(worktree_path)
            .map_err(isolated_worktree_error)
    }

    async fn exists(
        &self,
        worktree_path: &str,
    ) -> Result<bool, crate::domain::failure::TechnicalFailure> {
        match std::fs::metadata(worktree_path) {
            Ok(metadata) => Ok(metadata.is_dir()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(crate::domain::failure::TechnicalFailure {
                nature: crate::domain::failure::TechnicalFailureNature::Other,
                message: format!("read execution worktree: {error}"),
            }),
        }
    }

    async fn ensure_created(
        &self,
        parent_worktree_path: &str,
        worktree: &crate::domain::workflow::IsolatedWorktree,
    ) -> Result<(), WorkflowError> {
        let parent_worktree_path = parent_worktree_path.to_string();
        let worktree = worktree.clone();
        crate::common::operation_context::spawn_blocking(move || {
            if !isolated_worktree_is_created(&parent_worktree_path, &worktree)? {
                create_isolated_worktree(&parent_worktree_path, &worktree)?;
            }
            Ok(())
        })
        .await
        .map_err(|error| {
            WorkflowError::Technical(crate::domain::failure::TechnicalFailure::from(error).into())
        })?
    }
}

fn isolated_worktree_is_created(
    parent_worktree_path: &str,
    worktree: &crate::domain::workflow::IsolatedWorktree,
) -> Result<bool, WorkflowError> {
    let inspect = || -> Result<bool, GitError> {
        let repo = git_operation::run(|| git2::Repository::open(parent_worktree_path))?;
        let path = std::path::Path::new(&worktree.path);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| GitError::rule("invalid isolated worktree path"))?;
        let existing = match git_operation::run(|| repo.find_worktree(name)) {
            Ok(existing) => existing,
            Err(error) if error.code() == git2::ErrorCode::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        git_operation::run(|| existing.validate())?;
        if existing.path().canonicalize()? != path.canonicalize()? {
            return Err(GitError::rule(
                "isolated worktree path does not match its registration",
            ));
        }
        let isolated = git_operation::run(|| git2::Repository::open(path))?;
        if isolated.commondir().canonicalize()? != repo.commondir().canonicalize()?
            || git_operation::run(|| isolated.head())?.name()?
                != format!("refs/heads/{}", worktree.branch)
        {
            return Err(GitError::rule(
                "isolated worktree repository or branch does not match",
            ));
        }
        Ok(true)
    };
    inspect().map_err(isolated_worktree_error)
}

fn create_isolated_worktree(
    parent_worktree_path: &str,
    worktree: &crate::domain::workflow::IsolatedWorktree,
) -> Result<(), WorkflowError> {
    let create = || -> Result<(), GitError> {
        let repo = git_operation::run(|| git2::Repository::open(parent_worktree_path))?;
        let head = git_operation::run(|| repo.head())?;
        let commit = git_operation::run(|| head.peel_to_commit())?;
        let reference =
            git_operation::run(|| repo.branch(&worktree.branch, &commit, false))?.into_reference();
        let path = std::path::Path::new(&worktree.path);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| GitError::rule("invalid isolated worktree path"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = git2::WorktreeAddOptions::new();
        options.reference(Some(&reference));
        git_operation::run(|| repo.worktree(name, path, Some(&options)))?;
        Ok(())
    };
    create().map_err(isolated_worktree_error)
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone)]
pub struct PassthroughManagedWorktreeGateway;

#[cfg(any(test, feature = "test-support"))]
#[async_trait::async_trait]
impl ManagedWorktreeService for PassthroughManagedWorktreeGateway {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        let path =
            normalize_worktree_filter_path(worktree_path).map_err(WorkflowError::technical)?;
        Ok(ManagedWorktree::new(
            path.clone(),
            path,
            crate::domain::workflow::RepositoryTrust::Undecided,
        ))
    }

    async fn has_repository_layer(
        &self,
        worktree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        layer_exists(worktree).await
    }
}

pub struct AppConfigManagedWorktreeResolver {
    usecase: Arc<GitUsecase>,
    config: Arc<dyn AppConfigRepository>,
}

impl AppConfigManagedWorktreeResolver {
    pub fn new(usecase: Arc<GitUsecase>, config: Arc<dyn AppConfigRepository>) -> Self {
        Self { usecase, config }
    }
}

#[async_trait::async_trait]
impl ManagedWorktreeService for AppConfigManagedWorktreeResolver {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        resolve_managed_worktree(
            Arc::clone(&self.usecase),
            Arc::clone(&self.config),
            worktree_path.to_string(),
        )
        .await
        .map_err(|error| match error {
            ManagedWorktreeFailure::Technical(error) => error,
            ManagedWorktreeFailure::Rejected(message) => WorkflowError::validation(message),
        })
    }

    async fn has_repository_layer(
        &self,
        worktree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, WorkflowError> {
        layer_exists(worktree).await
    }
}
