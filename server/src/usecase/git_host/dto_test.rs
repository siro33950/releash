pub(crate) mod tests {

    use super::super::*;

    #[test]
    fn test_issue変換_番号からブランチ名を付け各項目を保つ() {
        // Given
        let issue = IssueInfo {
            number: 305,
            title: "Add issue panel".to_string(),
            state: IssueState::Open,
            url: "https://github.com/owner/repo/issues/305".to_string(),
            author: PrAuthor {
                login: "user1".to_string(),
            },
            created_at: "2024-01-01T00:00:00Z".to_string(),
            updated_at: "2024-01-02T00:00:00Z".to_string(),
            labels: vec![IssueLabel {
                name: "enhancement".to_string(),
                color: "a2eeef".to_string(),
            }],
            assignees: vec![PrAuthor {
                login: "user2".to_string(),
            }],
            body: "Issue body".to_string(),
            milestone: Some(Milestone {
                title: "Milestone".to_string(),
            }),
        };
        // When
        let dto = IssueInfoDto::from(issue.clone());
        // Then
        assert_eq!(dto.number, issue.number);
        assert_eq!(dto.default_branch_name, "feat/issues/305");
        assert_eq!(dto.title, issue.title);
        assert_eq!(dto.state, issue.state);
        assert_eq!(dto.url, issue.url);
        assert_eq!(dto.author.login, issue.author.login);
        assert_eq!(dto.created_at, issue.created_at);
        assert_eq!(dto.updated_at, issue.updated_at);
        assert_eq!(
            dto.labels,
            vec![IssueLabelDto {
                name: "enhancement".into(),
                color: "a2eeef".into()
            }]
        );
        assert_eq!(
            dto.assignees,
            vec![PrAuthorDto {
                login: "user2".into()
            }]
        );
        assert_eq!(dto.body, issue.body);
        assert_eq!(
            dto.milestone,
            Some(MilestoneDto {
                title: "Milestone".into()
            })
        );
    }
}
