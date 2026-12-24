use super::*;

#[test]
fn test_issue絞り込み_labelとmilestoneを同時に満たすものを選ぶ() {
    // Given
    let issue = IssueInfo {
        number: 1,
        title: "title".into(),
        state: IssueState::Open,
        url: "url".into(),
        author: PrAuthor {
            login: "author".into(),
        },
        created_at: "date".into(),
        updated_at: "date".into(),
        labels: vec![IssueLabel {
            name: "bug".into(),
            color: "red".into(),
        }],
        assignees: vec![],
        body: "".into(),
        milestone: Some(Milestone { title: "v1".into() }),
    };
    // When / Then
    for (labels, milestone, matches) in [
        (vec![], None, true),
        (vec!["bug"], Some("v1"), true),
        (vec!["feature"], None, false),
        (vec![], Some("v2"), false),
        (vec!["bug", "feature"], None, false),
    ] {
        let filter = IssueFilter {
            labels: labels.into_iter().map(String::from).collect(),
            milestone: milestone.map(String::from),
            search: SearchTerm::new("#1"),
        };
        let page = filter.numbered_page(Some(issue.clone()));
        assert_eq!(page.issues.len(), usize::from(matches));
        assert!(!page.has_more);
    }

    let mut closed = issue;
    closed.state = IssueState::Closed;
    for input in [None, Some(closed)] {
        assert_eq!(
            IssueFilter::default().numbered_page(input),
            IssuePage::default()
        );
    }
}

#[test]
fn test_issue検索_ascii数字だけなら番号を使い範囲外では取得しない() {
    // Given
    for (text, expected) in [
        ("#021", IssueLookup::Number(21)),
        ("0", IssueLookup::Number(0)),
        ("18446744073709551615", IssueLookup::Number(u64::MAX)),
        ("#18446744073709551616", IssueLookup::Nothing),
    ] {
        let filter = IssueFilter {
            search: SearchTerm::new(text),
            ..Default::default()
        };
        // When / Then
        assert_eq!(filter.lookup(), expected);
    }
}

#[test]
fn test_issue検索_番号以外はタイトルと絞り込みを渡す() {
    // Given
    for text in ["", "#", "+3", "１２", "##1", "fix"] {
        let filter = IssueFilter {
            labels: vec!["bug".into()],
            milestone: Some("v1".into()),
            search: SearchTerm::new(text),
        };
        // When / Then
        assert_eq!(
            filter.lookup(),
            IssueLookup::List(IssueCriteria {
                cursor: None,
                labels: filter.labels,
                milestone: filter.milestone,
                title: filter.search
            })
        );
    }
}

#[test]
fn test_issue選択肢_それぞれ名前順に並べる() {
    // Given / When
    let options = IssueOptions::new(vec!["z".into(), "a".into()], vec!["v2".into(), "v1".into()]);
    // Then
    assert_eq!(options.labels(), ["a", "z"]);
    assert_eq!(options.milestones(), ["v1", "v2"]);
}
