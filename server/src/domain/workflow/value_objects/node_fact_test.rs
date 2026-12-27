use super::*;

#[test]
fn test_process_exited_終了結果の全項目から異常終了を判定する() {
    let process_exited = |exit_code, failure_reason, failure_kind| ProcessExitedFact {
        exit_code,
        result_summary: None,
        failure_reason,
        failure_kind,
    };

    assert!(!process_exited(Some(0), None, None).is_abnormal());
    assert!(process_exited(Some(1), None, None).is_abnormal());
    assert!(process_exited(None, None, None).is_abnormal());
    assert!(process_exited(Some(0), Some("failed".to_string()), None).is_abnormal());
    assert!(process_exited(
        Some(0),
        None,
        Some(NodeExecutionFailureKind::InfrastructureCrash),
    )
    .is_abnormal());
}

mod session_execution_tree_root_facts_tests {
    use super::*;

    fn definition_id() -> NodeDefinitionId {
        NodeDefinitionId::new("00000000-0000-4000-8000-000000000001").unwrap()
    }

    #[test]
    fn test_session実行木root構築_session_node一個のcanonical事実を返す() {
        let session_id = "session-1";

        let facts = SessionExecutionTreeRootFacts::new(
            session_id,
            definition_id(),
            "workspace-1",
            "/repo",
            ProviderKind::Claude,
            Some("/main-repo".into()),
        )
        .unwrap();

        assert_eq!(facts.meta.tree_id, session_id);
        assert_eq!(facts.meta.node_execution_id.as_str(), session_id);
        assert_eq!(facts.meta.parent_id, None);
        assert_eq!(facts.meta.node_name, "session");
        assert_eq!(facts.meta.kind, NodeKindName::Session);
        assert_eq!(facts.meta.attempt, 1);
        let NodeFact::Started(StartedFact {
            definition_id: started_id,
            inheritance:
                crate::domain::workflow::value_objects::ConversationInheritance::Never {
                    worktree: None,
                },
            parent: None,
            root: Some(root),
        }) = &facts.started
        else {
            panic!("started root fact expected");
        };
        assert_eq!(root.launched_as, ExecutionTreeLaunch::Session);
        assert_eq!(root.repository_root.as_deref(), Some("/main-repo"));
        let workflow = root.definition.as_ref().unwrap();
        assert_eq!(workflow.nodes().len(), 1);
        assert_eq!(workflow.entry(), &definition_id());
        assert_eq!(started_id, workflow.entry());
        let entry = workflow.node(started_id).unwrap();
        assert_eq!(entry.name, "session");
        assert!(entry.completion.require.is_none());
        assert_eq!(entry.session().unwrap().provider, ProviderKind::Claude);
        assert_eq!(
            facts.attached,
            NodeFact::SessionAttached(SessionAttachedFact {
                session_id: session_id.to_string(),
                provider_session_id: None,
                transcript_ref: None,
                initial_instruction_admitted: false,
            })
        );
        assert_eq!(
            facts.node_completed,
            NodeFact::StandaloneSessionNodeCompleted
        );
    }

    #[test]
    fn test_session実行木root構築_空入力と空白だけの入力を各項目で拒否する() {
        // Given
        use SessionExecutionTreeRootFactsError as Error;
        for blank in ["", " \t"] {
            for (session, workspace, worktree, expected) in [
                (blank, "workspace-1", "/repo", Error::SessionId),
                ("session-1", blank, "/repo", Error::WorkspaceIdentity),
                ("session-1", "workspace-1", blank, Error::WorktreePath),
            ] {
                // When
                let error = SessionExecutionTreeRootFacts::new(
                    session,
                    definition_id(),
                    workspace,
                    worktree,
                    ProviderKind::Claude,
                    None,
                )
                .unwrap_err();
                // Then
                assert_eq!(error, expected, "{blank:?}");
            }
        }
    }
}

#[test]
fn test_会話引継ぎ_親に隔離worktreeがあっても引継元の作業場所を使う() {
    use crate::domain::workflow::IsolatedWorktree;
    // Given
    let parent = ConversationInheritance::Fresh {
        worktree: Some(IsolatedWorktree {
            branch: "parent".into(),
            path: "/parent".into(),
        }),
    };
    let source = NodeExecutionId::new("source".into()).unwrap();
    let inherited = IsolatedWorktree {
        branch: "previous".into(),
        path: "/previous".into(),
    };
    for (worktree, path, owns) in [
        (InheritedWorktree::Root, "/root", false),
        (InheritedWorktree::Own(inherited.clone()), "/previous", true),
        (InheritedWorktree::Ancestor(inherited), "/previous", false),
    ] {
        // When
        let successor = ConversationInheritance::Successor {
            source: source.clone(),
            worktree,
        };
        // Then
        assert_eq!(
            ConversationInheritance::effective_worktree_path("/root", [&successor, &parent]),
            path
        );
        assert_eq!(successor.own_worktree().is_some(), owns);
        assert!(successor.worktree_to_create().is_none());
    }
}

#[test]
fn test_続行指示_同じsessionでも呼び出しごとに受理を区別する() {
    // Given
    let node = NodeExecutionId::new("node".into()).unwrap();
    // When
    let fact = SessionContinuationAdmittedFact {
        session_id: "session".into(),
        request_id: SessionContinuationAdmittedFact::call_request_id("session", &node),
    };
    // Then
    assert_eq!(fact.request_id, "workflow-call-continuation-session-node");
    assert!(fact.admits_call(&node));
    assert!(!fact.admits_call(&NodeExecutionId::new("other".into()).unwrap()));
}

#[test]
fn test_会話の再利用_初回と後継では提出前のstopを数えない() {
    // Given
    use crate::domain::workflow::value_objects::StopBeforeSubmit::{Counted, NotCounted};
    for (inheritance, reuse, policy) in [
        (
            ConversationInheritance::Never { worktree: None },
            false,
            Counted,
        ),
        (
            ConversationInheritance::Fresh { worktree: None },
            true,
            NotCounted,
        ),
        (
            ConversationInheritance::Successor {
                source: NodeExecutionId::new("previous".into()).unwrap(),
                worktree: InheritedWorktree::Root,
            },
            true,
            NotCounted,
        ),
    ] {
        // When / Then
        assert_eq!(inheritance.reuses_conversation(), reuse);
        assert_eq!(inheritance.stop_before_submit(), policy);
    }
}

#[test]
fn test_接続するセッション_接続と引き継ぎだけが識別子を持つ() {
    // Given
    let facts = [
        NodeFact::SessionAttached(SessionAttachedFact {
            session_id: "first".into(),
            provider_session_id: None,
            transcript_ref: None,
            initial_instruction_admitted: false,
        }),
        NodeFact::SessionInherited(SessionInheritedFact {
            session_id: "second".into(),
            source: NodeExecutionId::new("previous".into()).unwrap(),
        }),
        NodeFact::SessionContinuationAdmitted(SessionContinuationAdmittedFact {
            session_id: "third".into(),
            request_id: "request".into(),
        }),
    ];
    // When
    let ids = facts.each_ref().map(NodeFact::connecting_session_id);
    // Then
    assert_eq!(ids, [Some("first"), Some("second"), None]);
}

#[test]
fn test_異常終了の再起動回数_一回から四回だけを受け付ける() {
    // Given
    let counts = [0, 1, 2, 3, 4, 5];
    // When
    let accepted =
        counts.map(|n| AbnormalExitRestartCount::new(n).map(AbnormalExitRestartCount::get));
    // Then
    assert_eq!(accepted, [None, Some(1), Some(2), Some(3), Some(4), None]);
}

#[test]
fn test_異常終了の再起動回数_待機を倍に延ばし四回で打ち切る() {
    // Given
    let mut previous = None;
    // When
    let attempts = [(); 5].map(|_| {
        previous = AbnormalExitRestartCount::next_after(previous);
        previous.map(|count| (count.get(), count.wait_before()))
    });
    // Then
    use std::time::Duration;
    assert_eq!(
        attempts,
        [
            Some((1, Duration::from_secs(1))),
            Some((2, Duration::from_secs(2))),
            Some((3, Duration::from_secs(4))),
            Some((4, Duration::from_secs(8))),
            None,
        ]
    );
}
