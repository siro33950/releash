use super::*;

fn item(severity: Severity) -> DiagnosticItem {
    DiagnosticItem {
        code: "E001".into(),
        severity,
        stage: DiagnosticStage::Resolve,
        span: None,
        message: "diagnostic".into(),
        workflow_name: None,
        node_name: None,
        file: None,
        facet: None,
        field: None,
    }
}

#[test]
fn test_診断全体件数_空と同内容の複数件と複数対象の一件を重大度別に数える() {
    // Given
    let shared = DiagnosticItem {
        workflow_name: Some("workflow".into()),
        facet: Some(DiagnosticFacet {
            kind: FacetKind::Policy,
            path: "policy".into(),
        }),
        ..item(Severity::Error)
    };
    for (items, error_count, info_count) in [
        (vec![], 0, 0),
        (
            vec![
                item(Severity::Error),
                item(Severity::Info),
                item(Severity::Error),
            ],
            2,
            1,
        ),
        (vec![shared], 1, 0),
    ] {
        // When
        let report = DiagnosticReport {
            items,
            workflows: vec![],
            facets: vec![],
        };
        // Then
        assert_eq!(
            report.total(),
            DiagnosticSummary {
                error_count,
                info_count
            }
        );
    }
}

#[test]
fn test_診断対象_指定先で利用者の出所を置き換え同梱定義を除く() {
    // Given
    let applied = DefinitionOrigins::new(
        crate::domain::workflow::WorkflowDirectory::new("/user".into()),
        "/builtin".into(),
    );
    let target =
        WorkflowDiagnosticsTarget::Directory(DiagnosticsDirectory::new("/other".into()).unwrap());
    // When
    let [user, builtin]: [_; 2] = target.origins(&applied).directories().try_into().unwrap();
    // Then
    assert_eq!(user.path(), Path::new("/other"));
    assert_eq!(builtin.path(), Path::new("/builtin"));
    assert!(target.diagnoses(DefinitionOrigin::User));
    assert!(!target.diagnoses(DefinitionOrigin::Builtin));
    assert!(WorkflowDiagnosticsTarget::AppliedConfigDirectory.diagnoses(DefinitionOrigin::Builtin));
}
#[test]
fn test_診断段階_同梱定義の情報は解決段階である() {
    // Given
    let code = "WFI000";
    // When
    let stage = DiagnosticStage::for_code(code);
    // Then
    assert_eq!(stage, DiagnosticStage::Resolve);
}

#[test]
fn test_診断表示_持っている対象だけをノードとfacetとファイルの順に添える() {
    // Given
    use crate::domain::workflow::{DefinitionOrigins, WorkflowDirectory};
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    let node = || Some("main".to_string());
    let facet = || {
        Some(DiagnosticFacet {
            kind: FacetKind::Policy,
            path: "review".into(),
        })
    };
    let items = [
        item(Severity::Error),
        DiagnosticItem {
            node_name: node(),
            ..item(Severity::Error)
        },
        DiagnosticItem {
            facet: facet(),
            ..item(Severity::Error)
        },
        DiagnosticItem {
            node_name: node(),
            facet: facet(),
            file: Some(origins.directories()[0].child("wf.yml").unwrap()),
            ..item(Severity::Error)
        },
    ];
    // When
    let texts = items.map(|item| item.to_string());
    // Then
    assert_eq!(
        texts,
        [
            "E001: diagnostic",
            "E001: diagnostic node=main",
            "E001: diagnostic facet=policy/review",
            "E001: diagnostic node=main facet=policy/review (/user/wf.yml)",
        ]
    );
}

#[test]
fn test_診断対象_作業ツリーの指定を保持しディレクトリとの併用を拒む() {
    // Given
    let worktree = Some("/wt".to_owned());
    // When
    let target = WorkflowDiagnosticsTarget::new(None, worktree.clone()).unwrap();
    let both = WorkflowDiagnosticsTarget::new(Some("/other".into()), worktree);
    // Then
    assert_eq!(target.worktree(), Some("/wt"));
    assert!(matches!(
        both,
        Err(crate::domain::workflow::WorkflowError::Validation(_))
    ));
}

#[test]
fn test_診断対象_directory省略時は適用済みconfigになる() {
    // Given
    let directory = None;

    // When
    let target = WorkflowDiagnosticsTarget::new(directory, None).unwrap();

    // Then
    assert_eq!(target, WorkflowDiagnosticsTarget::AppliedConfigDirectory);
}

#[test]
fn test_診断対象_空directoryを拒否する() {
    // Given
    let directories = [String::new(), "   ".to_string()];

    // When
    let targets =
        directories.map(|directory| WorkflowDiagnosticsTarget::new(Some(directory.into()), None));

    // Then
    assert!(targets
        .into_iter()
        .all(|target| matches!(target, Err(WorkflowError::Validation(_)))));
}

#[test]
fn test_診断対象_相対パスは先頭空白の有無によらず拒否する() {
    // Given
    for directory in ["workflows", " workflows"] {
        // When
        let target = WorkflowDiagnosticsTarget::new(Some(directory.into()), None);
        // Then
        assert!(
            matches!(target, Err(WorkflowError::Validation(_))),
            "{directory:?}"
        );
    }
}

#[test]
fn test_診断対象_絶対パスは末尾空白も保持する() {
    // Given
    for directory in ["/tmp/x", "/tmp/workflows "] {
        // When
        let target = WorkflowDiagnosticsTarget::new(Some(directory.into()), None);
        // Then
        let WorkflowDiagnosticsTarget::Directory(path) = target.unwrap() else {
            panic!("expected directory")
        };
        assert_eq!(path.as_path(), Path::new(directory));
    }
}
