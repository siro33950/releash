use super::*;
use crate::adaptor::gateway::workflow::fact_codec;
use crate::domain::provider_lifecycle::ProviderKind;
use crate::domain::workflow::entities::workflow_execution::test_helpers::{
    definition_id_source, new_definition_id,
};

fn round_trip(fact: NodeFact) -> NodeFact {
    let event_type = fact_codec::event_type(&fact);
    let detail = fact_codec::encode_detail(&fact).unwrap();
    fact_codec::decode(event_type, &detail).unwrap()
}

mod vocabulary_tests {
    use super::*;

    #[test]
    fn test_事実語彙_event_typeが固定文字列である() {
        let facts: Vec<NodeFact> = vec![
            NodeFact::Started(StartedFact {
                definition_id: new_definition_id(),
                inheritance: Default::default(),
                parent: None,
                root: None,
            }),
            NodeFact::RepositoryRootObserved("/repo".into()),
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: "s-1".to_string(),
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: false,
            }),
            NodeFact::CommandSpawned(CommandSpawnedFact {
                display_command: "true".to_string(),
                shell: None,
                cwd: None,
            }),
            NodeFact::ProcessExited(ProcessExitedFact {
                failure_kind: None,
                exit_code: Some(0),
                result_summary: None,
                failure_reason: None,
            }),
            NodeFact::RuntimeFailureObserved(RuntimeFailureObservedFact {
                reason: "activation failed".to_string(),
                failure_kind: NodeExecutionFailureKind::InfrastructureCrash,
            }),
            NodeFact::AgentActivityObserved(AgentActivityObservedFact {
                activity: AgentSessionActivity::Working,
            }),
            NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                name: "release review".to_string(),
            }),
            NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                title: "Fix the flaky test".to_string(),
            }),
            NodeFact::SubmitReceived(SubmitReceivedFact { request_id: None }),
            NodeFact::StopReceived(StopReceivedFact {
                activity_after_stop: Default::default(),
                result_summary: None,
                token_usage: None,
            }),
            NodeFact::ArtifactProduced(ArtifactProducedFact {
                contract: None,
                value: WorkflowValue::Null,
                request_id: None,
            }),
            NodeFact::ApprovalGranted(ApprovalGrantedFact { comment: None }),
            NodeFact::SessionContinuationAdmitted(SessionContinuationAdmittedFact {
                session_id: "session-1".into(),
                request_id: "workflow-call-continuation-session-node".into(),
            }),
            NodeFact::AbnormalExitRestartCounted(
                crate::domain::workflow::value_objects::AbnormalExitRestartCount::new(3).unwrap(),
            ),
            NodeFact::RetryRequested,
            NodeFact::ResumeRequested,
            NodeFact::StandaloneSessionNodeCompleted,
            NodeFact::ExecutionCompleted,
            NodeFact::ArchiveRequested(ArchiveRequestedFact {
                archived_at: 12.345678,
            }),
            NodeFact::RestoreRequested,
        ];

        // When / Then: event_type が確定済み語彙と一致する
        assert_eq!(
            facts.iter().map(fact_codec::event_type).collect::<Vec<_>>(),
            vec![
                "started",
                "repository_root_observed",
                "session_attached",
                "command_spawned",
                "process_exited",
                "runtime_failure_observed",
                "agent_activity_observed",
                "session_node_renamed",
                "provider_session_title_observed",
                "submit_received",
                "stop_received",
                "artifact_produced",
                "approval_granted",
                "session_continuation_admitted",
                "abnormal_exit_restart_counted",
                "retry_requested",
                "resume_requested",
                "standalone_session_node_completed",
                "execution_completed",
                "archive_requested",
                "restore_requested",
            ]
        );

        // Then: 全 variant が encode → decode で往復する
        for fact in facts {
            assert_eq!(round_trip(fact.clone()), fact);
        }
    }

    #[test]
    fn test_session表示名事実_1fieldのdetailを保存して往復する() {
        for (fact, field, value) in [
            (
                NodeFact::SessionNodeRenamed(SessionNodeRenamedFact {
                    name: "release review".to_string(),
                }),
                "name",
                "release review",
            ),
            (
                NodeFact::ProviderSessionTitleObserved(ProviderSessionTitleObservedFact {
                    title: "Fix the flaky test".to_string(),
                }),
                "title",
                "Fix the flaky test",
            ),
        ] {
            let detail = fact_codec::encode_detail(&fact).unwrap();
            let stored: serde_json::Value = serde_json::from_str(&detail).unwrap();

            assert_eq!(stored.as_object().unwrap().len(), 1);
            assert_eq!(stored[field], value);
            assert_eq!(round_trip(fact.clone()), fact);
        }
    }

    #[test]
    fn test_活動観測_活動状態だけをdetailへ保存して往復する() {
        for activity in [
            AgentSessionActivity::Working,
            AgentSessionActivity::AwaitingAnswer,
            AgentSessionActivity::AwaitingInstruction,
        ] {
            let fact = NodeFact::AgentActivityObserved(AgentActivityObservedFact { activity });

            let detail = fact_codec::encode_detail(&fact).unwrap();
            let stored: serde_json::Value = serde_json::from_str(&detail).unwrap();

            assert_eq!(fact_codec::event_type(&fact), "agent_activity_observed");
            assert_eq!(stored.as_object().unwrap().len(), 1);
            assert!(stored.get("activity").is_some());
            assert_eq!(round_trip(fact.clone()), fact);
        }
    }

    #[test]
    fn test_事実の復元_未知の種類は本文によらず種類名を返す() {
        // Given
        for (kind, detail) in [
            ("node_completed", "{}"),
            ("abort_requested", "{}"),
            ("abort_requested", r#"{"reason":"user abort"}"#),
        ] {
            // When
            let result = fact_codec::decode(kind, detail);
            // Then
            assert_eq!(
                result,
                Err(NodeFactDecodeError::UnknownEventType(kind.into()))
            );
        }
    }

    #[test]
    fn test_session_attachedの必須session_id欠落はdetail不一致になる() {
        let error =
            fact_codec::decode("session_attached", "{}").expect_err("session_id is required");
        assert!(matches!(
            error,
            NodeFactDecodeError::DetailMismatch { event_type, .. }
                if event_type == "session_attached"
        ));
    }

    #[test]
    fn test_payloadなし事実のdetailはjson_object以外を拒否する() {
        // Given
        for event_type in [
            "retry_requested",
            "resume_requested",
            "restore_requested",
            "execution_completed",
        ] {
            // When / Then
            assert!(fact_codec::decode(event_type, "{}").is_ok());
            for detail in ["not-json", "[]"] {
                let error = fact_codec::decode(event_type, detail)
                    .expect_err("a corrupted detail must not decode");
                assert!(matches!(
                    error,
                    NodeFactDecodeError::DetailMismatch { event_type: actual, .. }
                        if actual == event_type
                ));
            }
        }
    }

    #[test]
    fn test_既知event_typeの追加fieldは前方互換のため無視する() {
        let decoded = fact_codec::decode(
            "command_spawned",
            r#"{"displayCommand":"true","futureField":1}"#,
        )
        .unwrap();
        assert_eq!(
            decoded,
            NodeFact::CommandSpawned(CommandSpawnedFact {
                display_command: "true".to_string(),
                shell: None,
                cwd: None,
            })
        );
    }
}

mod detail_round_trip_tests {
    use super::*;
    use crate::domain::workflow::{ExecutionTreeLaunch, NodeDefinition, WorkflowDefinitionContent};

    #[test]
    fn test_rootのstarted_workflow構成が定義snapshotごと往復する() {
        // Given: workflow 木の root started
        let workflow = WorkflowDefinitionContent {
            name: "review".to_string(),
            description: String::new(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                ..NodeDefinition::default()
            }],
            entry: "main".to_string(),
        }
        .load(&mut definition_id_source())
        .unwrap();
        let fact = NodeFact::Started(StartedFact {
            definition_id: workflow.entry().clone(),
            inheritance: Default::default(),
            parent: None,
            root: Some(Box::new(TreeRootFact {
                repository_root: None,
                workspace_identity: "/repo".to_string(),
                worktree_path: "/repo".to_string(),
                request: "please review".to_string(),
                workflow_name: "review".to_string(),
                definition: Some(workflow),
                launched_as: ExecutionTreeLaunch::Workflow,
            })),
        });

        // When / Then: 往復で同値
        assert_eq!(round_trip(fact.clone()), fact);
    }

    #[test]
    fn test_rootのstarted_単独session構成が往復する() {
        let fact = SessionExecutionTreeRootFacts::new(
            "session-1",
            new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap()
        .started;
        let detail = fact_codec::encode_detail(&fact).unwrap();
        let encoded: serde_json::Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(
            encoded["root"]["definition"]["entry"],
            encoded["definitionId"]
        );
        assert_eq!(encoded["root"]["definition"]["nodes"][0]["name"], "session");
        assert_eq!(round_trip(fact.clone()), fact);
    }

    #[test]
    fn test_rootのstarted_workflow名を定義外に記録し旧形式も全体読取できる() {
        // Given
        let fact = SessionExecutionTreeRootFacts::new(
            "session-1",
            new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap()
        .started;
        let detail = fact_codec::encode_detail(&fact).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(value["root"]["workflowName"], "session");
        value["root"]
            .as_object_mut()
            .unwrap()
            .remove("workflowName");
        // When / Then
        assert_eq!(
            fact_codec::decode("started", &value.to_string()).unwrap(),
            fact
        );
        value["root"]["workflowName"] = serde_json::json!("recorded-name");
        let NodeFact::Started(started) = fact_codec::decode("started", &value.to_string()).unwrap()
        else {
            panic!()
        };
        assert_eq!(started.root.unwrap().workflow_name, "recorded-name");
    }

    #[test]
    fn test_rootのstarted_provider固有permission値はdetail不一致として拒否する() {
        let fact = SessionExecutionTreeRootFacts::new(
            "session-1",
            new_definition_id(),
            "/repo",
            "/repo",
            ProviderKind::Codex,
            None,
        )
        .unwrap()
        .started;
        let mut detail: serde_json::Value =
            serde_json::from_str(&fact_codec::encode_detail(&fact).unwrap()).unwrap();
        detail["root"]["launchedAs"] = "workflow".into();
        detail["root"]["definition"]["nodes"][0]["kind"]["session"]["permission"] =
            "acceptEdits".into();
        let error = fact_codec::decode("started", &detail.to_string()).unwrap_err();

        assert!(matches!(
            error,
            NodeFactDecodeError::DetailMismatch { event_type, reason }
                if event_type == "started"
                    && reason.contains("invalid session permission 'acceptEdits'")
        ));
    }

    #[test]
    fn test_子のstarted_fanout座標つき親参照が往復する() {
        let fact = NodeFact::Started(StartedFact {
            definition_id: new_definition_id(),
            inheritance: Default::default(),
            parent: Some(ExecutionParentRef::fanout_child(
                NodeExecutionId::new("parent-exec".into()).unwrap(),
                Some(2),
                1,
            )),
            root: None,
        });
        assert_eq!(round_trip(fact.clone()), fact);
    }

    #[test]
    fn test_process_exited_喪失と失敗分類が往復する() {
        let fact = NodeFact::ProcessExited(ProcessExitedFact {
            exit_code: None,
            result_summary: None,
            failure_reason: Some("provider process lost".to_string()),
            failure_kind: Some(NodeExecutionFailureKind::InfrastructureCrash),
        });
        assert_eq!(round_trip(fact.clone()), fact);
    }

    #[test]
    fn test_stop_received_結果summaryとtoken_usageが往復する() {
        let fact = NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: AgentSessionActivity::Working,
            result_summary: Some("done".to_string()),
            token_usage: Some(TokenUsage {
                input_tokens: 10,
                output_tokens: 20,
            }),
        });
        assert_eq!(round_trip(fact.clone()), fact);
    }
}

#[test]
fn test_archive事実codec_精密な時刻を往復する() {
    let fact = NodeFact::ArchiveRequested(ArchiveRequestedFact {
        archived_at: 12.345678,
    });
    let detail = fact_codec::encode_detail(&fact).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&detail).unwrap(),
        serde_json::json!({ "archivedAt": 12.345678 })
    );
    assert_eq!(
        fact_codec::decode("archive_requested", &detail).unwrap(),
        fact
    );
    for invalid in ["null", "[]", "invalid", "{}", "{\"archivedAt\":\"bad\"}"] {
        assert!(fact_codec::decode("archive_requested", invalid).is_err());
    }
}

#[test]
fn test_repository所属の観測事実_往復し欠損と空のpathを拒否する() {
    // Given
    let fact = NodeFact::RepositoryRootObserved("/repo".into());
    // When / Then
    let detail = fact_codec::encode_detail(&fact).unwrap();
    assert_eq!(
        fact_codec::decode(fact_codec::event_type(&fact), &detail).unwrap(),
        fact
    );
    for invalid in [
        "{}",
        "null",
        "[]",
        r#"{"repositoryRoot":null}"#,
        r#"{"repositoryRoot":1}"#,
        r#"{"repositoryRoot":" "}"#,
    ] {
        assert!(fact_codec::decode(fact_codec::event_type(&fact), invalid).is_err());
    }
}

#[test]
fn test_command起動事実_実行環境を往復し旧記録も読める() {
    use super::*;
    // Given
    let fact = NodeFact::CommandSpawned(CommandSpawnedFact {
        display_command: "printf hello".into(),
        shell: Some("/bin/sh".into()),
        cwd: Some("/repo".into()),
    });
    // When / Then
    let encoded = encode_detail(&fact).unwrap();
    assert_eq!(decode("command_spawned", &encoded).unwrap(), fact);
    let old = decode("command_spawned", r#"{"displayCommand":"true"}"#).unwrap();
    assert_eq!(
        old,
        NodeFact::CommandSpawned(CommandSpawnedFact {
            display_command: "true".into(),
            shell: None,
            cwd: None
        })
    );
}

#[test]
fn test_項目定義の作成事実_元の定義idと項目の添字を保持する() {
    // Given
    let fact = NodeFact::ItemDefinitionsCreated(vec![ItemDefinitionRecord {
        child_index: 1,
        id: NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap(),
        source: NodeDefinitionId::new("00000000-0000-4000-8000-000000000002").unwrap(),
        item_index: 3,
    }]);
    // When
    let restored = round_trip(fact.clone());
    // Then
    assert_eq!(restored, fact);
}

#[test]
fn test_ワークフローの値_jsonとの往復で整数の境界と小数を保持する() {
    // Given
    let value = serde_json::json!({"values":[i64::MIN,u64::MAX,0.5,null,true,"日本語"]});
    // When
    let restored = workflow_value_to_json(&workflow_value_from_json(value.clone()));
    // Then
    assert_eq!(restored, value);
}

#[test]
fn test_引き継ぎ事実と開始事実の新旧形式を復元する() {
    use crate::domain::workflow::value_objects::ConversationInheritance;
    // Given
    let inherited = NodeFact::SessionInherited(crate::domain::workflow::SessionInheritedFact {
        session_id: "shared".into(),
        source: NodeExecutionId::new("previous".into()).unwrap(),
    });
    let definition_id = new_definition_id();
    let source = NodeExecutionId::new("previous".into()).unwrap();
    let started = NodeFact::Started(StartedFact {
        definition_id: definition_id.clone(),
        inheritance: ConversationInheritance::Successor {
            source,
            worktree: None,
        },
        parent: None,
        root: None,
    });
    let legacy = serde_json::json!({"definitionId": definition_id.as_str(), "worktree":{"branch":"branch","path":"/isolated"}}).to_string();
    // When
    let wire = fact_codec::encode_detail(&started).unwrap();
    let legacy_expected = NodeFact::Started(StartedFact {
        definition_id,
        inheritance: ConversationInheritance::Never {
            worktree: Some(crate::domain::workflow::IsolatedWorktree {
                branch: "branch".into(),
                path: "/isolated".into(),
            }),
        },
        parent: None,
        root: None,
    });
    // Then
    assert_eq!(fact_codec::event_type(&inherited), "session_inherited");
    assert_eq!(round_trip(inherited.clone()), inherited);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&wire).unwrap()["inheritance"],
        serde_json::json!({"successor":{"source":"previous","worktree":null}})
    );
    for (detail, expected) in [(&wire, started), (&legacy, legacy_expected)] {
        assert_eq!(fact_codec::decode("started", detail).unwrap(), expected);
        assert_eq!(
            crate::adaptor::gateway::workflow::stored_definition::decode_terminal_started(detail)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn test_異常終了の再起動回数_範囲外の記録を拒否する() {
    // Given
    for detail in [r#"{"count":0}"#, r#"{"count":5}"#, "{}"] {
        // When
        let result = decode("abnormal_exit_restart_counted", detail);
        // Then
        assert!(matches!(
            result,
            Err(NodeFactDecodeError::DetailMismatch { .. })
        ));
    }
}

#[test]
fn test_旧開始事実_固定の印がなくても単独sessionとcommandの定義を読み戻す() {
    use crate::domain::workflow::entities::workflow_execution::test_helpers::{
        definition_fixture::{command, workflow},
        execution_from_definition, id_source,
    };
    // Given
    let standalone = SessionExecutionTreeRootFacts::new(
        "session-1",
        new_definition_id(),
        "/repo",
        "/repo",
        ProviderKind::Codex,
        None,
    )
    .unwrap()
    .started;
    let mut tree = execution_from_definition(workflow("task", vec![command("main", "true")]));
    let started = tree
        .start_root(&mut id_source(), &mut new_definition_id, 1.0)
        .unwrap();
    for (fact, rebuilt) in [(&standalone, true), (&started.facts[0].fact, false)] {
        let mut detail: serde_json::Value =
            serde_json::from_str(&encode_detail(fact).unwrap()).unwrap();
        assert_eq!(
            detail["root"]["definition"]
                .as_object_mut()
                .unwrap()
                .remove("prompts_fixed"),
            Some(true.into())
        );
        // When
        let NodeFact::Started(restored) = decode("started", &detail.to_string()).unwrap() else {
            panic!("expected started")
        };
        // Then
        let definition = restored.root.unwrap().definition.unwrap();
        assert_eq!(definition.prompts_fixed(), rebuilt);
        assert!(definition.entry_node().is_some());
    }
}

#[test]
fn test_停止の再生_活動を持たない旧形式は指示待ちになる() {
    // Given
    let detail = "{}";
    // When
    let fact = decode(STOP_RECEIVED_EVENT_TYPE, detail).unwrap();
    // Then
    assert!(matches!(
        fact,
        NodeFact::StopReceived(StopReceivedFact {
            activity_after_stop: AgentSessionActivity::AwaitingInstruction,
            ..
        })
    ));
}

#[test]
fn test_保存した会話の範囲_省略は毎回新規とし旧宣言と未知の値を拒否する() {
    use crate::domain::workflow::SessionLifetime;
    // Given
    let session = serde_json::json!({"session":{"provider":"codex"}});
    // When
    let omitted = serde_json::from_value::<ResolvedNodeKind>(session.clone()).unwrap();
    // Then
    assert!(matches!(
        omitted,
        ResolvedNodeKind::Session {
            conversation_lifetime: SessionLifetime::Transient,
            ..
        }
    ));
    for lifetime in [
        SessionLifetime::Transient,
        SessionLifetime::Scoped,
        SessionLifetime::Singleton,
    ] {
        // Given
        let mut stored = session.clone();
        stored["session"]["conversation_lifetime"] = serde_json::json!(lifetime.as_str());
        // When
        let kind = serde_json::from_value::<ResolvedNodeKind>(stored).unwrap();
        let encoded = serde_json::to_value(&kind).unwrap();
        // Then
        assert!(
            matches!(kind, ResolvedNodeKind::Session { conversation_lifetime, .. } if conversation_lifetime == lifetime)
        );
        assert_eq!(
            encoded["session"]["conversation_lifetime"],
            lifetime.as_str()
        );
    }
    for (key, value) in [
        ("lifetime", "singleton"),
        ("conversation_lifetime", "forever"),
    ] {
        // Given
        let mut invalid = session.clone();
        invalid["session"][key] = serde_json::json!(value);
        // When
        let result = serde_json::from_value::<ResolvedNodeKind>(invalid);
        // Then
        assert!(result.is_err());
    }
}
