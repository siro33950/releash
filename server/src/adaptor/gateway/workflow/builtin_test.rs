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
                        if matches!(node.name.as_str(), "correctness" | "coverage" | "merge") {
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

        assert_eq!(session_count, 18);
    }
}
