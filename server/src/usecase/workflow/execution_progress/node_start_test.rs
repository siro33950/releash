use super::super::test_helpers::{progress, singleton_start, Case, TREE};
use crate::domain::workflow::NodeFact;

#[tokio::test]
async fn test_会話の再利用_singletonの再呼び出しは観測に応じて継続か新規起動か失敗を記録する() {
    for case in [
        Case::Live,
        Case::Recoverable,
        Case::Lost,
        Case::Missing,
        Case::Error,
    ] {
        // Given
        let (tree, starts) = singleton_start();
        let next = tree.node_executions.last().unwrap().id.clone();
        assert_ne!(tree.node_executions[1].id, next);
        let (progress, gateway) = progress(tree, case);
        // When
        progress
            .start_nodes_once(TREE, "/repo", starts)
            .await
            .unwrap();
        // Then
        let facts = gateway.facts.lock().unwrap();
        let targets = gateway.targets.lock().unwrap();
        let calls = gateway.calls.lock().unwrap();
        match case {
            Case::Live | Case::Recoverable | Case::Displaced | Case::StillLive => {
                assert_eq!(*targets, [next]);
                assert!(calls.is_empty());
            }
            Case::Lost => {
                assert!(targets.is_empty());
                assert_eq!(*calls, ["prepare", "activate"]);
                let instructions = gateway.instructions.lock().unwrap();
                assert_eq!(instructions.len(), 1);
                assert!(instructions[0].starts_with("implement now\n"));
                assert!(facts.iter().any(|f| f.meta.node_execution_id == next
                    && matches!(f.fact, NodeFact::SessionAttached(_))));
            }
            Case::Missing | Case::Error => {
                assert!(targets.is_empty());
                assert!(calls.is_empty());
                let expected = if case == Case::Missing {
                    "execution worktree is unavailable"
                } else {
                    "observation failed"
                };
                let failure = facts
                    .iter()
                    .find_map(|record| match &record.fact {
                        NodeFact::RuntimeFailureObserved(error)
                            if record.meta.node_execution_id == next =>
                        {
                            Some(error)
                        }
                        _ => None,
                    })
                    .expect("起動失敗を今回の Node に記録する");
                assert!(failure.reason.contains(expected), "{failure:?}");
            }
        }
    }
}

use super::super::test_helpers::Gateway;
use crate::domain::workflow as wf;
use wf::entities::workflow_execution::{
    test_helpers::{definition_fixture as fixture, id_source, new_definition_id},
    ExecutionAdvanceDecision, ExecutionTree, ExecutionTreeRestore, NodeStart,
};

#[async_trait::async_trait]
impl wf::CommandProcessService for Gateway {
    fn start(&self, _: &wf::CommandLaunch) -> Result<wf::SpawnedCommand, wf::WorkflowError> {
        Ok(wf::SpawnedCommand { shell: "sh".into() })
    }
    async fn wait_exit(&self, _: &wf::NodeExecutionId) -> wf::CommandExit {
        std::future::pending().await
    }
    fn stop(&self, _: &wf::NodeExecutionId) {
        unreachable!()
    }
    fn abort(&self, _: &wf::NodeExecutionId) {
        unreachable!()
    }
}

fn execution(nodes: Vec<wf::NodeDefinition>) -> ExecutionTree {
    let definition = fixture::workflow("wf", nodes)
        .load(&mut new_definition_id)
        .unwrap();
    let mut restore = ExecutionTreeRestore::started(TREE.into(), definition);
    restore.worktree_path = "/repo".into();
    ExecutionTree::restore_runtime(restore)
}

fn started(nodes: Vec<wf::NodeDefinition>) -> (ExecutionTree, Vec<NodeStart>) {
    let mut tree = execution(nodes);
    let ExecutionAdvanceDecision::StartNodes(starts) = tree
        .start_root(&mut id_source(), &mut new_definition_id, 1.)
        .unwrap()
        .decision
    else {
        panic!("expected starts")
    };
    (tree, starts)
}

fn implement(name: &str) -> wf::NodeDefinition {
    let mut agent = fixture::codex_session(name);
    let wf::NodeKind::Session { spec, .. } = &mut agent.kind else {
        unreachable!()
    };
    spec.prompts.user = vec!["implement".into()];
    agent
}

async fn progress_after_prompt_removal(
) -> (super::ExecutionProgressUsecase, std::sync::Arc<Gateway>) {
    use crate::usecase::workflow::test_helpers::{test_origins, FakePromptFileRepository};
    let source = FakePromptFileRepository::default();
    source
        .prompts
        .lock()
        .unwrap()
        .insert("implement".into(), "saved at start".into());
    let mut tree = execution(vec![implement("main")]);
    let paths = tree
        .workflow_definition()
        .unwrap()
        .referenced_prompts()
        .into_iter()
        .collect();
    let prompts =
        crate::usecase::workflow::prompt::resolve_prompts(paths, &test_origins(), &source)
            .await
            .unwrap();
    let (start, _) = tree
        .start(&mut id_source(), &mut new_definition_id, &prompts, 1.)
        .unwrap();
    let stored = start.prompts().contents().clone();
    source.prompts.lock().unwrap().clear();
    super::super::test_helpers::progress_with_prompts(tree, Case::Lost, stored)
}

#[tokio::test]
async fn test_サーバ再起動_開始時に記録した本文で新しい会話を準備する() {
    use crate::usecase::workflow::startup::WorkflowStartupUsecase;
    use crate::usecase::workflow::test_helpers::startup::Repository;
    // Given
    let (progress, gateway) = progress_after_prompt_removal().await;
    let startup = WorkflowStartupUsecase::new(std::sync::Arc::new(Repository), progress);
    let retrying = crate::test_support::retry::test_retrying();
    // When
    startup.recover(&retrying).await.unwrap();
    // Then
    assert_saved_instruction(&gateway);
}

#[tokio::test]
async fn test_アーカイブ復元_本文の削除後も開始時の指示で会話を起動する() {
    use crate::usecase::workflow::runtime_command::runtime_command_tests::tests::test_runtime;
    use crate::usecase::workspace_state::{
        session_tabs::SessionTabsUsecase, test_support::MemoryWorkspaceStateRepository,
    };
    use crate::usecase::workspace_tree::test_support::TestWorkspaceTreeRepository;
    // Given
    let (progress, gateway) = progress_after_prompt_removal().await;
    let mut runtime = test_runtime();
    runtime.progress = progress;
    runtime.execution_archives = gateway.clone();
    runtime.session_tabs = SessionTabsUsecase::new(
        std::sync::Arc::new(MemoryWorkspaceStateRepository::default()),
        TestWorkspaceTreeRepository::with_execution(TREE),
        crate::test_support::state_subscription::test_subscriptions(),
    );
    let id = wf::ExecutionTreeId::new(TREE).unwrap();
    wf::ExecutionTreeArchiveRepository::archive(gateway.as_ref(), &id, 2.)
        .await
        .unwrap();
    // When
    runtime.restore_execution_tree(TREE).await.unwrap();
    // Then
    assert_saved_instruction(&gateway);
}

fn assert_saved_instruction(gateway: &Gateway) {
    assert_eq!(*gateway.calls.lock().unwrap(), ["prepare", "activate"]);
    let instructions = gateway.instructions.lock().unwrap();
    assert_eq!(instructions.len(), 1);
    assert!(instructions[0].starts_with("saved at start\n"));
}

#[tokio::test]
async fn test_起動_本文の一時的な読取失敗は該当会話だけを再試行し並列のコマンドは起動する() {
    // Given
    let main = fixture::fanout(
        "main",
        vec![
            wf::FanoutChild::reference("agent"),
            wf::FanoutChild::reference("check"),
        ],
    );
    let (tree, starts) = started(vec![
        main,
        implement("agent"),
        fixture::command("check", "true"),
    ]);
    let node_id = |name: &str| {
        tree.node_executions
            .iter()
            .find(|node| node.node_name == name)
            .unwrap()
            .id
            .clone()
    };
    let agent = node_id("agent");
    let command = node_id("check");
    let (mut progress, gateway) = progress(tree, Case::Lost);
    progress.commands = gateway.clone();
    gateway
        .prompt_busy
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // When
    let retries = progress
        .start_nodes_once(TREE, "/repo", starts)
        .await
        .unwrap();
    // Then
    assert_eq!(retries.len(), 1);
    assert_eq!(retries[0].id, agent);
    let facts = gateway.facts.lock().unwrap();
    assert!(facts.iter().any(|f| f.meta.node_execution_id == agent
        && matches!(f.fact, NodeFact::RuntimeFailureObserved(_))));
    assert!(facts
        .iter()
        .any(|f| f.meta.node_execution_id == command
            && matches!(f.fact, NodeFact::CommandSpawned(_))));
}

#[tokio::test]
async fn test_会話の引き継ぎ_別の作業場所のプロセスを止めて不在を確認してから今回の指示を渡す() {
    for case in [Case::Displaced, Case::Live, Case::StillLive] {
        // Given
        let (tree, starts) = super::super::test_helpers::session_loop(true);
        let next = tree.node_executions.last().unwrap().id.clone();
        let current = tree.execution_worktree_path(&next).unwrap().to_owned();
        let source = tree.node_executions[1].id.clone();
        let previous = tree.execution_worktree_path(&source).unwrap().to_owned();
        assert_ne!(current, previous);
        let (progress, gateway) = progress(tree, case);
        // When
        progress
            .start_nodes_once(TREE, "/repo", starts)
            .await
            .unwrap();
        // Then
        let inherited = gateway
            .facts
            .lock()
            .unwrap()
            .iter()
            .any(|f| matches!(f.fact, NodeFact::SessionInherited(_)));
        let expected_calls: &[&str] = if case == Case::Live {
            &["presence", "stop"]
        } else {
            &["presence", "stop", "presence"]
        };
        assert_eq!(*gateway.process_calls.lock().unwrap(), expected_calls);
        let expected_targets = expected_calls
            .iter()
            .filter(|&&call| call == "presence")
            .map(|_| (source.clone(), Some("agent".into())))
            .collect::<Vec<_>>();
        assert_eq!(*gateway.presence_targets.lock().unwrap(), expected_targets);
        assert_eq!(*gateway.stopped.lock().unwrap(), [source]);
        if case == Case::Displaced {
            assert_eq!(*gateway.created.lock().unwrap(), [current.clone()]);
            assert_eq!(*gateway.observed.lock().unwrap(), [current]);
            assert_eq!(*gateway.targets.lock().unwrap(), [next]);
            assert!(inherited);
        } else {
            assert!(!inherited);
            assert!(gateway.targets.lock().unwrap().is_empty());
        }
    }
}
