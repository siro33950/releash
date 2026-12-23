#[test]
fn test_種類の解釈_正規名だけを受け付ける() {
    use super::*;
    use std::str::FromStr;
    // Given / When / Then
    for (name, kind) in [
        ("policy", FacetKind::Policy),
        ("knowledge", FacetKind::Knowledge),
        ("instruction", FacetKind::Instruction),
    ] {
        assert_eq!(FacetKind::from_str(name), Ok(kind));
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
            matches!(FacetKind::from_str(name), Err(WorkflowError::Validation(_))),
            "{name}"
        );
    }
}

#[test]
fn test_相対パス_起点外を拒否し指定を維持する() {
    use super::*;
    // Given / When / Then
    for path in ["coding", "a/b", "notes/style.md", "a b", "a..b"] {
        assert_eq!(FacetPath::new(path).unwrap().as_str(), path);
    }
    for path in ["", "./a", "../a", "sub/../a", "/a", ".."] {
        assert_eq!(
            FacetPath::new(path).unwrap_err().diagnostic_code(),
            "FAC001"
        );
    }
}
