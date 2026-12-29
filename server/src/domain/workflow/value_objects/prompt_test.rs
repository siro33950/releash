#[test]
fn test_種類の解釈_正規名だけを受け付ける() {
    use super::*;
    use std::str::FromStr;
    // Given / When / Then
    for (name, kind) in [("system", PromptKind::System), ("user", PromptKind::User)] {
        assert_eq!(PromptKind::from_str(name), Ok(kind));
        assert_eq!(kind.canonical_name(), name);
    }
    for name in [
        "policies",
        "instructions",
        "",
        "Policy",
        " policy",
        "unknown",
    ] {
        assert!(
            matches!(
                PromptKind::from_str(name),
                Err(WorkflowError::Validation(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn test_相対パス_起点外を拒否し指定を維持する() {
    use super::*;
    // Given / When / Then
    for path in ["coding", "a/b", "notes/style.md", "a b", "a..b"] {
        assert_eq!(PromptPath::new(path).unwrap().as_str(), path);
    }
    for path in ["", "./a", "../a", "sub/../a", "/a", ".."] {
        assert_eq!(PromptPath::new(path).unwrap_err().value, path);
    }
}

#[test]
fn test_本文の解決_種類ごとの宣言順と重複と波括弧を保ち欠損時は全体を返さない() {
    use super::*;
    use crate::domain::workflow::SessionPrompts;
    // Given
    let mut prompts = SessionPrompts {
        system: vec!["b".into(), "a".into()],
        user: vec!["a".into(), "a".into()],
    };
    let files = [
        (PromptPath::new("a").unwrap(), "{{ value }}".into()),
        (PromptPath::new("b").unwrap(), "policy".into()),
    ]
    .into();
    // When
    let content = PromptContents::resolve(&prompts, &files).unwrap();
    // Then
    assert_eq!(
        content.system_prompt().as_deref(),
        Some("policy\n\n{{ value }}")
    );
    assert_eq!(
        content.user_body().as_deref(),
        Some("{{ value }}\n\n{{ value }}")
    );
    for bad in ["missing", "../bad"] {
        prompts.user[1] = bad.into();
        assert!(PromptContents::resolve(&prompts, &files).is_none());
    }
    let empty = PromptContents::resolve(&SessionPrompts::default(), &files).unwrap();
    assert_eq!(empty.system_prompt(), None);
    assert_eq!(empty.user_body(), None);
}
