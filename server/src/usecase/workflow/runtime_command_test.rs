pub(crate) mod tests {
    use super::super::*;
    use std::sync::Mutex;

    mod runtime_command_tests {
        use super::*;
        use crate::domain::failure::{
            StorageFailure, StorageFailureSource, TechnicalFailureNature,
        };
        use crate::usecase::agent_session::{
            StartedExecutionTreeRegistrar, StartedExecutionTreeRegistrationError,
        };
        use crate::usecase::provider_lifecycle::{
            ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
        };

        #[tokio::test]
        async fn test_workflow診断失敗_stopと起動登録を拒否する() {
            // Given
            let gateway = Arc::new(TestTrees {
                failure: Some(WorkflowError::Diagnostics(Vec::new())),
                ..Default::default()
            });
            let usecase = runtime(
                gateway,
                crate::test_support::state_subscription::test_subscriptions(),
            );
            // When / Then
            assert_eq!(ProviderExecutionTreeStopTransaction::commit_provider_stop(
                &usecase, ProviderExecutionTreeStopCommand {
                    tree_id: TREE.into(), node_execution_id: "node".into(),
                    agent_session_id: "session".into(), binding_id: "binding".into(),
                }, Vec::new(),
            ).await.err().unwrap(), crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::InvalidInput);
            assert_eq!(
                StartedExecutionTreeRegistrar::register_started_execution_tree(&usecase, TREE)
                    .await
                    .unwrap_err(),
                StartedExecutionTreeRegistrationError::Corrupt
            );
        }

        #[tokio::test]
        async fn test_workflow失敗_stopと起動登録で元の分類を保持する() {
            // Given
            for error in [
                WorkflowError::from(crate::common::operation_context::OperationStopped::Expired),
                WorkflowError::from(crate::common::operation_context::OperationStopped::Cancelled),
                WorkflowError::technical("internal"),
                WorkflowError::Editor(crate::domain::external_editor::EditorError::Launch(
                    "launch".into(),
                )),
                WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                    crate::domain::failure::StorageFailure::from(
                        crate::domain::local_event::CommitBatchError::QueueBusy,
                    )
                    .with_message("busy"),
                )),
                WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                    crate::domain::failure::StorageFailure::from(
                        crate::domain::failure::TechnicalFailure {
                            nature: crate::domain::failure::TechnicalFailureNature::TimedOut,
                            message: "failure".into(),
                        },
                    )
                    .with_message("expired"),
                )),
                WorkflowError::Technical(crate::domain::workflow::WorkflowTechnicalFailure::Store(
                    crate::domain::failure::StorageFailure::from(
                        crate::domain::local_event::CommitBatchError::PayloadConflict,
                    )
                    .with_message("repair"),
                )),
            ] {
                let expected = match &error {
                    WorkflowError::Technical(
                        crate::domain::workflow::WorkflowTechnicalFailure::Store(failure),
                    ) => failure.clone(),
                    error => StorageFailure {
                        nature: match error {
                            WorkflowError::Technical(
                                crate::domain::workflow::WorkflowTechnicalFailure::Failure(failure),
                            ) => failure.nature,
                            _ => TechnicalFailureNature::Other,
                        },
                        source: StorageFailureSource::Workflow(Box::new(error.clone())),
                        context: None,
                    },
                };
                let gateway = Arc::new(TestTrees {
                    failure: Some(error),
                    ..Default::default()
                });
                let usecase = runtime(
                    gateway,
                    crate::test_support::state_subscription::test_subscriptions(),
                );
                // When / Then
                let stop = ProviderExecutionTreeStopTransaction::commit_provider_stop(
                    &usecase,
                    ProviderExecutionTreeStopCommand {
                        tree_id: TREE.into(),
                        node_execution_id: "node".into(),
                        agent_session_id: "session".into(),
                        binding_id: "binding".into(),
                    },
                    Vec::new(),
                );
                if expected.nature == TechnicalFailureNature::Transient {
                    assert!(
                        tokio::time::timeout(std::time::Duration::from_millis(100), stop)
                            .await
                            .is_err()
                    );
                } else {
                    assert_eq!(
                stop.await.err().unwrap(),
                crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::Store(
                    expected.clone()
                )
            );
                }
                assert_eq!(
                    match StartedExecutionTreeRegistrar::register_started_execution_tree(
                        &usecase, TREE
                    )
                    .await
                    .unwrap_err()
                    {
                        StartedExecutionTreeRegistrationError::Store(failure) => failure,
                        error => panic!("unexpected error: {error:?}"),
                    },
                    expected
                );
            }
        }
    }

    const TREE: &str = "00000000-0000-4000-8000-000000000001";
    use crate::domain::workflow::entities::workflow_execution::ExecutionTree;
    use crate::domain::workflow::{
        ExecutionTreeId, ExecutionTreeRepository, ExecutionTreeRevision, NodeExecutionId,
        PendingNodeFact,
    };
    #[derive(Default)]
    pub(crate) struct TestTrees {
        calls: Mutex<Vec<&'static str>>,
        failure: Option<WorkflowError>,
        execution: Option<ExecutionTree>,
    }
    #[async_trait::async_trait]
    impl ExecutionTreeRepository for TestTrees {
        fn next_id(&self) -> ExecutionTreeId {
            ExecutionTreeId::new(TREE).unwrap()
        }
        async fn append_start(&self, facts: &[PendingNodeFact]) -> Result<(), WorkflowError> {
            assert!(facts
                .iter()
                .any(|f| matches!(f.fact, crate::domain::workflow::NodeFact::Started(_))));
            self.calls.lock().unwrap().push("start");
            Ok(())
        }
        async fn find(
            &self,
            _: &ExecutionTreeId,
        ) -> Result<Option<(ExecutionTree, ExecutionTreeRevision)>, WorkflowError> {
            self.calls.lock().unwrap().push("load_active");
            if let Some(error) = &self.failure {
                return Err(error.clone());
            }
            Ok(self
                .execution
                .clone()
                .map(|tree| (tree, ExecutionTreeRevision::new(1))))
        }
        async fn find_tree_id_of_node(
            &self,
            _: &NodeExecutionId,
        ) -> Result<Option<ExecutionTreeId>, WorkflowError> {
            self.calls.lock().unwrap().push("find_tree");
            Ok(None)
        }
        async fn append(
            &self,
            _: &ExecutionTreeId,
            revision: ExecutionTreeRevision,
            facts: &[PendingNodeFact],
        ) -> Result<ExecutionTreeRevision, WorkflowError> {
            assert!(facts
                .iter()
                .any(|f| matches!(f.fact, crate::domain::workflow::NodeFact::StopReceived(_))));
            self.calls.lock().unwrap().push("commit");
            Ok(ExecutionTreeRevision::new(
                revision.get() + facts.len() as i64,
            ))
        }
    }

    pub(crate) fn runtime(
        trees: Arc<TestTrees>,
        subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> WorkflowRuntimeUsecase {
        use crate::usecase::workflow::test_helpers::{
            definition, test_progress, FakeDefinitionRepository, FakeFacetRepository,
            NoopArchiveRepository,
        };
        let definitions = Arc::new(FakeDefinitionRepository::default());
        use crate::domain::workflow::{
            ChildEntry, CommandSpec, FanoutSpec, ItemsSource, NodeDefinition, NodeKind,
            WorkflowDefinitionContent,
        };
        let workflow = WorkflowDefinitionContent {
            name: "wf".into(),
            description: "test".into(),
            nodes: vec![
                NodeDefinition {
                    name: "main".into(),
                    kind: NodeKind::Fanout(FanoutSpec {
                        children: vec![ChildEntry::reference("leaf")],
                        items: Some(ItemsSource::Literal(vec![])),
                    }),
                    ..Default::default()
                },
                NodeDefinition {
                    name: "leaf".into(),
                    kind: NodeKind::Command(CommandSpec {
                        command: "true".into(),
                        env: Default::default(),
                    }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        definitions.insert("wf", definition(workflow));
        WorkflowRuntimeUsecase::new_with_worktree_operations(
            crate::test_support::retry::test_retrying(),
            test_progress(
                trees,
                subscriptions,
                Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
            ),
            crate::test_support::terminal_config(""),
            Arc::new(NoopArchiveRepository),
            Default::default(),
            crate::usecase::workspace_state::test_support::test_session_tabs(),
            Arc::new(
                crate::usecase::agent_session::test_helpers::FixedAvailability {
                    available: true,
                    checks: Default::default(),
                },
            ),
            Arc::new(FakeFacetRepository::default()),
            definitions,
            Arc::new(crate::usecase::workflow::test_helpers::TestWorkflowServices),
        )
    }
    pub(crate) fn test_runtime() -> WorkflowRuntimeUsecase {
        runtime(
            Default::default(),
            crate::test_support::state_subscription::test_subscriptions(),
        )
    }

    #[tokio::test]
    async fn test_会話の再開_自動再試行の最終失敗と置き換えた会話の停止を待つ() {
        use crate::usecase::agent_session::SessionResumeOutcome;
        use crate::usecase::workflow::execution_progress::test_helpers as sessions;
        use std::sync::atomic::Ordering;
        for retry in [true, false] {
            // Given
            let (progress, gateway) = sessions::lost_session();
            gateway.retry_failure.store(retry, Ordering::SeqCst);
            gateway.block_stop.store(!retry, Ordering::SeqCst);
            let mut runtime = test_runtime();
            runtime.progress = progress.clone();
            runtime.control_plane = WorkflowControlPlaneUsecase::new(
                crate::test_support::retry::test_retrying(),
                progress,
                crate::test_support::terminal_config(""),
            );
            // When
            let result = runtime.resume_session(ResumeSessionCommand {
                execution_id: sessions::TREE.into(),
                session_id: "agent".into(),
            });
            tokio::pin!(result);
            tokio::select! {
                outcome = &mut result => panic!("returned early: {outcome:?}"),
                _ = gateway.blocked.notified() => {},
                _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => panic!("not blocked"),
            }
            // Then
            assert!(futures_util::poll!(&mut result).is_pending());
            // When
            gateway.release.notify_one();
            let outcome = result.await.unwrap();
            // Then
            assert!(gateway.process_calls.lock().unwrap().contains(&"stop"));
            if retry {
                assert_eq!(*gateway.calls.lock().unwrap(), ["prepare", "prepare"]);
                let SessionResumeOutcome::AttemptNotStarted {
                    failure: WorkflowError::RestartedAttemptNotStarted(reason),
                } = outcome
                else {
                    panic!("expected failure: {outcome:?}")
                };
                assert!(reason.contains("last failure"), "{reason}");
            } else {
                assert!(matches!(
                    outcome,
                    SessionResumeOutcome::AttemptRestarted { .. }
                ));
            }
        }
    }
    #[tokio::test]
    async fn test_provider停止_記録では進めず返した処理で実行木を進める() {
        use crate::domain::workflow::entities::workflow_execution::{
            ExecutionTree, ExecutionTreeRestore,
        };
        use crate::usecase::provider_lifecycle::{
            ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
        };
        // Given
        use crate::domain::workflow::{
            NodeDefinition, NodeKind, SessionSpec, WorkflowDefinitionContent,
        };
        let definition = WorkflowDefinitionContent { name: "test".into(), description: "test".into(), nodes: vec![NodeDefinition { name: "main".into(), kind: NodeKind::Session(SessionSpec { provider: crate::domain::provider_lifecycle::ProviderKind::Codex, ..Default::default() }),  ..Default::default() }],  ..Default::default() }.load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::definition_id_source()).unwrap();
        let mut execution =
            ExecutionTree::restore_runtime(ExecutionTreeRestore::started(TREE.into(), definition));
        let id = NodeExecutionId::new("node".into()).unwrap();
        execution.start_root(&mut || id.clone(), &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id, 1.0).unwrap();
        execution.attach_prepared_session(&crate::domain::workflow::entities::workflow_execution::test_helpers::prepared_for_node(&execution,&id, "session".into()),2.0)
            .unwrap();
        {
            let gateway = Arc::new(TestTrees {
                execution: Some(execution),
                ..Default::default()
            });
            let subscriptions = crate::test_support::state_subscription::test_subscriptions();
            let mut changes = crate::test_support::state_subscription::changes(&subscriptions);
            let usecase = runtime(gateway.clone(), subscriptions);
            // When
            let follow_up = usecase
                .commit_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        tree_id: TREE.into(),
                        node_execution_id: "node".into(),
                        agent_session_id: "session".into(),
                        binding_id: "binding".into(),
                    },
                    Vec::new(),
                )
                .await
                .unwrap();
            // Then
            assert_eq!(
                *gateway.calls.lock().unwrap(),
                vec!["load_active", "commit"]
            );
            assert!(changes.try_recv().is_err());
            follow_up.await.unwrap();
            assert!(changes.try_recv().is_ok());
        }
    }

    #[tokio::test]
    async fn test_provider停止_記録がなければ後続処理を呼ばず成功する() {
        use crate::usecase::provider_lifecycle::{
            ProviderExecutionTreeStopCommand, ProviderExecutionTreeStopTransaction,
        };
        // Given
        let gateway = Arc::new(TestTrees {
            ..Default::default()
        });
        let usecase = runtime(
            gateway.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
        );
        // When
        let follow_up = usecase
            .commit_provider_stop(
                ProviderExecutionTreeStopCommand {
                    tree_id: TREE.into(),
                    node_execution_id: "node".into(),
                    agent_session_id: "session".into(),
                    binding_id: "binding".into(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        let result = follow_up.await;
        // Then
        assert_eq!(result, Ok(()));
        assert_eq!(*gateway.calls.lock().unwrap(), vec!["load_active"]);
    }

    #[tokio::test]
    async fn runtime_usecase_delegates_runtime_commands() {
        let gateway = Arc::new(TestTrees::default());
        let usecase = runtime(
            gateway.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
        );

        let repo = tempfile::tempdir().unwrap();
        git2::Repository::init(repo.path()).unwrap();
        let id = usecase
            .start_execution(StartExecutionCommand {
                workflow_name: "wf".into(),
                worktree_path: repo.path().to_str().unwrap().into(),
                request: None,
            })
            .await
            .unwrap();
        assert_eq!(id, TREE);
        assert_eq!(*gateway.calls.lock().unwrap(), ["start"]);
    }

    #[tokio::test]
    async fn start_execution_rejects_invalid_workflow_name_before_gateway() {
        let gateway = Arc::new(TestTrees::default());
        let usecase = runtime(
            gateway.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
        );

        let err = usecase
            .start_execution(StartExecutionCommand {
                workflow_name: "bad name!".to_string(),
                worktree_path: "/tmp/wt".to_string(),
                request: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(err, WorkflowError::Validation(_)));
        assert!(gateway.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn runtime_preflight_rejects_invalid_mutations_before_gateway() {
        let gateway = Arc::new(TestTrees::default());
        let usecase = runtime(
            gateway.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
        );

        let approval_err = usecase
            .resolve_approval(ApprovalCommand {
                execution_id: "00000000-0000-0000-0000-000000000001".to_string(),
                node_name: " ".to_string(),
                node_execution_id: None,
                comment: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(approval_err, WorkflowError::Validation(_)));

        let submit_err = usecase
            .submit_output(SubmitOutputCommand {
                node_execution_id: "node-execution-1".to_string(),
                artifact: Some(crate::usecase::workflow::command::SubmitOutputArtifact {
                    contract: " ".to_string(),
                    value: crate::domain::workflow::WorkflowValue::Object(Default::default()),
                }),
            })
            .await
            .unwrap_err();
        assert!(matches!(submit_err, WorkflowError::Validation(_)));

        assert!(gateway.calls.lock().unwrap().is_empty());
    }
}
