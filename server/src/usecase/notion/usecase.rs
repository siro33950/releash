use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::domain::app_config::value_objects as app_config_vo;
use crate::domain::app_config::RepositoryConfigRepository;
use crate::domain::notion::{
    NotionApiGateway, NotionLabelOption, NotionTaskPage, NotionTaskQuery, NotionValidationResult,
};
use crate::usecase::notion::error::NotionUsecaseError;

use crate::usecase::fetched::{Fetched, FetchedResults};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NotionTaskListRequest {
    pub cursor: Option<String>,
    pub path: String,
    pub count: usize,
    pub title: Option<String>,
    pub labels: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NotionRepoConfigDto {
    pub api_token: String,
    pub database_id: String,
    pub property_mapping: NotionPropertyMappingDto,
}

impl std::fmt::Debug for NotionRepoConfigDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NotionRepoConfigDto")
            .field("api_token", &"[REDACTED]")
            .field("database_id", &self.database_id)
            .field("property_mapping", &self.property_mapping)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionPropertyMappingDto {
    pub title: String,
    pub labels: Vec<NotionLabelPropertyDto>,
    pub branch_name: String,
    pub branch_prefix: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotionLabelPropertyDto {
    pub name: String,
    pub property_type: String,
}

pub struct NotionUsecase {
    config_mutation: Arc<parking_lot::Mutex<()>>,
    repository: Arc<dyn RepositoryConfigRepository>,
    config_query: Arc<dyn super::query_service::NotionConfigQueryService>,
    api: Arc<dyn NotionApiGateway>,
    task_results: FetchedResults<NotionTaskListRequest, NotionTaskPage, NotionUsecaseError>,
    label_results: FetchedResults<String, Vec<NotionLabelOption>, NotionUsecaseError>,
    state_publisher: Option<crate::usecase::state_subscription::StateSubscriptionUsecase>,
}

impl NotionUsecase {
    pub fn new(
        repository: Arc<dyn RepositoryConfigRepository>,
        config_query: Arc<dyn super::query_service::NotionConfigQueryService>,
        api: Arc<dyn NotionApiGateway>,
        config_mutation: Arc<parking_lot::Mutex<()>>,
    ) -> Self {
        Self {
            config_mutation,
            repository,
            config_query,
            api,
            state_publisher: None,
            task_results: Default::default(),
            label_results: Default::default(),
        }
    }

    pub fn with_state_publisher(
        mut self,
        publisher: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> Self {
        self.state_publisher = Some(publisher);
        self
    }

    fn config_changed(&self, repo_path: &str) {
        if let Some(publisher) = &self.state_publisher {
            publisher.notify(crate::usecase::state_subscription::StateChangeSource::AppConfig);
            publisher.notify(
                crate::usecase::state_subscription::StateChangeSource::NotionConfig(
                    repo_path.into(),
                ),
            );
        }
    }

    pub(crate) fn acquire_tasks(&self, request: &NotionTaskListRequest) {
        self.task_results.acquire(request.clone());
    }

    pub(crate) async fn refresh_tasks(&self, request: &NotionTaskListRequest) {
        self.task_results
            .refresh(request, async {
                query_task_list(
                    self.repository.as_ref(),
                    self.api.as_ref(),
                    &request.path,
                    request.count,
                    request.title.as_deref(),
                    &request.labels,
                    request.cursor.clone(),
                )
                .await
            })
            .await;
    }

    pub(crate) fn cached_tasks(
        &self,
        request: &NotionTaskListRequest,
    ) -> Option<Fetched<NotionTaskPage, NotionUsecaseError>> {
        self.task_results.get(request)
    }

    pub(crate) fn release_tasks(&self, request: &NotionTaskListRequest) {
        self.task_results.release(request);
    }

    pub(crate) fn acquire_label_options(&self, path: &str) {
        self.label_results.acquire(path.to_owned());
    }

    pub(crate) async fn refresh_label_options(&self, path: &str) {
        self.label_results
            .refresh(&path.to_owned(), async {
                fetch_label_options(self.repository.as_ref(), self.api.as_ref(), path).await
            })
            .await;
    }

    pub(crate) fn cached_label_options(
        &self,
        path: &str,
    ) -> Option<Fetched<Vec<NotionLabelOption>, NotionUsecaseError>> {
        self.label_results.get(&path.to_owned())
    }

    pub(crate) fn release_label_options(&self, path: &str) {
        self.label_results.release(&path.to_owned());
    }

    /// repository の Notion 設定を保存し、設定の変更を通知する。
    pub fn save_config(
        &self,
        repo_path: String,
        config: app_config_vo::NotionRepoConfig,
    ) -> Result<(), NotionUsecaseError> {
        let guard = self.config_mutation.lock();
        let mut repository_config = self.repository.load(&repo_path)?;
        repository_config.set_notion(Some(config));
        self.repository.save(repository_config)?;
        drop(guard);
        self.config_changed(&repo_path);
        Ok(())
    }

    pub(crate) fn get_config(
        &self,
        repo_path: &str,
    ) -> Result<Option<NotionRepoConfigDto>, NotionUsecaseError> {
        Ok(self.config_query.get_config(repo_path)?)
    }

    /// repository の Notion 設定を削除し、設定の変更を通知する。
    pub(crate) fn delete_config(&self, repo_path: &str) -> Result<(), NotionUsecaseError> {
        let guard = self.config_mutation.lock();
        let mut repository_config = self.repository.load(repo_path)?;
        repository_config.set_notion(None);
        self.repository.save(repository_config)?;
        drop(guard);
        self.config_changed(repo_path);
        Ok(())
    }

    pub(crate) async fn validate_config(
        &self,
        api_token: String,
        database_id: String,
    ) -> Result<NotionValidationResult, NotionUsecaseError> {
        validate_config(self.api.as_ref(), api_token, database_id).await
    }
}

async fn query_task_list(
    repository: &dyn RepositoryConfigRepository,
    api: &dyn NotionApiGateway,
    repo_path: &str,
    count: usize,
    title: Option<&str>,
    labels: &BTreeMap<String, BTreeSet<String>>,
    cursor: Option<String>,
) -> Result<NotionTaskPage, NotionUsecaseError> {
    let config = resolve_config(repository, repo_path)?;
    let mut query = NotionTaskQuery {
        title_filter: title.unwrap_or_default().into(),
        label_filters: labels
            .iter()
            .map(|(key, values)| (key.clone(), values.iter().cloned().collect()))
            .collect(),
        cursor,
        page_size: None,
    };
    let mut tasks = Vec::new();
    loop {
        query.page_size = Some((count - tasks.len()).min(100) as u32);
        let page = api.query_tasks(&config, &query).await?;
        query.cursor = if page.has_more {
            Some(crate::domain::notion::services::next_page_cursor(
                page.next_cursor.filter(|c| !c.is_empty()),
                query.cursor.as_deref(),
            )?)
        } else {
            None
        };
        tasks.extend(page.tasks);
        if tasks.len() >= count || !page.has_more {
            let has_more = tasks.len() > count || page.has_more;
            tasks.truncate(count);
            return Ok(NotionTaskPage {
                tasks,
                has_more,
                next_cursor: query.cursor,
            });
        }
    }
}

async fn fetch_label_options(
    repository: &dyn RepositoryConfigRepository,
    api: &dyn NotionApiGateway,
    repo_path: &str,
) -> Result<Vec<NotionLabelOption>, NotionUsecaseError> {
    let config = resolve_config(repository, repo_path)?;
    api.fetch_label_options(&config).await.map_err(Into::into)
}

async fn validate_config(
    api: &dyn NotionApiGateway,
    api_token: String,
    database_id: String,
) -> Result<NotionValidationResult, NotionUsecaseError> {
    let config = app_config_vo::NotionRepoConfig {
        api_token,
        database_id,
        property_mapping: app_config_vo::NotionPropertyMapping::default(),
    };
    if !config.is_configured() {
        return Ok(NotionValidationResult::not_configured());
    }
    api.validate(&config).await.map_err(Into::into)
}

/// repository で利用できる Notion 設定を取得する。
fn resolve_config(
    repository: &dyn RepositoryConfigRepository,
    repo_path: &str,
) -> Result<app_config_vo::NotionRepoConfig, NotionUsecaseError> {
    repository
        .load(repo_path)?
        .configured_notion()
        .cloned()
        .ok_or(NotionUsecaseError::ConfigNotFound)
}

#[cfg(test)]
#[path = "usecase_test.rs"]
mod usecase_tests;
