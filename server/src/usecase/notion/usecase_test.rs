use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::domain::app_config::error::AppConfigError;
use crate::domain::app_config::RepositoryConfig;
use crate::domain::notion::{NotionConfigStatus, NotionError, NotionPropertyInfo, NotionTask};
use crate::usecase::notion::error::NOTION_CONFIG_NOT_FOUND;

use super::*;

#[derive(Default)]
struct FakeNotionConfigRepository {
    configs: Mutex<HashMap<String, RepositoryConfig>>,
}

impl FakeNotionConfigRepository {
    fn with_config(repo_path: &str, config: app_config_vo::NotionRepoConfig) -> Self {
        Self {
            configs: Mutex::new(HashMap::from([(
                repo_path.to_owned(),
                RepositoryConfig::new(
                    repo_path.to_owned(),
                    None,
                    HashMap::new(),
                    None,
                    Some(config),
                ),
            )])),
        }
    }
}

impl RepositoryConfigRepository for FakeNotionConfigRepository {
    fn load(&self, repo_path: &str) -> Result<RepositoryConfig, AppConfigError> {
        Ok(self
            .configs
            .lock()
            .unwrap()
            .get(repo_path)
            .cloned()
            .unwrap_or_else(|| {
                RepositoryConfig::new(repo_path.to_owned(), None, HashMap::new(), None, None)
            }))
    }
    fn save(&self, config: RepositoryConfig) -> Result<(), AppConfigError> {
        self.configs
            .lock()
            .unwrap()
            .insert(config.repo_path().to_string(), config);
        Ok(())
    }
}

#[derive(Default)]
struct FakeNotionApiGateway {
    queries: Mutex<Vec<NotionTaskQuery>>,
    configs: Mutex<Vec<app_config_vo::NotionRepoConfig>>,
    database_pages: Mutex<HashMap<String, NotionTaskPage>>,
    gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    query_pages: Mutex<std::collections::VecDeque<Result<NotionTaskPage, NotionError>>>,
    query_calls: AtomicUsize,
    label_calls: AtomicUsize,
    validate_calls: AtomicUsize,
    query_result: Mutex<Option<Result<NotionTaskPage, NotionError>>>,
    label_result: Mutex<Option<Result<Vec<NotionLabelOption>, NotionError>>>,
    validate_result: Mutex<Option<NotionValidationResult>>,
}

impl FakeNotionApiGateway {
    fn with_query_result(result: Result<NotionTaskPage, NotionError>) -> Self {
        Self {
            query_result: Mutex::new(Some(result)),
            ..Self::default()
        }
    }

    fn with_validate_result(result: NotionValidationResult) -> Self {
        Self {
            validate_result: Mutex::new(Some(result)),
            ..Self::default()
        }
    }
}

#[async_trait::async_trait]
impl NotionApiGateway for FakeNotionApiGateway {
    async fn query_tasks(
        &self,
        config: &app_config_vo::NotionRepoConfig,
        query: &NotionTaskQuery,
    ) -> Result<NotionTaskPage, NotionError> {
        self.configs.lock().unwrap().push(config.clone());
        let gate = self.gate.lock().unwrap().take();
        if let Some(resume) = gate {
            resume.await.unwrap();
        }
        if let Some(page) = self.database_pages.lock().unwrap().get(&config.database_id) {
            self.query_calls.fetch_add(1, Ordering::SeqCst);
            return Ok(page.clone());
        }
        self.queries.lock().unwrap().push(query.clone());
        self.query_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(page) = self.query_pages.lock().unwrap().pop_front() {
            return page;
        }
        self.query_result.lock().unwrap().take().unwrap_or_else(|| {
            Ok(NotionTaskPage {
                tasks: Vec::new(),
                has_more: false,
                next_cursor: None,
            })
        })
    }

    async fn fetch_label_options(
        &self,
        _config: &app_config_vo::NotionRepoConfig,
    ) -> Result<Vec<NotionLabelOption>, NotionError> {
        self.label_calls.fetch_add(1, Ordering::SeqCst);
        self.label_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(label_options()))
    }

    async fn validate(
        &self,
        _config: &app_config_vo::NotionRepoConfig,
    ) -> Result<NotionValidationResult, NotionError> {
        self.validate_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .validate_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(NotionValidationResult::not_configured))
    }
}

fn config() -> app_config_vo::NotionRepoConfig {
    app_config_vo::NotionRepoConfig {
        api_token: "ntn_token".to_string(),
        database_id: "db-1".to_string(),
        property_mapping: app_config_vo::NotionPropertyMapping::default(),
    }
}

#[tokio::test]
async fn test_task_query_configured_repoはtask_pageを返す() {
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let expected = NotionTaskPage {
        tasks: vec![NotionTask {
            id: "page-1".to_string(),
            title: "Task".to_string(),
            url: "https://notion.so/page-1".to_string(),
            labels: HashMap::new(),
            branch_name: String::new(),
            created_at: "2026-01-01T00:00:00.000Z".to_string(),
            last_edited_at: "2026-01-02T00:00:00.000Z".to_string(),
        }],
        has_more: false,
        next_cursor: None,
    };
    let api = FakeNotionApiGateway::with_query_result(Ok(expected.clone()));

    let result = query_task_list(&repo, &api, "/repo", 20, None, &Default::default(), None)
        .await
        .unwrap();

    assert_eq!(result, expected);
    assert_eq!(api.query_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_task_query_unconfigured_repoはapiを呼ばずエラーにする() {
    let repo = FakeNotionConfigRepository::default();
    let api = FakeNotionApiGateway::default();

    let result = query_task_list(&repo, &api, "/repo", 20, None, &Default::default(), None).await;

    assert_eq!(result.unwrap_err().to_string(), NOTION_CONFIG_NOT_FOUND);
    assert_eq!(api.query_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn test_task_query_api_errorは文字列化して伝播する() {
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api =
        FakeNotionApiGateway::with_query_result(Err(NotionError::ApiError("HTTP 500".to_string())));

    let result = query_task_list(&repo, &api, "/repo", 20, None, &Default::default(), None).await;

    assert_eq!(result.unwrap_err().to_string(), "API エラー: HTTP 500");
    assert_eq!(api.query_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn test_task_query_configが空文字ならapiを呼ばず未設定エラーにする() {
    let repo = FakeNotionConfigRepository::with_config(
        "/repo",
        app_config_vo::NotionRepoConfig {
            api_token: " \t".to_string(),
            database_id: "db-1".to_string(),
            property_mapping: app_config_vo::NotionPropertyMapping::default(),
        },
    );
    let api = FakeNotionApiGateway::default();

    let result = query_task_list(&repo, &api, "/repo", 20, None, &Default::default(), None).await;

    assert_eq!(result.unwrap_err().to_string(), NOTION_CONFIG_NOT_FOUND);
    assert_eq!(api.query_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn test_notion設定の保存と削除_repositoryに反映される() {
    // Given
    let repo = Arc::new(FakeNotionConfigRepository::default());
    let notion = NotionUsecase::new(
        repo.clone(),
        Arc::new(ConfigQuery),
        Arc::new(FakeNotionApiGateway::default()),
        Default::default(),
    );

    // When
    notion.save_config("/repo".to_string(), config()).unwrap();
    let saved = repo.load("/repo").unwrap();
    // Then
    assert_eq!(saved.notion().unwrap().database_id, "db-1");

    // When
    notion.delete_config("/repo").unwrap();
    let deleted = repo.load("/repo").unwrap();
    // Then
    assert!(deleted.notion().is_none());
}

#[tokio::test]
async fn test_validate_空入力はnot_configuredでapiを呼ばない() {
    for (api_token, database_id) in [
        ("", "db-1"),
        ("ntn_token", ""),
        ("", ""),
        (" \t", "db-1"),
        ("ntn_token", "\n "),
    ] {
        let api = FakeNotionApiGateway::default();

        let result = validate_config(&api, api_token.to_string(), database_id.to_string())
            .await
            .unwrap();

        assert_eq!(result.status, NotionConfigStatus::NotConfigured);
        assert!(result.properties.is_empty());
        assert_eq!(api.validate_calls.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn test_validate_設定済みとトークン無効の応答をそのまま返す() {
    // Given
    for (token, expected) in [
        (
            "ntn_token",
            NotionValidationResult {
                status: NotionConfigStatus::Configured,
                properties: vec![NotionPropertyInfo {
                    name: "Name".to_string(),
                    property_type: "title".to_string(),
                    options: Vec::new(),
                }],
            },
        ),
        (
            "ntn_invalid",
            NotionValidationResult {
                status: NotionConfigStatus::InvalidToken,
                properties: Vec::new(),
            },
        ),
    ] {
        let api = FakeNotionApiGateway::with_validate_result(expected.clone());

        // When
        let result = validate_config(&api, token.to_string(), "db-1".to_string())
            .await
            .unwrap();

        // Then
        assert_eq!(result, expected);
        assert_eq!(api.validate_calls.load(Ordering::SeqCst), 1);
    }
}

struct ConfigQuery;
impl super::super::query_service::NotionConfigQueryService for ConfigQuery {
    fn get_config(&self, _: &str) -> Result<Option<NotionRepoConfigDto>, AppConfigError> {
        Ok(None)
    }
}

fn task(id: usize) -> NotionTask {
    NotionTask {
        id: id.to_string(),
        title: "Task".into(),
        url: String::new(),
        labels: Default::default(),
        branch_name: String::new(),
        created_at: String::new(),
        last_edited_at: String::new(),
    }
}
fn page(range: std::ops::Range<usize>, more: bool, cursor: Option<&str>) -> NotionTaskPage {
    NotionTaskPage {
        tasks: range.map(task).collect(),
        has_more: more,
        next_cursor: cursor.map(Into::into),
    }
}

#[tokio::test]
async fn test_notion一覧_先頭から件数までcursorをたどり絞り込みを各ページへ渡す() {
    // Given
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api = FakeNotionApiGateway::default();
    *api.query_pages.lock().unwrap() = [
        Ok(page(0..20, true, Some("next"))),
        Ok(page(20..40, true, Some("end"))),
    ]
    .into();
    let labels = std::collections::BTreeMap::from([(
        "Status".into(),
        std::collections::BTreeSet::from(["Todo".into()]),
    )]);
    // When
    let result = query_task_list(&repo, &api, "/repo", 40, Some("Task"), &labels, None)
        .await
        .unwrap();
    // Then
    assert_eq!(result.tasks, (0..40).map(task).collect::<Vec<_>>());
    assert!(result.has_more);
    assert_eq!(result.next_cursor.as_deref(), Some("end"));
    let queries = api.queries.lock().unwrap();
    assert_eq!(queries.len(), 2);
    assert_eq!(queries[0].cursor, None);
    assert_eq!(queries[1].cursor.as_deref(), Some("next"));
    assert_eq!(queries[0].page_size, Some(40));
    assert_eq!(queries[1].page_size, Some(20));
    for query in queries.iter() {
        assert_eq!(query.title_filter, "Task");
        assert_eq!(
            query.label_filters.get("Status"),
            Some(&vec!["Todo".into()])
        );
    }
}

#[tokio::test]
async fn test_notion一覧_最終ページで件数に達したら続き無しを返す() {
    // Given
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api = FakeNotionApiGateway::with_query_result(Ok(page(0..20, false, None)));
    // When
    let result = query_task_list(&repo, &api, "/repo", 20, None, &Default::default(), None)
        .await
        .unwrap();
    let shorter = query_task_list(
        &repo,
        &FakeNotionApiGateway::with_query_result(Ok(page(0..20, false, None))),
        "/repo",
        40,
        None,
        &Default::default(),
        None,
    )
    .await
    .unwrap();
    // Then
    assert_eq!(result.tasks, (0..20).map(task).collect::<Vec<_>>());
    assert!(!result.has_more);
    assert_eq!(shorter.tasks, (0..20).map(task).collect::<Vec<_>>());
    assert!(!shorter.has_more);
}

#[tokio::test]
async fn test_notion一覧_件数の途中で切ったら続き有りを返す() {
    // Given
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api = FakeNotionApiGateway::with_query_result(Ok(page(0..20, false, None)));
    // When
    let result = query_task_list(&repo, &api, "/repo", 10, None, &Default::default(), None)
        .await
        .unwrap();
    // Then
    assert_eq!(result.tasks, (0..10).map(task).collect::<Vec<_>>());
    assert!(result.has_more);
}

#[tokio::test]
async fn test_notion一覧_続きがあるのにcursorが無ければ取得の失敗にする() {
    // Given
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api = FakeNotionApiGateway::default();
    *api.query_pages.lock().unwrap() = [Ok(page(0..20, true, None))].into();
    // When
    let result = query_task_list(&repo, &api, "/repo", 40, None, &Default::default(), None).await;
    // Then
    assert!(matches!(
        result,
        Err(NotionUsecaseError::Notion(NotionError::ParseError(_)))
    ));
}

#[tokio::test]
async fn test_notion一覧_同じcursorが繰り返されたら取得の失敗にする() {
    // Given
    let repo = FakeNotionConfigRepository::with_config("/repo", config());
    let api = FakeNotionApiGateway::default();
    *api.query_pages.lock().unwrap() = [
        Ok(page(0..20, true, Some("next"))),
        Ok(page(20..40, true, Some("next"))),
    ]
    .into();
    // When
    let result = query_task_list(&repo, &api, "/repo", 60, None, &Default::default(), None).await;
    // Then
    assert!(matches!(
        result,
        Err(NotionUsecaseError::Notion(NotionError::ParseError(_)))
    ));
}

#[tokio::test]
async fn test_notion購読_タスクの取得失敗で前の一覧と失敗を両方持つ() {
    // Given
    let (notion, api) = notion_fixture();
    notion.refresh_tasks(&task_request()).await;
    *api.query_result.lock().unwrap() = Some(Err(NotionError::ApiError("offline".into())));
    // When
    notion.refresh_tasks(&task_request()).await;
    // Then
    let result = notion.cached_tasks(&task_request()).unwrap();
    assert_eq!(result.value, Some(page(0..1, false, None)));
    assert!(matches!(result.error, Some(NotionUsecaseError::Notion(_))));
}

#[tokio::test]
async fn test_notion設定_保存と削除で全体と対象リポジトリの購読へ通知する() {
    use crate::usecase::state_subscription::StateChangeSource;
    for save in [true, false] {
        // Given
        let subscriptions = crate::test_support::state_subscription::test_subscriptions();
        let mut changes = subscriptions.changes();
        let (notion, _) = notion_fixture();
        let notion = notion.with_state_publisher(subscriptions);
        // When
        if save {
            notion.save_config("/repo".into(), config()).unwrap();
        } else {
            notion.delete_config("/repo").unwrap();
        }
        // Then
        let notifications = [changes.try_recv().unwrap(), changes.try_recv().unwrap()];
        assert!(notifications.contains(&StateChangeSource::AppConfig));
        assert!(notifications.contains(&StateChangeSource::NotionConfig("/repo".into())));
        assert_eq!(
            changes.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty)
        );
    }
}

fn task_request() -> NotionTaskListRequest {
    NotionTaskListRequest {
        cursor: None,
        path: "/repo".into(),
        count: 20,
        title: None,
        labels: Default::default(),
    }
}

#[tokio::test]
async fn test_notion購読_取得中に解放したら再購読の有無によらず古い応答を捨てる() {
    for reacquire in [false, true] {
        // Given
        let (notion, api) = notion_fixture();
        let request = task_request();
        let (resume, paused) = tokio::sync::oneshot::channel();
        *api.gate.lock().unwrap() = Some(paused);
        let refresh = notion.refresh_tasks(&request);
        tokio::pin!(refresh);
        assert!(futures_util::poll!(&mut refresh).is_pending());
        assert!(api.gate.lock().unwrap().is_none());
        // When
        notion.release_tasks(&request);
        assert!(notion.cached_tasks(&request).is_none());
        if reacquire {
            notion.acquire_tasks(&request);
        }
        let expected = reacquire.then(Fetched::default);
        assert_eq!(notion.cached_tasks(&request), expected);
        resume.send(()).unwrap();
        refresh.await;
        // Then
        assert_eq!(notion.cached_tasks(&request), expected);
    }
}

#[tokio::test]
async fn test_notion購読_設定が揃っていなければapiを呼ばず設定不足の失敗を持つ() {
    // Given
    let (notion, api) = notion_fixture();
    notion.refresh_tasks(&task_request()).await;
    let calls = api.query_calls.load(Ordering::SeqCst);
    notion.delete_config("/repo").unwrap();
    // When
    notion.refresh_tasks(&task_request()).await;
    // Then
    let tasks = notion.cached_tasks(&task_request()).unwrap();
    assert_eq!(tasks.value, Some(page(0..1, false, None)));
    assert_eq!(tasks.error, Some(NotionUsecaseError::ConfigNotFound));
    assert_eq!(api.query_calls.load(Ordering::SeqCst), calls);
}

#[tokio::test]
async fn test_notion購読_設定が戻れば次の取り直しで失敗が消える() {
    // Given
    let (notion, _) = notion_fixture();
    notion.delete_config("/repo").unwrap();
    notion.refresh_tasks(&task_request()).await;
    assert_eq!(
        notion.cached_tasks(&task_request()).unwrap().error,
        Some(NotionUsecaseError::ConfigNotFound)
    );
    // When
    notion.save_config("/repo".into(), config()).unwrap();
    notion.refresh_tasks(&task_request()).await;
    // Then
    assert!(notion
        .cached_tasks(&task_request())
        .unwrap()
        .error
        .is_none());
}

#[tokio::test]
async fn test_notion購読_解放した対象の結果は読めない() {
    // Given
    let (notion, _) = notion_fixture();
    notion.refresh_tasks(&task_request()).await;
    // When
    notion.release_tasks(&task_request());
    // Then
    assert!(notion.cached_tasks(&task_request()).is_none());
}

#[tokio::test]
async fn test_notion購読_別の設定を保存すると新しい設定で取り直した値になる() {
    // Given
    let (notion, api) = notion_fixture();
    let a = config();
    let mut b = config();
    b.database_id = "db-2".into();
    b.api_token = "new-token".into();
    b.property_mapping.title = "New title".into();
    *api.database_pages.lock().unwrap() = HashMap::from([
        (a.database_id.clone(), page(0..1, false, None)),
        (b.database_id.clone(), page(10..12, false, None)),
    ]);
    notion.save_config("/repo".into(), a).unwrap();
    notion.refresh_tasks(&task_request()).await;
    let previous_tasks = notion.cached_tasks(&task_request()).unwrap();
    // When
    notion.save_config("/repo".into(), b.clone()).unwrap();
    notion.refresh_tasks(&task_request()).await;
    // Then
    assert_eq!(&api.configs.lock().unwrap()[1..], &[b]);
    assert_eq!(previous_tasks.value, Some(page(0..1, false, None)));
    assert_eq!(
        notion.cached_tasks(&task_request()).unwrap().value,
        Some(page(10..12, false, None))
    );
}

#[tokio::test]
async fn test_notion購読_解放後に遅れた取得は項目を作り直さない() {
    // Given
    let (notion, api) = notion_fixture();
    notion.release_tasks(&task_request());
    // When
    notion.refresh_tasks(&task_request()).await;
    // Then
    assert!(notion.cached_tasks(&task_request()).is_none());
    assert!(api.configs.lock().unwrap().is_empty());
}

fn label_options() -> Vec<NotionLabelOption> {
    vec![NotionLabelOption {
        property_name: "Status".into(),
        choices: vec![crate::domain::notion::NotionLabelChoice {
            label: "Todo".into(),
            value: "Todo".into(),
        }],
    }]
}

#[tokio::test]
async fn test_notionの選択肢の購読_設定済みのrepositoryは選択肢を持ち取得の失敗では前の選択肢を残す(
) {
    // Given
    let (notion, api) = notion_fixture();
    notion.acquire_label_options("/repo");
    // When
    notion.refresh_label_options("/repo").await;
    let fetched = notion.cached_label_options("/repo").unwrap();
    *api.label_result.lock().unwrap() = Some(Err(NotionError::ApiError("offline".into())));
    notion.refresh_label_options("/repo").await;
    let failed = notion.cached_label_options("/repo").unwrap();
    notion.release_label_options("/repo");
    // Then
    assert_eq!(fetched.value, Some(label_options()));
    assert_eq!(fetched.error, None);
    assert_eq!(failed.value, Some(label_options()));
    assert!(matches!(failed.error, Some(NotionUsecaseError::Notion(_))));
    assert!(notion.cached_label_options("/repo").is_none());
}

#[tokio::test]
async fn test_notionの選択肢の購読_設定が無ければapiを呼ばず設定不足の失敗を持つ() {
    // Given
    let api = Arc::new(FakeNotionApiGateway::default());
    let notion = NotionUsecase::new(
        Arc::new(FakeNotionConfigRepository::default()),
        Arc::new(ConfigQuery),
        api.clone(),
        Default::default(),
    );
    notion.acquire_label_options("/repo");
    // When
    notion.refresh_label_options("/repo").await;
    // Then
    let result = notion.cached_label_options("/repo").unwrap();
    assert_eq!(result.value, None);
    assert_eq!(result.error, Some(NotionUsecaseError::ConfigNotFound));
    assert_eq!(api.label_calls.load(Ordering::SeqCst), 0);
}

fn notion_fixture() -> (NotionUsecase, Arc<FakeNotionApiGateway>) {
    let repo = Arc::new(FakeNotionConfigRepository::with_config("/repo", config()));
    let api = Arc::new(FakeNotionApiGateway::with_query_result(Ok(page(
        0..1,
        false,
        None,
    ))));
    let notion = NotionUsecase::new(repo, Arc::new(ConfigQuery), api.clone(), Default::default());
    notion.acquire_tasks(&task_request());
    (notion, api)
}

#[tokio::test]
async fn test_notion購読_二ページ目だけを指定した位置から取得する() {
    // Given
    let (notion, api) = notion_fixture();
    let request = NotionTaskListRequest {
        count: 100,
        cursor: Some("after-100".into()),
        ..task_request()
    };
    api.query_pages
        .lock()
        .unwrap()
        .push_back(Ok(page(100..101, false, None)));
    notion.acquire_tasks(&request);
    // When
    notion.refresh_tasks(&request).await;
    // Then
    let queries = api.queries.lock().unwrap();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].cursor.as_deref(), Some("after-100"));
    assert_eq!(queries[0].page_size, Some(100));
    assert_eq!(
        notion.cached_tasks(&request).unwrap().value,
        Some(page(100..101, false, None))
    );
}
