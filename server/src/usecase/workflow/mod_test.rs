use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
use crate::domain::workflow::error::WorkflowError;
use crate::domain::workflow::gateway::ManagedWorktreeService;
use crate::domain::workflow::value_objects::definition::WorkflowDefinitionContent;
use crate::domain::workflow::value_objects::execution::ExecutionStatus;
use crate::domain::workflow::value_objects::execution_metadata::WorkflowExecutionSummary;
use crate::domain::workflow::value_objects::facet::FacetKind;

use crate::domain::workflow::{
    Artifact, ExecutionTreeRepository, ExecutionTreeRevision, NodeArtifactRepository,
    NodeExecutionId, PendingNodeFact,
};
use crate::usecase::workflow::test_helpers::FakeDefinitionRepository;
use crate::usecase::workflow::test_helpers::FakeFacetRepository;
use crate::usecase::workflow::test_helpers::NoopArchiveRepository;
use crate::usecase::workflow::WorkflowDiagnosticsTarget;
use crate::usecase::workflow::WorkflowUsecase;

use crate::domain::workflow::value_objects::ids::ExecutionTreeId;

use std::sync::Arc;
use std::sync::Mutex;

#[derive(Default)]
struct FakeEditorLauncher {
    opened: Mutex<Vec<(Vec<std::path::PathBuf>, String, String)>>,
}

impl FakeEditorLauncher {
    fn opened(&self) -> Vec<(Vec<std::path::PathBuf>, String, String)> {
        self.opened.lock().unwrap().clone()
    }
}

impl crate::domain::external_editor::EditorLauncherGateway for FakeEditorLauncher {
    fn open_paths(
        &self,
        paths: &[std::path::PathBuf],
        editor: &str,
        label: &str,
    ) -> Result<(), crate::domain::external_editor::EditorError> {
        self.opened
            .lock()
            .unwrap()
            .push((paths.into(), editor.into(), label.into()));
        Ok(())
    }
}

#[derive(Default)]
struct TestExecutionRepository(Mutex<Option<ExecutionTree>>);

#[async_trait::async_trait]
impl ExecutionTreeRepository for TestExecutionRepository {
    fn next_id(&self) -> ExecutionTreeId {
        unreachable!()
    }
    async fn find_started_facets<'a>(
        &self,
        _: &'a crate::domain::workflow::entities::workflow_execution::ExecutionTree,
    ) -> Result<crate::domain::workflow::StartedFacets<'a>, WorkflowError> {
        unreachable!()
    }
    async fn append_start(
        &self,
        _: &crate::domain::workflow::ExecutionTreeStart<'_>,
    ) -> Result<(), WorkflowError> {
        unreachable!()
    }
    async fn find(
        &self,
        id: &ExecutionTreeId,
    ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .as_ref()
            .filter(|tree| tree.id == id.as_str())
            .cloned()
            .map(|tree| (tree, ExecutionTreeRevision::new(1))))
    }
    async fn find_tree_id_of_node(
        &self,
        _: &NodeExecutionId,
    ) -> Result<Option<ExecutionTreeId>, WorkflowError> {
        unreachable!()
    }
    async fn append(
        &self,
        _: &ExecutionTreeId,
        _: ExecutionTreeRevision,
        _: &[PendingNodeFact],
    ) -> Result<ExecutionTreeRevision, WorkflowError> {
        unreachable!()
    }
}

#[async_trait::async_trait]
impl NodeArtifactRepository for TestExecutionRepository {
    async fn latest_by_display_name(
        &self,
        _: &ExecutionTreeId,
        _: &str,
    ) -> Result<Option<Artifact>, WorkflowError> {
        unreachable!()
    }
    async fn latest_by_node_execution(
        &self,
        _: &NodeExecutionId,
    ) -> Result<Option<Artifact>, WorkflowError> {
        unreachable!()
    }
}

struct FakeManagedWorktreeService;

#[async_trait::async_trait]
impl ManagedWorktreeService for FakeManagedWorktreeService {
    async fn resolve(
        &self,
        worktree_path: &str,
    ) -> Result<crate::domain::workflow::ManagedWorktree, WorkflowError> {
        if worktree_path == "reject" {
            return Err(WorkflowError::technical("not managed"));
        }
        let path = format!("/canonical/{worktree_path}");
        Ok(crate::domain::workflow::ManagedWorktree::new(
            path.clone(),
            path,
            if worktree_path == "trusted" {
                crate::domain::workflow::RepositoryTrust::Trusted
            } else {
                crate::domain::workflow::RepositoryTrust::Undecided
            },
        ))
    }
    async fn has_repository_layer(
        &self,
        tree: &crate::domain::workflow::ManagedWorktree,
    ) -> Result<bool, crate::domain::workflow::WorkflowError> {
        if tree.path() == "/canonical/unreadable" {
            return Err(WorkflowError::technical("layer metadata unavailable"));
        }
        Ok(tree.path() == "/canonical/trusted")
    }
}

struct SelectedEditor;
impl crate::domain::external_editor::EditorSettingsGateway for SelectedEditor {
    fn selected_editor(&self) -> Result<String, crate::domain::external_editor::EditorError> {
        Ok("Code".into())
    }
}

struct Fixture {
    usecase: WorkflowUsecase,
    trees: Arc<TestExecutionRepository>,
    editors: Arc<FakeEditorLauncher>,
    facets: Arc<FakeFacetRepository>,
    definitions: Arc<FakeDefinitionRepository>,
}

impl Fixture {
    fn new() -> Self {
        Self::with_executions(Vec::new())
    }

    fn with_executions(executions: Vec<WorkflowExecutionSummary>) -> Self {
        let definitions = Arc::new(FakeDefinitionRepository::default());
        let facets = Arc::new(FakeFacetRepository::default());
        let editors = Arc::new(FakeEditorLauncher::default());
        let workspace_nodes =
            crate::usecase::workspace_tree::test_support::TestWorkspaceTreeRepository::new();
        let workspace_query =
            crate::usecase::workspace_tree::test_support::TestWorkspaceQueryService::new(
                executions,
            );
        let trees = Arc::new(TestExecutionRepository::default());
        let usecase = WorkflowUsecase::new(
            trees.clone(),
            None,
            definitions.clone(),
            facets.clone(),
            crate::usecase::workflow::test_helpers::test_origins(),
            Arc::new(FakeManagedWorktreeService),
            Arc::new(SelectedEditor),
            editors.clone(),
            Arc::new(crate::usecase::workflow::test_support::NoopDirectoryService),
            Arc::new(NoopArchiveRepository),
            workspace_nodes.clone(),
            workspace_query,
            trees.clone(),
        );
        Self {
            trees,
            usecase,
            editors,
            facets,
            definitions,
        }
    }
}

fn workflow_definition(name: &str) -> crate::domain::workflow::WorkflowDefinition {
    crate::usecase::workflow::test_helpers::definition(WorkflowDefinitionContent {
        name: name.into(),
        entry: "main".into(),
        ..Default::default()
    })
}

#[tokio::test]
async fn resolve_worktree_path_delegates_to_managed_worktree_service() {
    let fixture = Fixture::new();

    assert_eq!(
        fixture.usecase.resolve_worktree_path("repo").await.unwrap(),
        "/canonical/repo"
    );
    assert!(fixture
        .usecase
        .resolve_worktree_path("reject")
        .await
        .is_err());
}

#[tokio::test]
pub async fn workflow_read_facade_owns_active_aggregation_filtering_and_dto_projection() {
    // Given
    let executions = vec![WorkflowExecutionSummary {
        execution_id: "00000000-0000-4000-8000-000000000001".into(),
        workflow_name: "wf".into(),
        status: ExecutionStatus::Running,
        worktree_path: "/repo".into(),
        current_node: None,
        started_at: 1.0,
        updated_at: 1.0,
        completed_at: None,
        total_token_usage: Default::default(),
    }];
    let fixture = Fixture::with_executions(executions.clone());
    let expected = workflow_definition("wf");
    fixture.definitions.insert("wf", expected.clone());
    // When
    let result = fixture.usecase.list_workflow_summaries(None).await.unwrap();
    // Then
    assert_eq!(result, vec![(expected, true)]);
}
fn entry(file: &str, index: usize) -> crate::domain::workflow::CatalogEntry {
    let dir = &crate::usecase::workflow::test_helpers::test_origins().directories()[index];
    crate::domain::workflow::WorkflowCatalog::new(vec![dir.child(file).unwrap()]).entries()[0]
        .clone()
}
#[tokio::test]
pub async fn test_workflow読取_定義不在を返す() {
    // Given
    let fixture = Fixture::new();
    // When
    let result = fixture.usecase.get_workflow(None, "missing").await;
    // Then
    assert_eq!(result.unwrap(), None);
}

#[tokio::test]
pub async fn test_workflow読取_定義読取失敗を不在と区別する() {
    // Given
    let fixture = Fixture::new();
    *fixture.definitions.read_error.lock().unwrap() = Some("definition unreadable".into());
    // When
    let result = fixture.usecase.get_workflow(None, "missing").await;
    // Then
    assert!(
        matches!(result, Err(WorkflowError::Technical(message)) if message.to_string() == "definition unreadable")
    );
}

#[tokio::test]
pub async fn test_workflow読取_解釈失敗を既定内容に置き換えない() {
    // Given
    let fixture = Fixture::new();
    fixture.definitions.insert(
        "present",
        crate::domain::workflow::WorkflowDefinition::restore(entry("present.lua", 0), |_| {
            crate::usecase::workflow::test_helpers::unreadable("present", "parse failed")
        }),
    );
    fixture.definitions.insert(
        "hidden",
        crate::domain::workflow::WorkflowDefinition::restore(entry("present.yml", 1), |_| {
            crate::usecase::workflow::test_helpers::unreadable("present", "builtin failed")
        }),
    );
    // When
    let (definition, diagnostics) = fixture
        .usecase
        .get_workflow(None, "present")
        .await
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "WFS001");
    assert_eq!(
        diagnostics[0].message,
        "ワークフロー 'present' の読み込みに失敗: parse failed"
    );
    assert_eq!(
        diagnostics[0].file.as_ref(),
        Some(definition.entry().files()[0].file())
    );
    assert_eq!(
        definition.entry().format().unwrap(),
        crate::domain::workflow::WorkflowSourceFormat::Lua
    );
    assert!(
        matches!(definition.content(), Err(WorkflowError::Diagnostics(items)) if *items==diagnostics)
    );
}

#[tokio::test]
pub async fn editor_commands_delegate_to_external_editor_gateway() {
    // Given
    let fixture = Fixture::new();
    fixture
        .definitions
        .insert("custom-workflow", workflow_definition("custom-workflow"));
    fixture
        .facets
        .facets
        .lock()
        .unwrap()
        .insert("implement".into(), "instruction".into());
    // When
    fixture
        .usecase
        .open_workflow_in_editor(None, "custom-workflow")
        .await
        .unwrap();
    fixture
        .usecase
        .open_facet_in_editor(None, "implement")
        .await
        .unwrap();
    fixture.usecase.open_workflow_directory_in_editor().unwrap();
    // Then
    use std::path::PathBuf;
    assert_eq!(
        fixture.editors.opened(),
        vec![
            (
                vec![
                    PathBuf::from("/workflows"),
                    PathBuf::from("/workflows/custom-workflow.yml")
                ],
                "Code".into(),
                "ワークフロー".into()
            ),
            (
                vec![
                    PathBuf::from("/workflows"),
                    PathBuf::from("/workflows/implement")
                ],
                "Code".into(),
                "ファセット".into()
            ),
            (
                vec![PathBuf::from("/workflows")],
                "Code".into(),
                "フォルダ".into()
            ),
        ]
    );
}

#[tokio::test]
async fn test_定義診断_指定ディレクトリでは同梱定義を除く() {
    // Given
    let fixture = Fixture::new();
    seed_knowledge(&fixture);
    fixture.definitions.insert("builtin", builtin());
    // When
    let applied = fixture
        .usecase
        .diagnose_all(WorkflowDiagnosticsTarget::AppliedConfigDirectory)
        .await
        .unwrap();
    let dir = fixture
        .usecase
        .diagnose_all(WorkflowDiagnosticsTarget::Directory(
            crate::domain::workflow::DiagnosticsDirectory::new("/tmp/custom".into()).unwrap(),
        ))
        .await
        .unwrap();
    // Then
    assert_eq!(applied.workflows.len(), 2);
    assert_eq!(dir.workflows.len(), 1);
    assert_eq!(dir.workflows[0].name, "wf");
    let applied_origins = crate::usecase::workflow::test_helpers::test_origins();
    let specified = applied_origins.with_user_directory(
        &crate::domain::workflow::DiagnosticsDirectory::new("/tmp/custom".into()).unwrap(),
    );
    let expected = [applied_origins, specified];
    assert_eq!(
        *fixture.definitions.catalog_origins.lock().unwrap(),
        expected
    );
    assert_eq!(*fixture.facets.located.lock().unwrap(), expected);
    assert!(dir.items.is_empty());
    assert_eq!(applied.items[0].code, "WFI000");
}
fn builtin() -> crate::domain::workflow::WorkflowDefinition {
    crate::domain::workflow::WorkflowDefinition::restore(entry("builtin.yml", 1), |_| {
        crate::domain::workflow::ParsedDefinition::Valid {
            content: WorkflowDefinitionContent {
                name: "builtin".into(),
                ..Default::default()
            },
            node_spans: Default::default(),
        }
    })
}
#[tokio::test]
async fn test_外部編集_builtinの定義とfacetを拒否しlauncherを呼ばない() {
    // Given
    let fixture = Fixture::new();
    fixture.definitions.insert("builtin", builtin());
    fixture
        .facets
        .facets
        .lock()
        .unwrap()
        .insert("coding".into(), "# Coding".into());
    fixture
        .facets
        .builtin_paths
        .lock()
        .unwrap()
        .insert("coding".into());
    // When
    let definition_error = fixture
        .usecase
        .open_workflow_in_editor(None, "builtin")
        .await
        .unwrap_err();
    let facet_error = fixture
        .usecase
        .open_facet_in_editor(None, "coding")
        .await
        .unwrap_err();
    // Then
    for error in [definition_error, facet_error] {
        assert!(error.to_string().contains("ビルトイン"));
        assert!(error.to_string().contains("外部エディタで開けません"));
    }
    assert!(fixture.editors.opened().is_empty());
}

#[tokio::test]
async fn test_ファセット一覧_参照された種類とパスだけを詳細に返す() {
    // Given
    let fixture = Fixture::new();
    seed_knowledge(&fixture);
    // When
    let list = fixture
        .usecase
        .list_facets(None, FacetKind::Knowledge)
        .await
        .unwrap();
    let detail = fixture
        .usecase
        .get_facet(None, FacetKind::Knowledge, "notes/style.md")
        .await
        .unwrap()
        .unwrap();
    // Then
    assert_eq!(detail.facet.content(), "本文");
    assert_eq!(detail.usage[0].node_name, "main");
    assert_eq!(list, [detail]);
    assert!(fixture
        .usecase
        .list_facets(None, FacetKind::Policy)
        .await
        .unwrap()
        .is_empty());
}
pub(crate) fn empty_usecase() -> WorkflowUsecase {
    Fixture::new().usecase
}

#[tokio::test]
async fn test_実行状態取得_不正な実行木idを読み取り前に拒否する() {
    // Given
    let fixture = Fixture::new();
    // When
    let result = fixture.usecase.get_execution_state("not-a-uuid").await;
    // Then
    assert!(matches!(result, Err(WorkflowError::Validation(_))));
}

#[tokio::test]
async fn test_定義取得_luaの形式と本文を保持する() {
    use crate::domain::workflow::{WorkflowDefinition, WorkflowSourceFormat};
    let fixture = Fixture::new();
    let content = WorkflowDefinitionContent {
        name: "wf".into(),
        ..Default::default()
    };
    fixture.definitions.insert(
        "wf",
        WorkflowDefinition::restore(entry("wf.lua", 0), |_| {
            crate::domain::workflow::ParsedDefinition::Valid {
                content: content.clone(),
                node_spans: Default::default(),
            }
        }),
    );
    let (definition, diagnostics) = fixture
        .usecase
        .get_workflow(None, "wf")
        .await
        .unwrap()
        .unwrap();
    assert!(diagnostics.is_empty());
    assert_eq!(
        definition.entry().format().unwrap(),
        WorkflowSourceFormat::Lua
    );
    assert_eq!(definition.content(), Ok(&content));
}

#[tokio::test]
async fn test_定義取得_目録に無い名前は定義を読み込まず不在を返す() {
    // Given
    let fixture = Fixture::new();
    for name in ["absent", "../escape"] {
        // When
        let result = fixture.usecase.get_workflow(None, name).await.unwrap();
        // Then
        assert_eq!(result, None);
        assert!(fixture.definitions.reads.lock().unwrap().is_empty());
    }
}
#[tokio::test]
async fn test_実行状態取得_workflowと単独sessionの実行idで対応する木を返す() {
    use crate::domain::workflow::entities::workflow_execution::{
        test_helpers::new_definition_id, ExecutionTreeRestore,
    };
    let fixture = Fixture::new();
    for id in [
        "00000000-0000-4000-8000-000000000001",
        "agent-session-00000000000040008000000000000001",
    ] {
        use crate::domain::workflow::{NodeDefinition, NodeKind, SessionSpec};
        let content = WorkflowDefinitionContent {
            name: "wf".into(),
            description: "test".into(),
            nodes: vec![NodeDefinition {
                name: "review".into(),
                kind: NodeKind::Session(SessionSpec {
                    provider: crate::domain::provider_lifecycle::ProviderKind::Codex,
                    ..Default::default()
                }),
                ..Default::default()
            }],
            entry: "review".into(),
            ..Default::default()
        };
        let workflow = content.load(&mut new_definition_id).unwrap();
        let mut tree =
            ExecutionTree::restore_runtime(ExecutionTreeRestore::started(id.into(), workflow));
        tree.start_root(
            &mut || NodeExecutionId::new("ne-review-1".into()).unwrap(),
            &mut new_definition_id,
            1.0,
        )
        .unwrap();
        *fixture.trees.0.lock().unwrap() = Some(tree);
        let state = fixture
            .usecase
            .get_execution_state(id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.id, id);
        assert_eq!(state.workflow_name, "wf");
        assert_eq!(state.node_executions[0].id, "ne-review-1");
        assert_eq!(state.node_executions[0].node_name, "review");
    }
    for id in ["not-a-uuid", "agent-session-invalid"] {
        assert!(matches!(
            fixture.usecase.get_execution_state(id).await,
            Err(WorkflowError::Validation(_))
        ));
    }
}

#[tokio::test]
async fn test_起動候補_同名の同梱定義を除き読めない定義も名前を返す() {
    // Given
    let fixture = Fixture::new();
    for (id, file, index) in [
        ("user", "same.yml", 0),
        ("builtin", "same.lua", 1),
        ("other", "other.yml", 1),
    ] {
        fixture.definitions.insert(
            id,
            crate::domain::workflow::WorkflowDefinition::restore(entry(file, index), |_| {
                crate::usecase::workflow::test_helpers::unreadable(
                    file.split_once('.').unwrap().0,
                    "read failed",
                )
            }),
        );
    }
    // When
    let names = fixture.usecase.list_workflow_names("wt").await.unwrap();
    // Then
    assert_eq!(names, ["other", "same"]);
}

fn seed_knowledge(fixture: &Fixture) {
    use crate::domain::workflow::{FacetRefs, NodeDefinition, NodeKind, SessionSpec};
    fixture.definitions.insert(
        "wf",
        crate::usecase::workflow::test_helpers::definition(WorkflowDefinitionContent {
            name: "wf".into(),
            nodes: vec![NodeDefinition {
                name: "main".into(),
                kind: NodeKind::Session(SessionSpec {
                    facets: FacetRefs {
                        knowledge: vec!["notes/style.md".into()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        }),
    );
    fixture
        .facets
        .facets
        .lock()
        .unwrap()
        .insert("notes/style.md".into(), "本文".into());
}

#[tokio::test]
async fn test_ファセット解決_利用者の読取失敗を返して同梱の本文を読まない() {
    // Given
    let fixture = Fixture::new();
    seed_knowledge(&fixture);
    fixture
        .facets
        .builtin_paths
        .lock()
        .unwrap()
        .insert("notes/style.md".into());
    fixture
        .facets
        .unreadable_user
        .lock()
        .unwrap()
        .insert("notes/style.md".into());
    // When
    let result = fixture
        .usecase
        .list_facets(None, FacetKind::Knowledge)
        .await;
    // Then
    assert!(
        matches!(result,Err(WorkflowError::Technical(error)) if error.to_string()=="unreadable user facet")
    );
    let read = fixture.facets.read.lock().unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(
        read[0].origin(),
        crate::domain::workflow::DefinitionOrigin::User
    );
}

#[tokio::test]
async fn test_定義購読_未登録の作業先は目録を読まずに失敗する() {
    // Given
    let fixture = Fixture::new();
    // When / Then
    assert!(fixture.usecase.list_workflow_names("reject").await.is_err());
    assert!(fixture.usecase.repository_layer("reject").await.is_err());
    assert!(fixture
        .usecase
        .get_workflow(Some("reject"), "flow")
        .await
        .is_err());
    assert!(fixture
        .usecase
        .diagnose_all(crate::domain::workflow::WorkflowDiagnosticsTarget::Worktree("reject".into()))
        .await
        .is_err());
    assert!(fixture
        .definitions
        .catalog_origins
        .lock()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn test_起動候補と一覧_信用した作業ツリーではリポジトリを先に探す() {
    // Given
    let fixture = Fixture::new();
    // When
    fixture
        .usecase
        .list_workflow_names("trusted")
        .await
        .unwrap();
    fixture
        .usecase
        .list_workflow_summaries(Some("trusted"))
        .await
        .unwrap();
    // Then
    let calls = fixture.definitions.catalog_origins.lock().unwrap();
    assert_eq!(calls.len(), 2);
    for origins in calls.iter() {
        assert_eq!(
            origins.directories()[0].path(),
            std::path::Path::new("/canonical/trusted/.releash")
        );
    }
}

#[tokio::test]
async fn test_信用した作業ツリー_定義詳細とファセット一覧と詳細とエディタにリポジトリのファイルを使う(
) {
    use crate::domain::workflow::{ManagedWorktree, RepositoryTrust};
    use crate::usecase::workflow::test_helpers::{definition_in, test_origins};
    // Given
    let fixture = Fixture::new();
    seed_knowledge(&fixture);
    let tree = ManagedWorktree::new(
        "/canonical/trusted".into(),
        "/repo".into(),
        RepositoryTrust::Trusted,
    );
    let origins = test_origins().for_worktree(&tree);
    let user = fixture.definitions.get_saved("wf").unwrap();
    fixture.definitions.insert(
        "repo/wf",
        definition_in(&origins, user.content().unwrap().clone()),
    );
    let path = "notes/style.md";
    fixture
        .facets
        .repository_facets
        .lock()
        .unwrap()
        .insert(path.into(), "リポジトリ".into());
    let target = Some("trusted");
    // When
    let (workflow, _) = fixture
        .usecase
        .get_workflow(target, "wf")
        .await
        .unwrap()
        .unwrap();
    let list = fixture
        .usecase
        .list_facets(target, FacetKind::Knowledge)
        .await
        .unwrap();
    let detail = fixture
        .usecase
        .get_facet(target, FacetKind::Knowledge, path)
        .await
        .unwrap()
        .unwrap();
    fixture
        .usecase
        .open_workflow_in_editor(target, "wf")
        .await
        .unwrap();
    fixture
        .usecase
        .open_facet_in_editor(target, path)
        .await
        .unwrap();
    // Then
    let directory = std::path::Path::new("/canonical/trusted/.releash");
    assert_eq!(workflow.entry().files()[0].file().directory(), directory);
    assert_eq!(detail.facet.content(), "リポジトリ");
    assert_eq!(list, [detail]);
    let opened = fixture.editors.opened();
    assert_eq!(
        opened[0].0,
        [directory.to_owned(), directory.join("wf.yml")]
    );
    assert_eq!(opened[1].0, [directory.to_owned(), directory.join(path)]);
    for origins in fixture.facets.located.lock().unwrap().iter() {
        assert_eq!(origins.directories()[0].path(), directory);
    }
}

#[tokio::test]
async fn test_層の解決_未信用の層の属性を取得できなくても一覧を返し診断は失敗する() {
    // Given
    let fixture = Fixture::new();
    seed_knowledge(&fixture);
    fixture.definitions.insert("builtin", builtin());
    // When
    let names = fixture
        .usecase
        .list_workflow_names("unreadable")
        .await
        .unwrap();
    let report = fixture
        .usecase
        .diagnose_all(WorkflowDiagnosticsTarget::Worktree("unreadable".into()))
        .await;
    // Then
    assert_eq!(names, ["builtin", "wf"]);
    assert!(matches!(report, Err(WorkflowError::Technical(_))));
}
