pub(crate) mod tests {
    use crate::test_support::agent_session::conversation_after_stop;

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
                    conversation_after_stop: conversation_after_stop("session"), binding_id: "binding".into(),
                }, Vec::new(),
            ).await.err().unwrap(), crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecaseError::InvalidInput);
            assert_eq!(
                StartedExecutionTreeRegistrar::register_started_execution_tree(&usecase, TREE)
                    .await
                    .unwrap_err(),
                StartedExecutionTreeRegistrationError::Corrupt
            );
        }

        #[tokio::test(start_paused = true)]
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
                        conversation_after_stop: conversation_after_stop("session"),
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
        started_prompts:
            Mutex<std::collections::BTreeMap<crate::domain::workflow::PromptPath, String>>,
        calls: Mutex<Vec<&'static str>>,
        failure: Option<WorkflowError>,
        execution: Option<ExecutionTree>,
        started: Mutex<Option<ExecutionTree>>,
    }
    #[async_trait::async_trait]
    impl ExecutionTreeRepository for TestTrees {
        fn next_id(&self) -> ExecutionTreeId {
            ExecutionTreeId::new(TREE).unwrap()
        }
        async fn find_started_prompts<'a>(
            &self,
            tree: &'a ExecutionTree,
        ) -> Result<crate::domain::workflow::StartedPrompts<'a>, WorkflowError> {
            tree.started_prompts(self.started_prompts.lock().unwrap().clone())
        }
        async fn append_start(
            &self,
            start: &crate::domain::workflow::ExecutionTreeStart<'_>,
        ) -> Result<(), WorkflowError> {
            *self.started_prompts.lock().unwrap() = start.prompts().contents().clone();
            let facts = start.facts();
            assert!(facts
                .iter()
                .any(|f| matches!(f.fact, crate::domain::workflow::NodeFact::Started(_))));
            let records = facts
                .iter()
                .enumerate()
                .map(|(i, f)| crate::domain::workflow::NodeFactRecord {
                    seq: i as i64 + 1,
                    timestamp_ms: (f.timestamp * 1000.0) as i64,
                    meta: f.meta.clone(),
                    fact: f.fact.clone(),
                })
                .collect::<Vec<_>>();
            *self.started.lock().unwrap() = Some(
                crate::domain::workflow::services::fact_replay::fold_execution_tree(TREE, &records)
                    .unwrap()
                    .unwrap()
                    .aggregate,
            );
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
                .or_else(|| self.started.lock().unwrap().clone())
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
            assert!(facts.iter().any(|f| matches!(
                f.fact,
                crate::domain::workflow::NodeFact::StopReceived(_)
                    | crate::domain::workflow::NodeFact::SessionAttached(_)
            )));
            self.calls.lock().unwrap().push("commit");
            Ok(ExecutionTreeRevision::new(
                revision.get() + facts.len() as i64,
            ))
        }
    }

    use crate::usecase::workflow::test_helpers::{
        definition, test_progress_with_sessions, FakeDefinitionRepository,
        FakePromptFileRepository, NoopArchiveRepository,
    };

    pub(crate) fn runtime(
        trees: Arc<TestTrees>,
        subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
    ) -> WorkflowRuntimeUsecase {
        let definitions = Arc::new(FakeDefinitionRepository::default());
        use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
        use crate::domain::workflow::WorkflowDefinitionContent;
        let workflow = fixture::workflow("wf", vec![fixture::codex_session("main")]);
        definitions.insert(
            "bad name!",
            definition(WorkflowDefinitionContent {
                name: "bad name!".into(),
                ..workflow.clone()
            }),
        );
        definitions.insert("wf", definition(workflow));
        runtime_with_repositories(
            trees,
            subscriptions,
            definitions,
            Arc::new(FakePromptFileRepository::default()),
        )
    }

    fn runtime_with_repositories(
        trees: Arc<TestTrees>,
        subscriptions: crate::usecase::state_subscription::StateSubscriptionUsecase,
        definitions: Arc<FakeDefinitionRepository>,
        prompts: Arc<FakePromptFileRepository>,
    ) -> WorkflowRuntimeUsecase {
        WorkflowRuntimeUsecase::new_with_worktree_operations(
            crate::test_support::retry::test_retrying(),
            test_progress_with_sessions(
                Arc::new(
                    crate::usecase::workflow::test_helpers::RecordingWorkflowAgentSessions::default(
                    ),
                ),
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
            prompts,
            crate::usecase::workflow::test_helpers::test_origins(),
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

    #[tokio::test(start_paused = true)]
    async fn test_異常終了_待機中にサーバが受付を停止したら新しい試行を作らない() {
        use crate::domain::agent_session::test_helpers::abnormal_exit;
        use crate::usecase::workflow::execution_progress::test_helpers as sessions;
        // Given
        let (progress, gateway) = sessions::lost_session();
        let mut runtime = test_runtime();
        runtime.progress = progress.clone();
        runtime.control_plane = WorkflowControlPlaneUsecase::new(
            crate::test_support::retry::test_retrying(),
            progress,
            crate::test_support::terminal_config(""),
        );
        let exit = abnormal_exit(sessions::TREE, "agent");
        // When
        let start = tokio::time::Instant::now();
        let restart = runtime.restart_after_abnormal_exit(sessions::TREE, &exit);
        tokio::pin!(restart);
        assert!(futures_util::poll!(&mut restart).is_pending());
        assert_eq!(gateway.reads.load(std::sync::atomic::Ordering::SeqCst), 1);
        sessions::stop_daemon(&runtime.progress).await;
        let result = restart.await;
        // Then
        assert_eq!(result, Ok(()));
        assert!(start.elapsed() >= std::time::Duration::from_secs(1));
        assert!(gateway.facts.lock().unwrap().is_empty());
        assert!(gateway.calls.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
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
        let definition = WorkflowDefinitionContent { name: "test".into(), description: "test".into(), nodes: vec![NodeDefinition { name: "main".into(), kind: NodeKind::Session{spec:SessionSpec { provider: crate::domain::provider_lifecycle::ProviderKind::Codex, ..Default::default() },artifact:None},  ..Default::default() }],  ..Default::default() }.load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::definition_id_source()).unwrap();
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
            let commit = usecase
                .commit_provider_stop(
                    ProviderExecutionTreeStopCommand {
                        tree_id: TREE.into(),
                        node_execution_id: "node".into(),
                        conversation_after_stop: conversation_after_stop("session"),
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
            assert!(matches!(
                changes.try_recv(),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty)
            ));
            assert_eq!(commit.received_stop.unwrap().agent_session_id(), "session");
            commit.follow_up.await.unwrap();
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
        let commit = usecase
            .commit_provider_stop(
                ProviderExecutionTreeStopCommand {
                    tree_id: TREE.into(),
                    node_execution_id: "node".into(),
                    conversation_after_stop: conversation_after_stop("session"),
                    binding_id: "binding".into(),
                },
                Vec::new(),
            )
            .await
            .unwrap();
        let result = commit.follow_up.await;
        // Then
        assert!(commit.received_stop.is_none());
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

        let id = usecase
            .start_execution(StartExecutionCommand {
                workflow_name: "wf".into(),
                worktree_path: "/tmp/wt".into(),
                request: None,
            })
            .await
            .unwrap();
        assert_eq!(id, TREE);
        assert_eq!(
            *gateway.calls.lock().unwrap(),
            [
                "start",
                "load_active",
                "load_active",
                "load_active",
                "commit"
            ]
        );
    }

    #[tokio::test]
    async fn test_起動_不正なファイル名の定義を診断して記録しない() {
        // Given
        let gateway = Arc::new(TestTrees::default());
        let usecase = runtime(
            gateway.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
        );

        // When
        let err = usecase
            .start_execution(StartExecutionCommand {
                workflow_name: "bad name!".to_string(),
                worktree_path: "/tmp/wt".to_string(),
                request: None,
            })
            .await
            .unwrap_err();

        // Then
        assert!(
            matches!(err, WorkflowError::Diagnostics(items) if items.len()==1 && items[0].code()=="WFN001" && items[0].file.as_ref().unwrap().relative_path()=="bad name!.yml")
        );
        assert!(gateway.calls.lock().unwrap().is_empty());
    }

    fn workflow_with_review() -> crate::domain::workflow::WorkflowDefinitionContent {
        use crate::domain::workflow::entities::workflow_execution::test_helpers::definition_fixture as fixture;
        use crate::domain::workflow::{InputParam, NodeKind};
        let mut agent = fixture::codex_session("agent");
        let NodeKind::Session { spec, .. } = &mut agent.kind else {
            unreachable!()
        };
        spec.prompts.user = vec!["review".into()];
        agent.input.push(InputParam {
            name: "task".into(),
            contract: None,
        });
        let main = fixture::fanout(
            "main",
            vec![crate::domain::workflow::FanoutChild {
                approval: false,
                isolated: false,
                name: "agent".into(),
                inputs: vec![(
                    "task".into(),
                    crate::domain::workflow::ValueRef::new("request"),
                )],
                each: None,
            }],
        );
        fixture::workflow("wf", vec![main, agent])
    }

    #[tokio::test]
    async fn test_起動_信用した場合だけ同名の定義とファセットをリポジトリから使う() {
        use crate::domain::workflow::{
            DefinitionOrigin, ManagedWorktree, PromptPath, RepositoryTrust,
        };
        use crate::usecase::workflow::test_helpers::{definition_in, test_origins};
        // Given
        for (path, origin, body) in [
            ("/trusted", DefinitionOrigin::Repository, "repository"),
            ("/declined", DefinitionOrigin::User, "user"),
            ("/undecided", DefinitionOrigin::User, "user"),
        ] {
            let tree = ManagedWorktree::new(path.into(), path.into(), RepositoryTrust::Trusted);
            let origins = test_origins().for_worktree(&tree);
            let definitions = Arc::new(FakeDefinitionRepository::default());
            definitions.insert("wf", definition(workflow_with_review()));
            definitions.insert("repo/wf", definition_in(&origins, workflow_with_review()));
            let prompts = Arc::new(FakePromptFileRepository::default());
            prompts
                .prompts
                .lock()
                .unwrap()
                .insert("review".into(), "user".into());
            prompts
                .repository_prompts
                .lock()
                .unwrap()
                .insert("review".into(), "repository".into());
            let trees = Arc::new(TestTrees::default());
            let runtime = runtime_with_repositories(
                trees.clone(),
                crate::test_support::state_subscription::test_subscriptions(),
                definitions.clone(),
                prompts,
            );
            // When
            runtime
                .start_execution(StartExecutionCommand {
                    workflow_name: "wf".into(),
                    worktree_path: path.into(),
                    request: None,
                })
                .await
                .unwrap();
            // Then
            if origin == DefinitionOrigin::User {
                assert_eq!(
                    definitions.catalog_origins.lock().unwrap()[0].directories(),
                    test_origins().directories()
                );
            }
            assert_eq!(definitions.reads.lock().unwrap()[0].origin(), origin);
            assert_eq!(
                *trees.started_prompts.lock().unwrap(),
                [(PromptPath::new("review").unwrap(), body.into())].into()
            );
        }
    }

    #[tokio::test]
    async fn test_起動_検査に使った本文を読み直さず開始の事実とともに記録する() {
        use crate::domain::workflow::PromptPath;
        // Given
        let definitions = Arc::new(FakeDefinitionRepository::default());
        definitions.insert("wf", definition(workflow_with_review()));
        let prompts = Arc::new(FakePromptFileRepository::default());
        prompts
            .prompts
            .lock()
            .unwrap()
            .insert("review".into(), "review this".into());
        let trees = Arc::new(TestTrees::default());
        let runtime = runtime_with_repositories(
            trees.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
            definitions,
            prompts.clone(),
        );
        // When
        runtime
            .start_execution(StartExecutionCommand {
                workflow_name: "wf".into(),
                worktree_path: "/tmp/wt".into(),
                request: None,
            })
            .await
            .unwrap();
        // Then
        assert_eq!(prompts.read.lock().unwrap().len(), 1);
        assert_eq!(
            *trees.started_prompts.lock().unwrap(),
            [(PromptPath::new("review").unwrap(), "review this".into())].into()
        );
    }

    #[tokio::test]
    async fn test_起動_promptの未定義参照と欠損を診断し実行木を記録しない() {
        // Given
        use crate::domain::workflow::{
            NodeDefinition, NodeKind, SessionPrompts, SessionSpec, WorkflowDefinitionContent,
        };
        let definitions = Arc::new(FakeDefinitionRepository::default());
        let prompts = Arc::new(FakePromptFileRepository::default());
        prompts
            .prompts
            .lock()
            .unwrap()
            .insert("invalid".into(), "{{ unknown }}".into());
        for name in ["invalid", "missing"] {
            definitions.insert(
                name,
                definition(WorkflowDefinitionContent {
                    name: name.into(),
                    nodes: vec![NodeDefinition {
                        name: "main".into(),
                        kind: NodeKind::Session {
                            spec: SessionSpec {
                                prompts: SessionPrompts {
                                    user: vec![if name == "invalid" {
                                        "../invalid".into()
                                    } else {
                                        name.into()
                                    }],
                                    ..Default::default()
                                },
                                ..Default::default()
                            },
                            artifact: None,
                        },
                        ..Default::default()
                    }],
                    ..Default::default()
                }),
            );
        }
        let trees = Arc::new(TestTrees::default());
        let usecase = runtime_with_repositories(
            trees.clone(),
            crate::test_support::state_subscription::test_subscriptions(),
            definitions,
            prompts,
        );
        for (name, code) in [("invalid", "WFS004"), ("missing", "WFR001")] {
            // When
            let result = usecase
                .start_execution(StartExecutionCommand {
                    workflow_name: name.into(),
                    worktree_path: "/tmp/wt".into(),
                    request: None,
                })
                .await;
            // Then
            let WorkflowError::Diagnostics(items) = result.unwrap_err() else {
                panic!("expected diagnostics")
            };
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].code(), code);
            assert!(trees.calls.lock().unwrap().is_empty());
        }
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
    #[tokio::test]
    async fn test_実行指示_有効な定義を開始し不正な名前やcontractを拒否する() {
        // Given
        let runtime = test_runtime();
        let mut command = StartExecutionCommand {
            workflow_name: "wf".into(),
            worktree_path: "/tmp/wt".into(),
            request: None,
        };
        // When / Then
        runtime.start_execution(command.clone()).await.unwrap();
        command.workflow_name = "bad name!".into();
        assert!(matches!(
            runtime.start_execution(command).await,
            Err(WorkflowError::Diagnostics(items)) if items.len()==1 && items[0].code()=="WFN001"
        ));
        let submit = SubmitOutputCommand {
            node_execution_id: "node-execution-1".into(),
            artifact: Some(crate::usecase::workflow::command::SubmitOutputArtifact {
                contract: " ".into(),
                value: crate::domain::workflow::WorkflowValue::Object(Default::default()),
            }),
        };
        assert!(matches!(
            runtime.submit_output(submit).await,
            Err(WorkflowError::Validation(_))
        ));
    }
}
