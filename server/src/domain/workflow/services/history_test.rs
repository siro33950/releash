use super::retry_history_chains;

#[test]
fn test_過去の試行を置き換え順に最新の実行へまとめる() {
    assert_eq!(
        retry_history_chains([
            ("old", None),
            ("second", Some("old")),
            ("current", Some("second")),
            ("unrelated", None)
        ]),
        vec![(
            "current".to_owned(),
            vec!["old".to_owned(), "second".to_owned()]
        )]
    );
}
