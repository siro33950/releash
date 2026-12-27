pub(crate) mod tests {
    use super::super::*;

    const SOURCE: &str = r#"name: span-test
schemas:
  review:
    type: object
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: entry
    rules:
      - when:
          on: passed
          then: done
        next: done
  done:
    session:
      provider: claude
"#;

    #[test]
    fn test_診断の位置_キーの列を一から数える() {
        // Given
        let map = YamlSpanMap::parse(SOURCE).unwrap();

        // When / Then
        assert_eq!(
            map.field_span("name"),
            Some(DiagnosticSpan {
                source: None,
                start_line: 1,
                start_col: 1,
                end_line: 1,
                end_col: 5,
            })
        );
        assert_eq!(
            map.field_span("nodes.main.rules[0].when.on"),
            Some(DiagnosticSpan {
                source: None,
                start_line: 13,
                start_col: 11,
                end_line: 13,
                end_col: 13,
            })
        );
    }

    #[test]
    fn test_診断の位置_入れ子の配列の添字とキーを記録する() {
        // Given
        let map = YamlSpanMap::parse(SOURCE).unwrap();

        // When / Then
        assert_eq!(
            map.key_span("nodes.done"),
            Some(DiagnosticSpan {
                source: None,
                start_line: 16,
                start_col: 3,
                end_line: 16,
                end_col: 7,
            })
        );
        assert!(map.value_span("nodes.main.rules[0]").is_some());
        assert!(map.value_span("nodes.done").is_some());
    }

    #[test]
    fn test_診断の位置_項目がなければ最も近い親を指す() {
        // Given
        let map = YamlSpanMap::parse(SOURCE).unwrap();
        let nearest_parent = map.nearest_span("nodes.main.rules[0].when").unwrap();
        let missing_child = map
            .nearest_span("nodes.main.rules[0].when.missing_field")
            .unwrap();

        // When / Then
        assert_eq!(missing_child, nearest_parent);
        assert_ne!(missing_child, map.value_span("").unwrap());
    }

    #[test]
    fn test_診断の位置_別名の参照先の項目には別名の位置を使う() {
        let source = "defaults: &defaults\n  provider: claude\nsession: *defaults\n";
        // Given
        let map = YamlSpanMap::parse(source).unwrap();
        let alias_span = DiagnosticSpan {
            source: None,
            start_line: 3,
            start_col: 10,
            end_line: 3,
            end_col: 19,
        };

        // When / Then
        assert_eq!(map.value_span("session"), Some(alias_span.clone()));
        assert_eq!(map.nearest_span("session.provider"), Some(alias_span));
    }

    #[test]
    fn test_位置の照合_配列の添字とキーを一段ずつ戻る() {
        // Given
        let path = index_path(&index_path("nodes.main.rules", 0), 1);
        let cases = [
            "rules[0]",
            "nodes.main.rules[0].when.on",
            "schemas.review.properties.status",
            "name",
            "",
        ];
        // When
        let paths = ancestors(&path).collect::<Vec<_>>();
        let parents = cases.map(parent_path);
        // Then
        assert_eq!(
            paths,
            [
                "nodes.main.rules[0][1]",
                "nodes.main.rules[0]",
                "nodes.main.rules",
                "nodes.main",
                "nodes",
                ""
            ]
        );
        assert_eq!(
            parents,
            [
                Some("rules"),
                Some("nodes.main.rules[0].when"),
                Some("schemas.review.properties"),
                Some(""),
                None
            ]
        );
    }
}
