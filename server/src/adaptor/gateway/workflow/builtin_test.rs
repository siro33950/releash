pub(crate) mod tests {
    use super::super::*;
    use crate::domain::workflow::{NodeKind, SessionPermission};

    #[test]
    fn pr_review_import_requires_all_graphql_pages() {
        let instruction =
            get_builtin_facet(FacetKind::Instruction, "import_pr_review_comments").unwrap();

        assert!(instruction.contains("reviewThreads(first:, after: endCursor)"));
        assert!(instruction.contains("comments(first:, after: endCursor)"));
        assert!(instruction.contains("pageInfo.hasNextPage"));
        assert!(instruction.contains("pageInfo.endCursor"));
        assert!(
            instruction.contains("全件取得できない場合は、取得できない状況と原因を具体的に提示し")
        );
        assert!(instruction.contains("解決するまで完了を提出しない"));
    }

    #[test]
    fn test_組み込み定義_レビューのsessionはclaudeを明示する() {
        // Given
        let name = "review";
        // When
        let source = builtin_workflow_source(name).unwrap();
        // Then
        assert!(source.contains("provider: claude"));
    }

    #[test]
    fn test_組み込み定義_レビュー専用のsessionを読み取り専用にする() {
        // Given
        let mut session_count = 0;

        for entry in BUILTINS {
            let name = entry.filename.strip_suffix(".yml").unwrap();
            // When
            let workflow: crate::domain::workflow::WorkflowDefinitionContent =
                crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
                    builtin_workflow_source(name).unwrap(),
                )
                .unwrap();
            // Then
            for node in workflow.nodes {
                let NodeKind::Session(session) = node.kind else {
                    continue;
                };
                session_count += 1;
                assert_eq!(
                    session.permission,
                    Some(
                        if name == "review"
                            || matches!(
                                node.name.as_str(),
                                "correctness"
                                    | "review-only"
                                    | "plan"
                                    | "analyze"
                                    | "investigate"
                                    | "design"
                                    | "decide"
                            )
                        {
                            SessionPermission::ReadOnly
                        } else {
                            SessionPermission::Auto
                        }
                    ),
                    "{}:{}",
                    entry.filename,
                    node.name
                );
            }
        }

        assert_eq!(session_count, 25);
    }

    #[test]
    fn test_組み込み定義_担当の会話だけを再利用し検証とレビューは独立させる() {
        use crate::domain::workflow::SessionLifetime;
        // Given
        for (name, expected) in [
            (
                "development",
                vec!["analyze", "design", "implement", "plan"],
            ),
            ("simple", vec!["implement"]),
            ("bugfix", vec!["fix", "regression", "reproduce"]),
            ("review", vec![]),
            ("review-fix", vec!["decide", "fix"]),
        ] {
            // When
            let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
                builtin_workflow_source(name).unwrap(),
            )
            .unwrap();
            let mut actual = workflow
                .nodes
                .iter()
                .filter(|node| {
                    node.session()
                        .is_some_and(|s| s.lifetime == SessionLifetime::Singleton)
                })
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>();
            actual.sort_unstable();
            // Then
            assert_eq!(actual, expected, "{name}");
        }
    }

    #[test]
    fn test_組み込み定義_結果から修正先と承認対象を選び上限では未解決にする() {
        use crate::domain::workflow::services::routing::{route_in_scope, RouteDecision};
        use serde_json::json;
        // Given
        for (name, from, value, attempts, expected) in [
            ("simple", "verify", json!({"result":"pass"}), 1, "accept"),
            ("simple", "verify", json!({"result":"fix"}), 2, "implement"),
            ("simple", "verify", json!({"result":"fix"}), 3, "unresolved"),
            (
                "bugfix",
                "verify",
                json!({"result":"investigate"}),
                1,
                "retry",
            ),
            (
                "bugfix",
                "verify",
                json!({"result":"investigate"}),
                3,
                "unresolved",
            ),
            ("bugfix", "verify", json!({"result":"fix"}), 1, "retry"),
            (
                "bugfix",
                "retry",
                json!({"ok":true,"result":"fix"}),
                1,
                "fix",
            ),
            (
                "bugfix",
                "retry",
                json!({"ok":true,"result":"investigate"}),
                1,
                "reproduce",
            ),
            (
                "bugfix",
                "verify",
                json!({"result":"blocked"}),
                1,
                "unresolved",
            ),
            (
                "development",
                "choose-implement",
                json!({"run":true}),
                0,
                "plan",
            ),
            (
                "development",
                "choose-implement",
                json!({"run":false}),
                0,
                "choose-verify",
            ),
            (
                "development",
                "correctness",
                json!({"result":"fix"}),
                1,
                "implement",
            ),
            ("development", "implement", json!({}), 1, "verify"),
            (
                "development",
                "verify",
                json!({"result":"pass"}),
                1,
                "correctness",
            ),
            (
                "development",
                "correctness",
                json!({"result":"pass"}),
                1,
                "accept",
            ),
            (
                "development",
                "correctness",
                json!({"result":"fix"}),
                3,
                "unresolved",
            ),
            (
                "development",
                "verify-only",
                json!({"result":"fix"}),
                0,
                "choose-correctness",
            ),
            (
                "development",
                "choose-correctness",
                json!({"run":true}),
                0,
                "review-only",
            ),
            (
                "development",
                "choose-correctness",
                json!({"run":false}),
                0,
                "finish",
            ),
            ("review", "gather", json!({"security":true}), 0, "extended"),
            ("review", "gather", json!({"security":false}), 0, "reviews"),
            ("review-fix", "decide", json!({"apply":false}), 0, "finish"),
            ("review-fix", "decide", json!({"apply":true}), 0, "fix"),
            (
                "review-fix",
                "verify",
                json!({"result":"fix"}),
                3,
                "unresolved",
            ),
        ] {
            let workflow = crate::adaptor::gateway::workflow::test_helpers::parse_workflow_yaml(
                builtin_workflow_source(name).unwrap(),
            )
            .unwrap()
            .load(
                &mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id,
            )
            .unwrap();
            let id = |key: &str| workflow.ids_by_display_name(key)[0].clone();
            let mut counts: std::collections::HashMap<_, u32> = ["implement", "fix"]
                .into_iter()
                .flat_map(|key| workflow.ids_by_display_name(key))
                .map(|key| (key, attempts))
                .collect();
            if name == "bugfix" {
                counts.insert(id("retry"), attempts.saturating_sub(1));
            }
            let artifact =
                crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(value);
            // When
            let result = route_in_scope(
                &workflow,
                workflow.entry_node().unwrap().sequence().unwrap(),
                &id(from),
                Some(&artifact),
                &counts,
            )
            .unwrap();
            // Then
            assert_eq!(
                result,
                RouteDecision::TransitionTo(id(expected)),
                "{name}: {from}"
            );
        }
    }
}
