use super::*;

fn report(items: Vec<DiagnosticItem>) -> DiagnosticReport {
    DiagnosticReport {
        items,
        workflows: vec![],
        facets: vec![],
    }
}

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
fn test_診断全体件数_診断がなければ両重大度ともゼロ() {
    // Given
    let report = report(vec![]);
    // When
    let total = report.total();
    // Then
    assert_eq!(
        total,
        DiagnosticSummary {
            error_count: 0,
            info_count: 0
        }
    );
}

#[test]
fn test_診断全体件数_重大度ごとに数え同じ内容の別診断も数える() {
    // Given
    let report = report(vec![
        item(Severity::Error),
        item(Severity::Info),
        item(Severity::Error),
    ]);
    // When
    let total = report.total();
    // Then
    assert_eq!(
        total,
        DiagnosticSummary {
            error_count: 2,
            info_count: 1
        }
    );
}

#[test]
fn test_診断全体件数_定義とfacetの両方に関わる診断を一度だけ数える() {
    // Given
    let mut diagnostic = item(Severity::Error);
    diagnostic.workflow_name = Some("workflow".into());
    diagnostic.facet = Some(DiagnosticFacet {
        kind: FacetKind::Policy,
        path: "policy".into(),
    });
    let report = report(vec![diagnostic]);
    let summary = DiagnosticSummary {
        error_count: 1,
        info_count: 0,
    };
    // When
    let total = report.total();
    // Then
    assert_eq!(total, summary);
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
