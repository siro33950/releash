use super::*;
use crate::adaptor::gateway::workflow::test_helpers::*;

const MERGED_REFERENCES: &str = include_str!("fixtures/valid/sequence-merged-references.yml");

const FANOUT_REFERENCES: &str = include_str!("fixtures/valid/fanout-map-references.yml");

const FANOUT_ROUTING: &str = include_str!("fixtures/valid/fanout-map-routing.yml");

#[test]
fn test_sequence多段参照の診断_配線と述語の未解決と末端型を既存codeで拒否する() {
    // Given
    let cases = [
        (
            "flag: review_scan.check_full_review_threads.has_open_threads",
            "flag: review_scan.check_full_review_threads.missing",
            "WFR007",
            DiagnosticStage::Resolve,
        ),
        (
            "on: check_full_review_threads.has_open_threads",
            "on: check_full_review_threads.missing",
            "WFT001",
            DiagnosticStage::Typecheck,
        ),
        (
            "on: check_full_review_threads.has_open_threads",
            "on: check_full_review_threads.status",
            "WFT001",
            DiagnosticStage::Typecheck,
        ),
        (
            "on: classify.status",
            "on: classify.missing",
            "WFT002",
            DiagnosticStage::Typecheck,
        ),
        (
            "on: classify.status",
            "on: classify.has_open_threads",
            "WFT002",
            DiagnosticStage::Typecheck,
        ),
        (
            "required: [has_open_threads, status, tasks]",
            "required: [tasks]",
            "WFT001",
            DiagnosticStage::Typecheck,
        ),
        (
            "required: [has_open_threads, status, tasks]",
            "required: [has_open_threads, tasks]",
            "WFT002",
            DiagnosticStage::Typecheck,
        ),
    ];
    for (from, to, code, stage) in cases {
        // When
        let diagnosis = diagnose_workflow_source(&MERGED_REFERENCES.replace(from, to), None);

        // Then
        assert!(
            diagnosis.diagnostics.iter().any(|item| item.code == code
                && item.stage == stage
                && item.severity == Severity::Error),
            "{to}: {:?}",
            diagnosis.diagnostics
        );
    }
}

#[test]
fn test_fanout多段参照の診断_未解決の配線を_wfr007と絶対位置で報告する() {
    // Given
    for (from, to, message) in [
        (
            "named: fan.a.passed",
            "named: fan.missing.passed",
            "source node 'fan' Artifact does not declare segment 1 ('missing')",
        ),
        (
            "indexed: indexed.0.passed",
            "indexed: indexed.007.passed",
            "source node 'indexed' Artifact does not declare segment 1 ('007')",
        ),
        (
            "nested: seq.nested_fan.nested_a.passed",
            "nested: seq.nested_fan.nested_a.passed.value",
            "source node 'seq' Artifact cannot resolve segment 4 ('value') from a non-object value",
        ),
    ] {
        // When
        let diagnosis = diagnose_workflow_source(&FANOUT_REFERENCES.replace(from, to), None);

        // Then
        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|item| item.code == "WFR007"
                    && item.stage == DiagnosticStage::Resolve
                    && item.message.contains(message)),
            "{to}: {:?}",
            diagnosis.diagnostics
        );
    }
}

#[test]
fn test_fanoutの判別規則の診断_終端の型とrequiredで_wft001と_wft002を返す() {
    // Given
    for (from, to, code) in [
        ("on: a.passed", "on: a.verdict", "WFT001"),
        ("on: a.passed", "on: a.missing", "WFT001"),
        ("on: classify.verdict", "on: classify.passed", "WFT002"),
        ("on: classify.verdict", "on: classify.missing", "WFT002"),
        (
            "required: [passed, verdict]",
            "required: [verdict]",
            "WFT001",
        ),
        (
            "required: [passed, verdict]",
            "required: [passed]",
            "WFT002",
        ),
        ("enum: [READY, HOLD]", "enum: []", "WFT002"),
        ("on: nested_fan.nested_a.passed", "on: nested_fan", "WFT001"),
    ] {
        // When
        let diagnosis = diagnose_workflow_source(&FANOUT_ROUTING.replace(from, to), None);

        // Then
        assert!(
            diagnosis.diagnostics.iter().any(|item| item.code == code
                && item.stage == DiagnosticStage::Typecheck
                && item.severity == Severity::Error),
            "{to}: {:?}",
            diagnosis.diagnostics
        );
        assert!(!diagnosis
            .diagnostics
            .iter()
            .any(|item| item.code == "WFT006"));
    }
}

#[test]
fn test_述語load_単一参照と合成とネストを診断ゼロで受理する() {
    // Given
    for on in [
        "passed",
        "ok",
        "legacy flag",
        "details.passed",
        "{and: [passed]}",
        "{or: [passed]}",
        "{and: [passed, clean]}",
        "{or: [passed, skipped]}",
        NESTED_PREDICATE,
    ] {
        // When
        let diagnosis = diagnose_workflow_source(&predicate_yaml(on), None);
        // Then
        assert!(
            diagnosis.workflow.is_some(),
            "{on}: {:?}",
            diagnosis.diagnostics
        );
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{on}: {:?}",
            diagnosis.diagnostics
        );
    }
}

#[test]
fn test_述語load_空と不正な構造はshapeで拒否する() {
    // Given
    for (on, message, end_col) in [
        (
            "{and: []}",
            "predicate and/or must contain at least one element",
            24,
        ),
        (
            "{or: []}",
            "predicate and/or must contain at least one element",
            24,
        ),
        (
            "{and: [passed, {or: []}]}",
            "predicate and/or must contain at least one element",
            24,
        ),
        (
            "{or: [passed, {and: []}]}",
            "predicate and/or must contain at least one element",
            24,
        ),
        (
            "{and: passed}",
            "predicate and/or must contain an array",
            24,
        ),
        ("{or: true}", "predicate and/or must contain an array", 24),
        ("{and: null}", "predicate and/or must contain an array", 24),
        (
            "{or: [passed, {and: false}]}",
            "predicate and/or must contain an array",
            24,
        ),
        (
            "{and: [passed], or: [clean]}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "{or: [passed], extra: true}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "{not: passed}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "{}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "{and: [passed, {not: clean}]}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "{or: [passed, {and: [clean], or: [skipped]}]}",
            "predicate map must contain exactly one key: and or or",
            24,
        ),
        (
            "42",
            "predicate must be a field reference or an and/or map",
            25,
        ),
        (
            "true",
            "predicate must be a field reference or an and/or map",
            27,
        ),
        (
            "null",
            "predicate must be a field reference or an and/or map",
            27,
        ),
        (
            "[passed]",
            "predicate must be a field reference or an and/or map",
            24,
        ),
        (
            "{and: [passed, false]}",
            "predicate must be a field reference or an and/or map",
            24,
        ),
        (
            "{or: [passed, null]}",
            "predicate must be a field reference or an and/or map",
            24,
        ),
    ] {
        // When
        let diagnosis = diagnose_workflow_source(&predicate_yaml(on), None);
        // Then
        assert!(diagnosis.workflow.is_none(), "{on}");
        assert_eq!(
            diagnosis.diagnostics.len(),
            1,
            "{on}: {:?}",
            diagnosis.diagnostics
        );
        let diagnostic = &diagnosis.diagnostics[0];
        assert_eq!(diagnostic.code, "WFS002", "{on}");
        assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.message, message, "{on}");
        assert_eq!(diagnostic.field.as_deref(), Some("rules.when.on"));
        assert_eq!(
            diagnostic.span,
            Some(DiagnosticSpan {
                source: None,
                start_line: 25,
                start_col: 23,
                end_line: 25,
                end_col,
            }),
            "{on}"
        );
    }
}

#[test]
fn test_述語load_全参照の型検査は単一参照の理由を保持する() {
    // Given
    for (field, reason) in [
        (
            "details.text",
            "routing field 'details.text' must be boolean or string enum",
        ),
        (
            "details.optional",
            "routing field 'details.optional' must be required on its parent Object",
        ),
        (
            "details.unknown",
            "routing field 'details.unknown' has undeclared segment 2 ('unknown')",
        ),
        (
            "passed.flag",
            "routing field 'passed.flag' cannot resolve segment 2 ('flag') from a non-object value",
        ),
        (
            "details..passed",
            "routing field 'details..passed' is not a valid field path",
        ),
        (
            " passed",
            "routing field ' passed' is not a valid field path",
        ),
        (
            "passed ",
            "routing field 'passed ' is not a valid field path",
        ),
    ] {
        let single = diagnose_workflow_source(&predicate_yaml(&format!("'{field}'")), None);
        let compound = diagnose_workflow_source(
            &predicate_yaml(&format!(
                "{{or: [passed, {{and: ['{field}', '{field}']}}]}}"
            )),
            None,
        );
        // When / Then
        assert!(single.has_errors());
        assert!(compound.has_errors());
        assert_eq!(
            single.diagnostics.len(),
            1,
            "{field}: {:?}",
            single.diagnostics
        );
        assert_eq!(
            compound.diagnostics.len(),
            2,
            "{field}: {:?}",
            compound.diagnostics
        );
        for diagnostic in single.diagnostics.iter().chain(&compound.diagnostics) {
            assert_eq!(diagnostic.code, "WFT001");
            assert_eq!(diagnostic.stage, DiagnosticStage::Typecheck);
            assert_eq!(diagnostic.severity, Severity::Error);
            assert_eq!(
                diagnostic.message,
                format!("node 'judge' のrulesが不正です: {reason}")
            );
        }
    }
}

#[test]
fn test_述語の回帰_builtinと正本サンプルの各辺は単一参照の遷移を保つ() {
    use crate::domain::workflow::{
        services::routing::{route_in_scope, RouteDecision},
        Predicate,
    };
    // Given
    let sources = [
        include_str!("../../../../../workflows/examples/full-cycle-development.yml"),
        include_str!("../../../../../workflows/bugfix.yml"),
        include_str!("../../../../../workflows/simple.yml"),
        include_str!("../../../../../workflows/development.yml"),
        include_str!("../../../../../workflows/review.yml"),
        include_str!("../../../../../workflows/review-fix.yml"),
    ];
    for source in sources {
        let diagnosis = diagnose_workflow_source(source, None);
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{:?}",
            diagnosis.diagnostics
        );
        let workflow = diagnosis.workflow.unwrap().load(&mut crate::domain::workflow::entities::workflow_execution::test_helpers::new_definition_id).unwrap();
        for sequence in workflow
            .nodes()
            .into_iter()
            .filter_map(|node| node.sequence())
        {
            for child in &sequence.children {
                for rule in &child.rules {
                    let crate::domain::workflow::ResolvedRule::When { on, then, next } = rule
                    else {
                        continue;
                    };
                    let Predicate::Ref(field) = on else {
                        panic!("existing when must remain a single reference")
                    };
                    for (value, target) in [(true, then), (false, next)] {
                        let artifact = field.split('.').rev().fold(
                            serde_json::json!(value),
                            |value, segment| serde_json::json!({segment: value}),
                        );
                        // When
                        let decision = route_in_scope(
                            &workflow,
                            sequence,
                            &child.node,
                            Some(&crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(artifact)),
                            &HashMap::new(),
                        )
                        .unwrap();
                        // Then
                        assert_eq!(
                            decision,
                            RouteDecision::TransitionTo(target.clone()),
                            "{}: {}",
                            workflow.name(),
                            child.name
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn test_completion移行_builtin5本と正本サンプルが診断なしで既存の承認要求を保持する() {
    // Given
    for (name, expected) in [
        ("development", vec!["accept", "plan", "unresolved"]),
        ("simple", vec!["accept", "unresolved"]),
        ("bugfix", vec!["accept", "regression", "unresolved"]),
        ("review", vec![]),
        ("review-fix", vec!["accept", "decide", "unresolved"]),
        (
            "full-cycle-development",
            vec!["implementation_confirmation", "spec_confirmation"],
        ),
    ] {
        let source = if name == "full-cycle-development" {
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../workflows/examples/full-cycle-development.yml"
            ))
        } else {
            match name {
                "bugfix" => include_str!("../../../../../workflows/bugfix.yml"),
                "simple" => include_str!("../../../../../workflows/simple.yml"),
                "development" => include_str!("../../../../../workflows/development.yml"),
                "review" => include_str!("../../../../../workflows/review.yml"),
                "review-fix" => include_str!("../../../../../workflows/review-fix.yml"),
                _ => unreachable!(),
            }
        };
        // When
        let diagnosis = diagnose_workflow_source(source, Some(name));
        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{name}: {:?}",
            diagnosis.diagnostics
        );
        let workflow = diagnosis.workflow.unwrap();
        let mut required = workflow
            .nodes
            .iter()
            .filter(|node| node.completion.requires_approval())
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>();
        required.sort_unstable();
        assert_eq!(required, expected, "{name}");
    }
}

#[test]
fn test_隔離定義_宣言の有無を問わずcontract直下のworktreeを拒否する() {
    // Given
    for mode in ["", "worktree: shared,", "worktree: isolated,"] {
        for kind in [
            "command: 'true'",
            "session: {provider: codex, facets: {instruction: test}}",
        ] {
            let source = format!("\ndescription: test\nschemas:\n  result: {{type: object, properties: {{worktree: string}}}}\nnodes:\n  main: {{{mode} {kind}, artifact: result}}");

            // When
            let diagnosis = diagnose_workflow_source(&source, None);

            // Then
            assert!(diagnosis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error));
            assert!(crate::domain::workflow::services::validation::validate(
                &diagnosis.workflow.unwrap()
            )
            .is_err());
            assert!(
                diagnosis
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains("worktree")),
                "{:?}",
                diagnosis.diagnostics
            );
        }
    }
}

#[test]
fn test_定義診断_未知の項目とキーワードを拒否する() {
    // Given
    let cases = [
        (
            "root",
            r#"

description: unknown root field
future_field: ignored
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        ),
        (
            "node",
            r#"

description: unknown node field
nodes:
  main:
    future_field: ignored
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        ),
        (
            "session",
            r#"

description: unknown session field
nodes:
  main:
    session:
      provider: claude
      future_field: ignored
      facets:
        instruction: implement
"#,
        ),
        (
            "session.facets",
            r#"

description: unknown session facet field
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: implement
        future_field: ignored
"#,
        ),
        (
            "fanout",
            r#"

description: unknown fanout field
nodes:
  main:
    fanout:
      children:
      - worker
      future_field: ignored
  worker:
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        ),
        (
            "rule",
            r#"

description: unknown rule field
nodes:
  main:
    sequence:
      children:
      - work:
          rules:
          - next: review
            future_field: ignored
      - review
  work:
    session:
      provider: claude
      facets:
        instruction: implement
  review:
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        ),
        (
            "schemas",
            r#"

description: unknown schema keyword
schemas:
  review:
    type: object
    future_keyword: ignored
    properties:
      verdict:
        type: boolean
    required:
      - verdict
nodes:
  main:
    session:
      provider: claude
      facets:
        instruction: implement
"#,
        ),
    ];

    for (label, source) in cases {
        let known = source
            .lines()
            .filter(|line| !line.contains("future_"))
            .collect::<Vec<_>>()
            .join("\n");
        // When
        let diagnosis = diagnose_workflow_source(source, None);
        let known_diagnosis = diagnose_workflow_source(&known, None);
        // Then
        assert!(
            known_diagnosis.diagnostics.is_empty(),
            "{label} without unknown input must be accepted: {:?}",
            known_diagnosis.diagnostics
        );

        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|item| item.code == "WFS002"),
            "unknown input at {label} must be rejected: {:?}",
            diagnosis.diagnostics
        );
        assert!(diagnosis.workflow.is_none(), "{label}");
    }
}

#[test]
fn test_定義診断_読込失敗の内容に応じて形の診断コードを返す() {
    // Given
    let span_map = YamlSpanMap::parse("\nnodes: {}\n").unwrap();
    let cases = [
        ("unknown field `future_field`", "WFS002"),
        ("unknown variant `future_variant`", "WFS002"),
        ("when rule requires sibling next", "WFS003"),
        ("YAML syntax problem", "WFS001"),
        ("unclassified deserialize problem", "WFS002"),
    ];

    for (message, expected_code) in cases {
        let error = <serde_saphyr::Error as serde::de::Error>::custom(message);
        // When
        let item = deserialize_error_diagnostic(&error, &span_map, Some("sample"));
        // Then
        assert_eq!(item.code, expected_code, "wrong code for {message}");
        assert_eq!(item.stage, DiagnosticStage::ParseShape);
    }
}

#[test]
fn test_定義診断_空のノード一覧は一覧全体を指す() {
    // Given
    let error = validation::ValidationError::EmptyNodes;
    // When
    let context = validation_error_context(&error);
    // Then
    assert_eq!(context, (None, Some("nodes".to_string())));
}

#[test]
fn test_診断_nodesマップの重複キーはwfs006で再出現位置を指す() {
    let source = r#"
description: duplicate node key
nodes:
  main:
    command: printf first
  main:
    command: printf second
"#;

    let diagnosis = diagnose_workflow_source(source, Some("dup-node"));
    let item = diagnosis
        .diagnostics
        .iter()
        .find(|item| item.code == "WFS006")
        .expect("duplicate node key must produce WFS006");
    assert_eq!(item.severity, Severity::Error);
    assert_eq!(item.stage, DiagnosticStage::ParseShape);
    assert_eq!(item.workflow_name.as_deref(), Some("dup-node"));
    let span = item
        .span
        .as_ref()
        .expect("duplicate node key diagnostic must carry a span");
    assert_eq!(
        span.start_line, 6,
        "span must point at the re-occurring node key"
    );
    assert!(diagnosis.workflow.is_none());
}

#[test]
fn test_診断_main不在はwfr006になる() {
    let source = r#"
description: nodes without the main root node
nodes:
  prepare:
    command: printf prepare
"#;

    let diagnosis = diagnose_workflow_source(source, None);
    let item = diagnosis
        .diagnostics
        .iter()
        .find(|item| item.code == "WFR006")
        .expect("nodes without main must produce WFR006");
    assert_eq!(item.severity, Severity::Error);
    assert_eq!(item.stage, DiagnosticStage::Resolve);
    assert_eq!(item.field.as_deref(), Some("nodes"));
    assert!(item.message.contains("main"));
}

#[test]
fn test_診断_予約語node名はwfr004になる() {
    let source = r#"
description: sequence is a reserved node name
nodes:
  main:
    command: printf main
    rules:
      - next: sequence
  sequence:
    command: printf work
"#;

    let diagnosis = diagnose_workflow_source(source, None);
    let item = diagnosis
        .diagnostics
        .iter()
        .find(|item| item.code == "WFR004")
        .expect("reserved node name must produce WFR004");
    assert_eq!(item.severity, Severity::Error);
    assert_eq!(item.stage, DiagnosticStage::Resolve);
    assert_eq!(item.node_name.as_deref(), Some("sequence"));
    assert!(item.span.is_some());
    assert!(diagnosis.workflow.is_none());
}

#[test]
fn test_fanoutの配線_itemsの要素contractを子sessionのtaskと照合する() {
    // Given
    let source = r#"
description: test
schemas:
  tasks: {type: object, properties: {tasks: {type: array, items: task}}, required: [tasks]}
  task: {type: object, properties: {id: string}, required: [id]}
  result: {type: object, properties: {summary: string}, required: [summary]}
nodes:
  main: {sequence: {children: [plan, jobs]}}
  plan: {session: {provider: codex, facets: {policy: coding}}, artifact: tasks}
  jobs: {fanout: {items: plan.tasks, children: [{work: {inputs: {task: items}}}]}}
  work: {session: {provider: codex, facets: {policy: coding}}, input: [{task: task}]}
"#;
    let valid = diagnose_workflow_source(source, None);
    assert!(valid.diagnostics.is_empty(), "{:?}", valid.diagnostics);
    let source = source.replace("task: task", "task: result");
    // When
    let diagnosis = diagnose_workflow_source(&source, None);
    // Then
    assert!(
        diagnosis.diagnostics.iter().any(|d| d.code == "WFT003"),
        "{:?}",
        diagnosis.diagnostics
    );
}

#[test]
fn test_完了要求_未知のキーはnodeの種類によらずcompletionの誤りになる() {
    // Given
    for kind in [
        "session: {provider: codex}, artifact: output",
        "command: 'true'",
    ] {
        let source = format!("\ndescription: test\nschemas:\n  output: {{type: object, properties: {{}}}}\nnodes:\n  main: {{{kind}, completion: {{extra: {{}}}}}}");
        // When
        let result = diagnose_workflow_source(&source, None);
        // Then
        assert!(
            result.diagnostics.iter().any(|item| item.code == "WFS002"
                && item.field.as_deref() == Some("completion")
                && item.severity == Severity::Error),
            "{:?}",
            result.diagnostics
        );
    }
}

#[test]
fn test_定義診断_合成子のartifact宣言を種類ごとに同じ段階で拒否する() {
    // Given
    let source = r#"
description: test
schemas:
  out: {type: object, properties: {ok: {type: boolean}}}
nodes:
  main: {sequence: {children: [fan, seq]}}
  fan: {fanout: {children: [first]}, artifact: out}
  seq: {sequence: {children: [second]}, artifact: out}
  first: {command: 'true'}
  second: {command: 'true'}"#;
    // When
    let result = diagnose_workflow_source(source, None);
    // Then
    assert_eq!(result.diagnostics.len(), 2, "{:?}", result.diagnostics);
    for node in ["fan", "seq"] {
        let item = result
            .diagnostics
            .iter()
            .find(|item| item.node_name.as_deref() == Some(node))
            .unwrap_or_else(|| panic!("missing diagnostic for {node}: {:?}", result.diagnostics));
        assert_eq!(item.code, "WFS008");
        assert_eq!(item.stage, DiagnosticStage::ParseShape);
        assert_eq!(item.severity, Severity::Error);
        assert_eq!(item.field.as_deref(), Some("artifact"));
    }
}

#[test]
fn test_契約診断_区切り文字を含む項目の配列が未定義の契約を指すと項目の行を返す() {
    // Given
    for field in ["file.names", "file.properties.names", "file%2E[0]"] {
        let yaml = r#"
description: test
schemas:
  payload:
    type: object
    properties:
      FIELD: {type: array, items: missing}
nodes:
  main: {command: 'true'}
"#
        .replace("FIELD", field);
        // When
        let result = diagnose_workflow_source(&yaml, None);
        // Then
        let item = result
            .diagnostics
            .iter()
            .find(|item| item.code == "WFR002")
            .unwrap();
        assert_eq!(item.span.as_ref().unwrap().start_line, 7);
    }
}

#[test]
fn test_形の診断_messageは位置を含まず位置はspanだけが持つ() {
    // Given
    let source = r#"
description: scalar schema
schemas:
  payload:
    type: object
    properties:
      foo: boolean
nodes:
  main:
    command: printf ok
"#;

    // When
    let diagnosis = diagnose_workflow_source(source, Some("scalar"));

    // Then
    let [item] = diagnosis.diagnostics.as_slice() else {
        panic!("expected one diagnostic: {:?}", diagnosis.diagnostics);
    };
    assert_eq!(item.code, "WFS002");
    assert_eq!(
        item.message,
        "workflow shape error: properties.foo: scalar schema supports only 'string', got 'boolean'"
    );
    assert_eq!(item.span.as_ref().map(|span| span.start_line), Some(5));
}

#[test]
fn test_診断_alias先の型違いはmessageに位置を含めない() {
    // Given
    let source = r#"
description: alias type mismatch
nodes:
  first: &first
    command: printf ok
  second:
    command: *first
"#;

    // When
    let diagnosis = diagnose_workflow_source(source, None);

    // Then
    let messages: Vec<_> = diagnosis
        .diagnostics
        .iter()
        .map(|item| (item.code.as_str(), item.message.as_str()))
        .collect();
    assert_eq!(
        messages,
        [("WFS002", "workflow shape error: expected string scalar")]
    );
}

fn diagnose_lua(name: &str, source: &str, hint: Option<&str>) -> WorkflowSourceDiagnostics {
    use crate::domain::workflow::{DefinitionOrigins, WorkflowDirectory};
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    diagnose_lua_source(&origins, name, source, None, hint)
}

fn new_definition_id() -> crate::domain::workflow::NodeDefinitionId {
    crate::domain::workflow::NodeDefinitionId::new(uuid::Uuid::new_v4().to_string()).unwrap()
}

#[test]
fn test_lua未消費参照の診断_非object契約のleafを唯一の診断で指す() {
    // Given
    let source = r#"local r = require('releash')
local bad = r.command{ name = 'bad', command = 'check', artifact = r.schema.string{} }
local part = r.sequence{ name = 'part', children = { r.child{ node = bad } } }
local main = r.sequence{ children = { r.child{ node = part } } }
local ref = main.part.bad.ok
return r.workflow{ description = 'test', main = main }
"#;

    // When
    let diagnosis = diagnose_lua("nonobject-leaf.lua", source, None);

    // Then
    assert_eq!(diagnosis.diagnostics.len(), 1);
    let diagnostic = &diagnosis.diagnostics[0];
    assert_eq!(diagnostic.code, "WFT004");
    assert!(diagnostic.facet.is_none());
    assert_eq!(diagnostic.stage, DiagnosticStage::Typecheck);
    assert_eq!(diagnostic.severity, Severity::Error);
    assert_eq!(diagnostic.node_name.as_deref(), Some("bad"));
    assert_eq!(diagnostic.span.as_ref().unwrap().start_line, 2);
}

const PREDICATE_LUA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/predicate-routing.lua"
));

const NESTED_LUA: &str = "r.all{ judge.passed, r.any{ judge.clean, judge.skipped } }";

fn predicate_lua(on: &str) -> String {
    PREDICATE_LUA.replace(NESTED_LUA, on)
}

#[test]
fn test_述語の表面間同値性_受理と全真理値の遷移が一致する() {
    use crate::domain::workflow::services::routing::route_in_scope;
    use crate::domain::workflow::services::routing::RouteDecision;
    // Given
    for (yaml_on, lua_on) in [
        ("passed", "judge.passed"),
        ("{and: [passed]}", "r.all{ judge.passed }"),
        ("{or: [passed]}", "r.any{ judge.passed }"),
        (
            "{and: [passed, clean]}",
            "r.all{ judge.passed, judge.clean }",
        ),
        (
            "{or: [passed, clean]}",
            "r.any{ judge.passed, judge.clean }",
        ),
        (NESTED_PREDICATE, NESTED_LUA),
        (
            "{and: [details.passed, {or: [details.passed, passed]}]}",
            "r.all{ judge.details.passed, r.any{ judge.details.passed, judge.passed } }",
        ),
        ("legacy flag", "judge['legacy flag']"),
    ] {
        // When
        let yaml = diagnose_workflow_source(&predicate_yaml(yaml_on), None);
        let lua = diagnose_lua("predicate-routing.lua", &predicate_lua(lua_on), None);
        // Then
        for diagnosis in [&yaml, &lua] {
            assert!(
                diagnosis.diagnostics.is_empty(),
                "{yaml_on}: {:?}",
                diagnosis.diagnostics
            );
            assert!(diagnosis.workflow.is_some());
        }
        for passed in [false, true] {
            for clean in [false, true] {
                for skipped in [false, true] {
                    let expected = match yaml_on {
                        "passed" | "{and: [passed]}" | "{or: [passed]}" | "legacy flag" => passed,
                        "{and: [passed, clean]}" => passed && clean,
                        "{or: [passed, clean]}" => passed || clean,
                        NESTED_PREDICATE => passed && (clean || skipped),
                        _ => passed,
                    };
                    let value = serde_json::json!({"passed": passed, "clean": clean, "skipped": skipped, "details": {"passed": passed}, "legacy flag": passed});
                    for diagnosis in [&yaml, &lua] {
                        let workflow = diagnosis
                            .workflow
                            .as_ref()
                            .unwrap()
                            .load(&mut new_definition_id)
                            .unwrap();
                        let sequence = workflow.entry_node().unwrap().sequence().unwrap();
                        let child_id = |key: &str| {
                            sequence
                                .children
                                .iter()
                                .find(|child| child.name == key)
                                .unwrap()
                                .node
                                .clone()
                        };
                        // When
                        let target = route_in_scope(
                            &workflow,
                            sequence,
                            &child_id("judge"),
                            Some(&crate::adaptor::gateway::workflow::fact_codec::workflow_value_from_json(value.clone())),
                            &HashMap::new(),
                        )
                        .unwrap();
                        // Then
                        assert_eq!(
                            target,
                            RouteDecision::TransitionTo(child_id(if expected {
                                "done"
                            } else {
                                "fix"
                            })),
                            "{yaml_on}: {value}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn test_述語の表面間同値性_空と型とrequiredとpathの診断が一致する() {
    // Given
    for (yaml_on, lua_on) in [
        ("{and: []}", "r.all{}"),
        ("{or: []}", "r.any{}"),
        ("{or: [passed, {and: []}]}", "r.any{ judge.passed, r.all{} }"),
        ("{and: [passed, {or: []}]}", "r.all{ judge.passed, r.any{} }"),
        ("details.text", "judge.details.text"),
        ("{or: [passed, details.text]}", "r.any{ judge.passed, judge.details.text }"),
        ("{and: [passed, {or: [details.optional]}]}", "r.all{ judge.passed, r.any{ judge.details.optional } }"),
        ("{or: [passed, details.unknown]}", "r.any{ judge.passed, judge.details.unknown }"),
        ("{or: [passed, passed.flag]}", "r.any{ judge.passed, judge.passed.flag }"),
        ("{or: [passed, {and: [details.text, details.optional, details.unknown]}]}", "r.any{ judge.passed, r.all{ judge.details.text, judge.details.optional, judge.details.unknown } }"),
    ] {
        // When
        let yaml = diagnose_workflow_source(&predicate_yaml(yaml_on), None);
        let lua = diagnose_lua("predicate-routing.lua", &predicate_lua(lua_on), None);
        // Then
        assert!(yaml.has_errors(), "{yaml_on}");
        assert!(lua.has_errors(), "{lua_on}");
        assert_same_diagnostics(&lua, &yaml);
    }
}

#[test]
fn test_completion診断_yamlとluaの同じ誤りはcode_stageと各表面のmessageを保つ() {
    // Given
    for (yaml_value, lua_value, message) in [
        (
            "{require: approval, extra: true}",
            "{ require = r.completion.approval, extra = true }",
            "completion map contains an unsupported key",
        ),
        (
            "approval",
            "r.completion.approval",
            "completion must be a map",
        ),
        ("auto", "'auto'", "completion must be a map"),
        ("approval", "'approval'", "completion must be a map"),
        ("true", "true", "completion must be a map"),
        ("42", "42", "completion must be a map"),
        (
            "[approval]",
            "{ r.completion.approval }",
            "completion must be a map",
        ),
        (
            "{}",
            "{}",
            "completion must contain at least one requirement",
        ),
        (
            "{require: auto}",
            "{ require = 'auto' }",
            "completion require must be approval",
        ),
        (
            "{require: other}",
            "{ require = 'other' }",
            "completion require must be approval",
        ),
        (
            "{require: true}",
            "{ require = true }",
            "completion require must be approval",
        ),
        (
            "{require: 1}",
            "{ require = 1 }",
            "completion require must be approval",
        ),
        (
            "{require: {}}",
            "{ require = {} }",
            "completion require must be approval",
        ),
        (
            "{require: []}",
            "{ require = { r.completion.approval } }",
            "completion require must be approval",
        ),
    ] {
        let lua_source = format!("local r = require('releash')\nreturn r.workflow{{ description = 'test', main = r.command{{\n  command = 'true',\n  completion = {lua_value},\n}} }}");
        let yaml_bodies = [
            format!("  main:\n    command: 'true'\n    completion: {yaml_value}"),
            format!("  main:\n    sequence:\n      children:\n        - leaf:\n            command: 'true'\n            completion: {yaml_value}"),
            format!("  main:\n    fanout:\n      children:\n        - command: 'true'\n          completion: {yaml_value}"),
        ];
        let lua = diagnose_lua("completion.lua", &lua_source, None);
        for body in yaml_bodies {
            let yaml_source = format!("\ndescription: test\nnodes:\n{body}\n");
            // When
            let yaml = diagnose_workflow_source(&yaml_source, None);
            // Then
            let lua_message = match message {
                "completion map contains an unsupported key" => {
                    "completion map only accepts the key 'require'"
                }
                _ => message,
            };
            for (diagnosis, message) in [(&yaml, message), (&lua, lua_message)] {
                assert!(diagnosis.workflow.is_none(), "{yaml_value} / {lua_value}");
                assert_eq!(
                    diagnosis.diagnostics.len(),
                    1,
                    "{:?}",
                    diagnosis.diagnostics
                );
                let diagnostic = &diagnosis.diagnostics[0];
                assert_eq!(diagnostic.code, "WFS002");
                assert_eq!(diagnostic.stage, DiagnosticStage::ParseShape);
                assert_eq!(diagnostic.severity, Severity::Error);
                assert_eq!(diagnostic.message, message);
                assert_eq!(diagnostic.field.as_deref(), Some("completion"));
                assert!(diagnostic.span.is_some());
            }
        }
    }
}

#[test]
fn test_completion診断_全node種別でyamlとluaが同じ要求の有無を持つ定義を構築する() {
    // Given
    for (yaml_kind, lua_kind) in [
        ("session: {provider: claude, facets: {instruction: test}}", "r.session{ provider = r.provider.claude, facets = {instruction = 'test'}, %COMPLETION% }"),
        ("command: 'true'", "r.command{ command = 'true', %COMPLETION% }"),
        ("fanout: {children: [{leaf: {command: 'true'}}]}", "r.fanout{ children = {r.child{node = r.command{name = 'leaf', command = 'true'}}}, %COMPLETION% }"),
        ("sequence: {children: [{leaf: {command: 'true'}}]}", "r.sequence{ children = {r.child{node = r.command{name = 'leaf', command = 'true'}}}, %COMPLETION% }"),
    ] {
        for required in [false, true] {
            let yaml_completion = if required { "\n    completion: {require: approval}" } else { "" };
            let lua_completion = if required { "completion = { require = r.completion.approval }" } else { "" };
            let yaml_source = format!("\ndescription: test\nnodes:\n  main:\n    {yaml_kind}{yaml_completion}\n");
            let lua_source = format!("local r = require('releash')\n\nreturn r.workflow{{ description = 'test', main = {} }}", lua_kind.replace("%COMPLETION%", lua_completion));
            // When
            let yaml = diagnose_workflow_source(&yaml_source, None);
            let lua = diagnose_lua("completion.lua", &lua_source, None);
            // Then
            assert!(yaml.diagnostics.is_empty(), "{:?}", yaml.diagnostics);
            assert!(lua.diagnostics.is_empty(), "{:?}", lua.diagnostics);
            let yaml_workflow = yaml.workflow.unwrap();
            let lua_workflow = lua.workflow.unwrap();
            assert_eq!(yaml_workflow, lua_workflow);
            assert_eq!(yaml_workflow.load(&mut new_definition_id).unwrap().entry_node().unwrap().requires_approval_completion(), required);
        }
    }
}

#[test]
fn test_隔離定義_yamlとluaの全node種別でmodeを受理する() {
    // Given
    for mode in ["shared", "isolated"] {
        let yaml = format!("\ndescription: test\nnodes:\n  main: {{worktree: {mode}, sequence: {{children: [group]}}}}\n  group: {{worktree: {mode}, fanout: {{children: [agent, check]}}}}\n  agent: {{worktree: {mode}, session: {{provider: codex, facets: {{instruction: test}}}}}}\n  check: {{worktree: {mode}, command: 'true'}}");
        let lua = format!(
            r#"local r = require('releash')

local agent = r.session{{name = 'agent', provider = r.provider.codex, facets = {{instruction = 'test'}}, worktree = r.worktree.{mode}}}
local check = r.command{{name = 'check', command = 'true', worktree = r.worktree.{mode}}}
local group = r.fanout{{name = 'group', worktree = r.worktree.{mode}, children = {{r.child{{node = agent}}, r.child{{node = check}}}}}}
return r.workflow{{description = 'test', main = r.sequence{{worktree = r.worktree.{mode}, children = {{r.child{{node = group}}}}}}}}
"#
        );

        // When
        let diagnoses = [
            diagnose_workflow_source(&yaml, None),
            diagnose_lua("isolation.lua", &lua, None),
        ];

        // Then
        for diagnosis in diagnoses {
            assert!(
                diagnosis.diagnostics.is_empty(),
                "{:?}",
                diagnosis.diagnostics
            );
            let workflow = diagnosis.workflow.unwrap();
            assert_eq!(workflow.nodes.len(), 4);
            assert!(workflow
                .nodes
                .iter()
                .all(|node| node.is_isolated() == (mode == "isolated")));
        }
    }
}

#[test]
fn test_隔離定義_値域外のyaml値とluaの文字列や他のhandleを拒否する() {
    // Given
    for value in ["unknown", "42", "true", "[]", "{}", "null"] {
        let source =
            format!("\ndescription: test\nnodes:\n  main: {{command: 'true', worktree: {value}}}");

        // When
        let diagnosis = diagnose_workflow_source(&source, None);

        // Then
        assert!(diagnosis.workflow.is_none(), "{value}");
        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error),
            "{value}"
        );
    }

    // Given
    for value in ["'isolated'", "42", "true", "{}", "r.provider.codex"] {
        let source = format!("local r = require('releash')\nreturn r.workflow{{description = 'test', main = r.command{{command = 'true', worktree = {value}}}}}");

        // When
        let diagnosis = diagnose_lua("invalid.lua", &source, None);

        // Then
        assert!(diagnosis.workflow.is_none(), "{value}");
        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.severity == Severity::Error),
            "{value}"
        );
    }
}

#[test]
fn test_隔離定義_合成子とcontractなしsessionを経由してworktreeを参照する() {
    // Given
    let yaml = "\ndescription: test\nnodes:\n  main:\n    sequence:\n      children:\n        - seq\n        - report: {inputs: {path: seq.work.worktree.path, branch: seq.worktree.branch}}\n  seq: {worktree: isolated, sequence: {children: [work]}}\n  work: {worktree: isolated, session: {provider: codex, facets: {instruction: test}}}\n  report: {input: [path, branch], command: 'echo {{ path }}', env: {BRANCH: branch}}";
    let lua = r#"local r = require('releash')

local work = r.session{name = 'work', provider = r.provider.codex, facets = {instruction = 'test'}, worktree = r.worktree.isolated}
local seq = r.sequence{name = 'seq', worktree = r.worktree.isolated, children = {r.child{node = work}}}
local path = seq.work.worktree.path
local branch = seq.worktree.branch
return r.workflow{description = 'test', main = r.sequence{children = {r.child{node = seq}}}}
"#;

    // When
    let diagnoses = [
        diagnose_workflow_source(yaml, None),
        diagnose_lua("references.lua", lua, None),
    ];

    // Then
    for diagnosis in diagnoses {
        assert!(
            diagnosis.diagnostics.is_empty(),
            "{:?}",
            diagnosis.diagnostics
        );
        assert!(diagnosis.workflow.is_some());
    }
}
fn permission_yaml(permission: &str) -> String {
    format!(
        r#"
description: permission contract
nodes:
  main:
    session:
      provider: claude
      permission: {permission}
      facets:
        instruction: test
"#
    )
}

fn permission_lua(permission: &str) -> String {
    permission_lua_value(&format!(r#""{permission}""#))
}

fn permission_lua_value(permission: &str) -> String {
    format!(
        r#"local r = require("releash")

return r.workflow{{
  description = "permission contract",
  main = r.session{{ provider = r.provider.claude, permission = {permission}, facets = {{ instruction = 'test' }} }},
}}
"#
    )
}

fn inline_child_permission_yaml(permission: &str) -> String {
    format!(
        r#"
description: permission contract
nodes:
  main:
    sequence:
      children:
      - session:
          provider: claude
          permission: {permission}
          facets:
            instruction: test
"#
    )
}

fn named_inline_child_permission_yaml(permission: &str) -> String {
    format!(
        r#"
description: permission contract
nodes:
  main:
    sequence:
      children:
      - review:
          session:
            provider: claude
            permission: {permission}
            facets:
              instruction: test
"#
    )
}

fn inline_child_permission_lua(permission: &str) -> String {
    format!(
        r#"local r = require("releash")

local child = r.session{{ provider = r.provider.claude, permission = "{permission}", facets = {{ instruction = 'test' }} }}
return r.workflow{{
  description = "permission contract",
  main = r.sequence{{ children = {{ r.child{{ node = child }} }} }},
}}
"#
    )
}

#[test]
fn test_診断_yamlとluaのsession_lifetimeは未知の値をerrorにする() {
    // Given
    for (value, invalid) in [
        ("singleton", false),
        ("transient", false),
        ("unknown", true),
    ] {
        let yaml = permission_yaml(value).replace("permission:", "lifetime:");
        let lua = permission_lua(value).replace("permission =", "lifetime =");
        // When
        let yaml = diagnose_workflow_source(&yaml, Some("permission"));
        let lua = diagnose_lua("permission.lua", &lua, Some("permission"));
        // Then
        for result in [yaml, lua] {
            assert_eq!(result.has_errors(), invalid, "{:?}", result.diagnostics);
            if invalid {
                assert!(result
                    .diagnostics
                    .iter()
                    .any(|item| item.message.contains("lifetime")));
            } else {
                assert_eq!(
                    result.workflow.unwrap().nodes[0]
                        .session()
                        .unwrap()
                        .lifetime
                        .as_str(),
                    value
                );
            }
        }
    }
}

#[test]
fn test_診断_yamlとluaのsession_permission_4値をerrorなしで受理する() {
    // Given

    for permission in ["manual", "auto", "bypass", "read-only"] {
        // When
        let yaml = diagnose_workflow_source(&permission_yaml(permission), Some("permission"));
        let lua = diagnose_lua(
            "permission.lua",
            &permission_lua(permission),
            Some("permission"),
        );
        // Then
        assert!(
            !yaml.has_errors(),
            "YAML {permission} produced diagnostics: {:?}",
            yaml.diagnostics
        );
        assert!(
            !lua.has_errors(),
            "Lua {permission} produced diagnostics: {:?}",
            lua.diagnostics
        );
    }
}

#[test]
fn test_診断_yamlとluaの不正permissionは同じwfs002でfield位置を示す() {
    // Given

    for invalid in ["unknown", "acceptEdits", "danger-full-access"] {
        // When
        let yaml = diagnose_workflow_source(&permission_yaml(invalid), Some("permission"));
        let lua = diagnose_lua(
            "permission.lua",
            &permission_lua(invalid),
            Some("permission"),
        );
        // Then
        let [yaml_item] = yaml.diagnostics.as_slice() else {
            panic!("{:?}", yaml.diagnostics)
        };
        let [lua_item] = lua.diagnostics.as_slice() else {
            panic!("{:?}", lua.diagnostics)
        };

        assert_eq!(yaml_item.code, "WFS002");
        assert_eq!(lua_item.code, yaml_item.code);
        assert_eq!(yaml_item.stage, DiagnosticStage::ParseShape);
        assert_eq!(lua_item.stage, yaml_item.stage);
        assert_eq!(yaml_item.message, lua_item.message);
        assert_eq!(yaml_item.field.as_deref(), Some("permission"));
        assert_eq!(lua_item.field, yaml_item.field);
        assert_eq!(yaml_item.span.as_ref().unwrap().start_line, 7);
        assert_eq!(lua_item.span.as_ref().unwrap().start_line, 5);
        assert!(yaml.workflow.is_none());
        assert!(lua.workflow.is_none());
    }
}

#[test]
fn test_診断_yamlとluaの非文字列permissionは同じwfs002でfield位置を示す() {
    // Given

    // When
    let yaml = diagnose_workflow_source(&permission_yaml("5"), Some("permission"));
    let lua = diagnose_lua(
        "permission.lua",
        &permission_lua_value("5"),
        Some("permission"),
    );
    // Then
    let [yaml_item] = yaml.diagnostics.as_slice() else {
        panic!("{:?}", yaml.diagnostics)
    };
    let [lua_item] = lua.diagnostics.as_slice() else {
        panic!("{:?}", lua.diagnostics)
    };

    assert_eq!(yaml_item.code, "WFS002");
    assert_eq!(lua_item.code, yaml_item.code);
    assert_eq!(yaml_item.stage, DiagnosticStage::ParseShape);
    assert_eq!(lua_item.stage, yaml_item.stage);
    assert_eq!(yaml_item.message, "field 'permission' must be string");
    assert_eq!(lua_item.message, yaml_item.message);
    assert_eq!(yaml_item.field.as_deref(), Some("permission"));
    assert_eq!(lua_item.field, yaml_item.field);
    assert!(yaml.workflow.is_none());
    assert!(lua.workflow.is_none());
}

#[test]
fn test_診断_childrenインラインsessionの不正permissionはtop_levelとluaに一致する() {
    // Given

    // When
    let top_level = diagnose_workflow_source(&permission_yaml("acceptEdits"), Some("permission"));
    let inline_child = diagnose_workflow_source(
        &inline_child_permission_yaml("acceptEdits"),
        Some("permission"),
    );
    let named_inline_child = diagnose_workflow_source(
        &named_inline_child_permission_yaml("acceptEdits"),
        Some("permission"),
    );
    let lua = diagnose_lua(
        "permission.lua",
        &inline_child_permission_lua("acceptEdits"),
        Some("permission"),
    );

    // Then
    let [top_level_item] = top_level.diagnostics.as_slice() else {
        panic!("{:?}", top_level.diagnostics)
    };
    let [inline_child_item] = inline_child.diagnostics.as_slice() else {
        panic!("{:?}", inline_child.diagnostics)
    };
    let [named_inline_child_item] = named_inline_child.diagnostics.as_slice() else {
        panic!("{:?}", named_inline_child.diagnostics)
    };
    let [lua_item] = lua.diagnostics.as_slice() else {
        panic!("{:?}", lua.diagnostics)
    };
    for item in [inline_child_item, named_inline_child_item, lua_item] {
        assert_eq!(item.code, top_level_item.code);
        assert_eq!(item.stage, top_level_item.stage);
        assert_eq!(item.message, top_level_item.message);
        assert_eq!(item.field, top_level_item.field);
    }
    assert_eq!(inline_child_item.node_name.as_deref(), Some("main"));
    assert_eq!(inline_child_item.span.as_ref().unwrap().start_line, 9);
    assert_eq!(named_inline_child_item.node_name.as_deref(), Some("main"));
    assert_eq!(
        named_inline_child_item.span.as_ref().unwrap().start_line,
        10
    );
    assert_eq!(lua_item.span.as_ref().unwrap().start_line, 3);
    assert!(top_level.workflow.is_none());
    assert!(inline_child.workflow.is_none());
    assert!(named_inline_child.workflow.is_none());
    assert!(lua.workflow.is_none());
}

fn assert_same_diagnostics(lua: &WorkflowSourceDiagnostics, yaml: &WorkflowSourceDiagnostics) {
    let mut expected = yaml.diagnostics.iter().collect::<Vec<_>>();
    for item in &lua.diagnostics {
        let index = expected
            .iter()
            .position(|other| {
                item.code == other.code
                    && item.stage == other.stage
                    && item.message == other.message
                    && item.severity == other.severity
            })
            .unwrap_or_else(|| panic!("Lua: {item:?}, YAML: {expected:?}"));
        expected.swap_remove(index);
    }
    assert!(expected.is_empty(), "{expected:?}");
}

#[test]
fn test_規則の診断_列挙型の条件を指定したフィールドの位置を返す() {
    // Given
    let source = include_str!("fixtures/invalid/WFT001_when-on-enum.yml");
    let span_map = YamlSpanMap::parse(source).unwrap();
    let expected = span_map
        .field_span("nodes.main.sequence.children[0].judge.rules[0].when.on")
        .expect("fixture must have when.on span");
    // When
    let diagnosis = diagnose_workflow_source(source, Some("WFT001_when-on-enum"));
    // Then
    let item = diagnosis
        .diagnostics
        .iter()
        .find(|item| item.code == "WFT001")
        .expect("fixture must produce WFT001");
    assert_eq!(item.field.as_deref(), Some("rules.when.on"));
    assert_eq!(item.span, Some(expected));
}

#[test]
fn test_到達性の診断_到達不能な部分グラフの遷移先も報告する() {
    // Given
    let source = include_str!("fixtures/invalid/WFC001_unreachable-subgraph.yml");
    // When
    let diagnosis = diagnose_workflow_source(source, Some("unreachable-subgraph"));
    // Then
    for node_name in ["orphan", "target"] {
        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|item| item.code == "WFC001"
                    && item.stage == DiagnosticStage::ControlFlow
                    && item.node_name.as_deref() == Some(node_name)),
            "expected WFC001 for {node_name}, got: {:?}",
            diagnosis.diagnostics
        );
    }
}

#[test]
fn test_コマンドの診断_空のコマンドはluaとyamlで同じエラーになる() {
    // Given
    // When
    let yaml = diagnose_workflow_source(
        r#"

description: Review
nodes:
  main:
    command: ""
"#,
        Some("review"),
    );
    let lua = diagnose_lua(
        "review.lua",
        r#"
local r = require("releash")
return r.workflow{
  description = "Review",
  main = r.command{ command = "" },
}
"#,
        Some("review"),
    );
    // Then
    let yaml_error = yaml
        .diagnostics
        .iter()
        .find(|item| item.severity == Severity::Error)
        .unwrap();
    let lua_error = lua
        .diagnostics
        .iter()
        .find(|item| item.severity == Severity::Error)
        .unwrap();

    assert_eq!(lua_error.code, yaml_error.code);
    assert_eq!(lua_error.stage, yaml_error.stage);
    assert_eq!(lua_error.message, yaml_error.message);
    assert_eq!(
        lua_error.span.as_ref().unwrap().source.as_deref(),
        Some("review.lua")
    );
}

#[test]
fn test_コマンドの環境変数_yamlとluaが同じworkflow_definitionになる() {
    // Given
    // When
    let yaml = diagnose_workflow_source(
        r#"
description: env equivalence
schemas:
  document-contract:
    type: object
    properties:
      body:
        type: object
        properties:
          text: string
        required: [text]
    required:
      - body
nodes:
  main:
    command: printf
    input:
      - document: document-contract
      - context
    env:
      DOC: document
      BODY: document.body.text
      SPEC_DIR: context.spec_dir
"#,
        Some("env-equivalence"),
    );
    let lua = diagnose_lua(
        "env-equivalence.lua",
        r#"local r = require("releash")
local document_contract = r.schema.object{
  name = "document-contract",
  properties = { body = r.schema.object{
    properties = { text = r.schema.string{} }, required = { "text" },
  } },
  required = { "body" },
}
local document = r.input("document", document_contract)
local context = r.input("context")
return r.workflow{
  description = "env equivalence",
  main = r.command{
    command = "printf",
    input = { document, context },
    env = { DOC = document, BODY = document.body.text, SPEC_DIR = context.spec_dir },
  },
}
"#,
        Some("env-equivalence"),
    );

    // Then
    assert!(!yaml.has_errors(), "{:?}", yaml.diagnostics);
    assert!(!lua.has_errors(), "{:?}", lua.diagnostics);
    assert_eq!(yaml.workflow, lua.workflow);
}

#[test]
fn test_コマンドの環境変数_yamlとluaが同じ参照error_codeを返す() {
    // Given
    let cases = [
        (
            "env-not-map",
            r#"
description: invalid env
nodes:
  main:
    command: "true"
    input:
      - document
    env: document
"#,
            r#"local r = require("releash")
local document = r.input("document")
return r.workflow{
  description = "invalid env",
  main = r.command{ command = "true", input = { document }, env = document },
}
"#,
            "WFS002",
        ),
        (
            "env-value-not-input",
            r#"
description: invalid env
nodes:
  main:
    command: "true"
    input:
      - document
    env:
      DOC: 2
"#,
            r#"local r = require("releash")
local document = r.input("document")
return r.workflow{
  description = "invalid env",
  main = r.command{ command = "true", input = { document }, env = { DOC = 2 } },
}
"#,
            "WFS002",
        ),
        (
            "unknown-input",
            r#"
description: invalid env
nodes:
  main:
    command: "true"
    input:
      - document
    env:
      DOC: missing
"#,
            r#"local r = require("releash")
local document = r.input("document")
local missing = r.input("missing")
return r.workflow{
  description = "invalid env",
  main = r.command{ command = "true", input = { document }, env = { DOC = missing } },
}
"#,
            "WFR003",
        ),
        (
            "unknown-contract-field",
            r#"
description: invalid env
schemas:
  document-contract:
    type: object
    properties:
      body: string
    required:
      - body
nodes:
  main:
    command: "true"
    input:
      - document: document-contract
    env:
      DOC: document.missing
"#,
            r#"local r = require("releash")
local document_contract = r.schema.object{
  name = "document-contract",
  properties = { body = r.schema.string{} },
  required = { "body" },
}
local document = r.input("document", document_contract)
return r.workflow{
  description = "invalid env",
  main = r.command{
    command = "true", input = { document }, env = { DOC = document.missing },
  },
}
"#,
            "WFR003",
        ),
        (
            "reserved-env",
            r#"
description: invalid env
nodes:
  main:
    command: "true"
    input:
      - document
    env:
      RELEASH_WORKTREE_PATH: document
"#,
            r#"local r = require("releash")
local document = r.input("document")
return r.workflow{
  description = "invalid env",
  main = r.command{
    command = "true", input = { document },
    env = { RELEASH_WORKTREE_PATH = document },
  },
}
"#,
            "WFR004",
        ),
        (
            "invalid-env-name",
            r#"
description: invalid env
nodes:
  main:
    command: "true"
    input:
      - document
    env:
      BAD-NAME: document
"#,
            r#"local r = require("releash")
local document = r.input("document")
return r.workflow{
  description = "invalid env",
  main = r.command{
    command = "true", input = { document }, env = { ["BAD-NAME"] = document },
  },
}
"#,
            "WFS006",
        ),
    ];

    for (name, yaml_source, lua_source, expected_code) in cases {
        // When
        let yaml = diagnose_workflow_source(yaml_source, Some(name));
        let lua = diagnose_lua(&format!("{name}.lua"), lua_source, Some(name));
        // Then
        assert!(yaml.has_errors(), "{name}: {:?}", yaml.diagnostics);
        assert!(lua.has_errors(), "{name}: {:?}", lua.diagnostics);
        let expected_stage = expected_stage_for_code(expected_code);
        assert!(
            yaml.diagnostics
                .iter()
                .any(|item| item.code == expected_code && item.stage == expected_stage),
            "{name}: {:?}",
            yaml.diagnostics
        );
        assert!(
            lua.diagnostics
                .iter()
                .any(|item| item.code == expected_code && item.stage == expected_stage),
            "{name}: {:?}",
            lua.diagnostics
        );
    }
}

#[test]
fn test_コマンドの環境変数_command以外のnodeとenvというnode名を拒否する() {
    // Given
    for (kind, body, lua_node) in [
        (
            "session",
            "session:\n      provider: claude\n    env: {}",
            "r.session{ provider = r.provider.claude, env = {} }",
        ),
        (
            "fanout",
            "fanout:\n      children: [worker]\n    env: {}",
            "r.fanout{ children = {}, env = {} }",
        ),
        (
            "sequence",
            "sequence:\n      children: [worker]\n    env: {}",
            "r.sequence{ children = {}, env = {} }",
        ),
    ] {
        let source = format!(
                "\ndescription: invalid env\nnodes:\n  main:\n    {body}\n  worker:\n    command: true\n"
            );
        // When
        let diagnosis = diagnose_workflow_source(&source, None);
        // Then
        assert!(
            diagnosis
                .diagnostics
                .iter()
                .any(|item| item.code == "WFS002" && item.field.as_deref() == Some("env")),
            "{kind}: {:?}",
            diagnosis.diagnostics
        );
        assert!(diagnosis.workflow.is_none());

        // When
        let lua = diagnose_lua(
                &format!("{kind}-env.lua"),
                &format!(
                    "local r = require(\"releash\")\nreturn r.workflow{{ description = \"invalid env\", main = {lua_node} }}"
                ),
                Some(&format!("{kind}-env")),
            );
        // Then
        assert!(
            lua.diagnostics.iter().any(|item| item.code == "WFS002"),
            "{kind}: {:?}",
            lua.diagnostics
        );
        assert!(lua.workflow.is_none());
    }

    for reserved_name in ["env", "session"] {
        let workflow_name = format!("{reserved_name}-node-name");
        // When
        let node_name = diagnose_workflow_source(
                &format!(
                    "\ndescription: reserved node name\nnodes:\n  main:\n    command: true\n  {reserved_name}:\n    command: true\n"
                ),
                None,
            );
        // Then
        assert!(node_name.diagnostics.iter().any(|item| {
            item.code == "WFR004" && item.node_name.as_deref() == Some(reserved_name)
        }));
        assert!(node_name.workflow.is_none());

        // When
        let lua_node_name = diagnose_lua(
                &format!("{workflow_name}.lua"),
                &format!(
                    "local r = require(\"releash\")\nlocal child = r.command{{ name = \"{reserved_name}\", command = \"true\" }}\nreturn r.workflow{{\n  description = \"reserved node name\",\n  main = r.sequence{{ children = {{ r.child{{ node = child }} }} }},\n}}\n"
                ),
                Some(&workflow_name),
            );
        // Then
        assert!(lua_node_name
            .diagnostics
            .iter()
            .any(|item| item.code == "WFR004"));
        assert!(lua_node_name.workflow.is_none());
    }
}

#[test]
fn test_多段参照診断_yamlとluaでcode_stage_messageが一致する() {
    // Given
    let cases = [
        (
            "wiring",
            "WFR007",
            r#"
description: wiring
schemas:
  result:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    sequence:
      children:
        - source
        - target:
            inputs:
              value: source.outer.missing
  source:
    command: source
    artifact: result
  target:
    command: target
    input: [value]
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target", input = { r.input("value") } }
return r.workflow{ description = "wiring", main = r.sequence{ children = {
  r.child{ node = source },
  r.child{ node = target, inputs = { value = source.outer.missing } },
} } }
"#,
        ),
        (
            "env",
            "WFR003",
            r#"
description: env
schemas:
  document:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    command: target
    input:
      - doc: document
    env:
      VALUE: doc.outer.missing
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local doc = r.input("doc", document)
return r.workflow{ description = "env", main = r.command{
  command = "target", input = { doc }, env = { VALUE = doc.outer.missing },
} }
"#,
        ),
        (
            "template",
            "WFR003",
            r#"
description: template
schemas:
  document:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    command: "echo {{ doc.outer.missing }}"
    input:
      - doc: document
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local doc = r.input("doc", document)
return r.workflow{ description = "template", main = r.command{
  command = "echo {{ doc.outer.missing }}", input = { doc },
} }
"#,
        ),
        (
            "when",
            "WFT001",
            r#"
description: when
schemas:
  result:
    type: object
    properties:
      outer:
        type: object
        properties:
          flag:
            type: boolean
        required: [flag]
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - when:
                  on: outer.missing
                  then: "yes"
                next: "no"
        - "yes"
        - "no"
  source:
    command: source
    artifact: result
  "yes":
    command: yes
  "no":
    command: no
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  outer = r.schema.object{ properties = { flag = r.schema.boolean() }, required = { "flag" } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local yes = r.command{ name = "yes", command = "yes" }
local no = r.command{ name = "no", command = "no" }
return r.workflow{ description = "when", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.when{ on = source.outer.missing, on_true = yes, next = no } } },
  r.child{ node = yes }, r.child{ node = no },
} } }
"#,
        ),
        (
            "switch",
            "WFT002",
            r#"
description: switch
schemas:
  result:
    type: object
    properties:
      outer:
        type: object
        properties:
          verdict:
            type: string
            enum: [A]
        required: [verdict]
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - switch:
                  on: outer.missing
                  cases:
                    A: target
        - target
  source:
    command: source
    artifact: result
  target:
    command: target
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  outer = r.schema.object{ properties = { verdict = r.schema.string{ enum = { "A" } } }, required = { "verdict" } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target" }
return r.workflow{ description = "switch", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.switch{ on = source.outer.missing, cases = { A = target } } } },
  r.child{ node = target },
} } }
"#,
        ),
        (
            "items",
            "WFR003",
            r#"
description: items
schemas:
  result:
    type: object
    properties:
      outer:
        type: object
        properties:
          values:
            type: array
            items: item
  item: string
nodes:
  main:
    sequence:
      children: [source, spread]
  source:
    command: source
    artifact: result
  spread:
    fanout:
      items: source.outer.missing
      children: [worker]
  worker:
    command: worker
    input: [item]
"#,
            r#"local r = require("releash")
local item = r.schema.string{}
local result = r.schema.object{ properties = {
  outer = r.schema.object{ properties = { values = r.schema.array{ items = item } } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local worker = r.command{ name = "worker", command = "worker", input = { r.input("item") } }
local spread = r.fanout{ name = "spread", items = source.outer.missing, children = { r.child{ node = worker } } }
return r.workflow{ description = "items", main = r.sequence{ children = {
  r.child{ node = source }, r.child{ node = spread },
} } }
"#,
        ),
        (
            "wiring-intermediate-missing",
            "WFR007",
            r#"
description: wiring intermediate missing
schemas:
  result:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    sequence:
      children:
        - source
        - target:
            inputs:
              value: source.outer.missing.value
  source:
    command: source
    artifact: result
  target:
    command: target
    input: [value]
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target", input = { r.input("value") } }
return r.workflow{ description = "wiring intermediate missing", main = r.sequence{ children = {
  r.child{ node = source },
  r.child{ node = target, inputs = { value = source.outer.missing.value } },
} } }
"#,
        ),
        (
            "when-intermediate-missing",
            "WFT001",
            r#"
description: when intermediate missing
schemas:
  result:
    type: object
    properties:
      route:
        type: object
        properties:
          flag:
            type: boolean
        required: [flag]
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - when:
                  on: route.missing.flag
                  then: "yes"
                next: "no"
        - "yes"
        - "no"
  source:
    command: source
    artifact: result
  "yes":
    command: yes
  "no":
    command: no
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  route = r.schema.object{ properties = { flag = r.schema.boolean() }, required = { "flag" } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local yes = r.command{ name = "yes", command = "yes" }
local no = r.command{ name = "no", command = "no" }
return r.workflow{ description = "when intermediate missing", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.when{ on = source.route.missing.flag, on_true = yes, next = no } } },
  r.child{ node = yes }, r.child{ node = no },
} } }
"#,
        ),
        (
            "switch-intermediate-missing",
            "WFT002",
            r#"
description: switch intermediate missing
schemas:
  result:
    type: object
    properties:
      route:
        type: object
        properties:
          status:
            type: string
            enum: [ready]
        required: [status]
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - switch:
                  on: route.missing.status
                  cases:
                    ready: target
        - target
  source:
    command: source
    artifact: result
  target:
    command: target
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = {
  route = r.schema.object{ properties = { status = r.schema.string{ enum = { "ready" } } }, required = { "status" } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target" }
return r.workflow{ description = "switch intermediate missing", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.switch{ on = source.route.missing.status, cases = { ready = target } } } },
  r.child{ node = target },
} } }
"#,
        ),
        (
            "env-intermediate-missing",
            "WFR003",
            r#"
description: env intermediate missing
schemas:
  document:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    command: target
    input:
      - doc: document
    env:
      VALUE: doc.outer.missing.value
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local doc = r.input("doc", document)
return r.workflow{ description = "env intermediate missing", main = r.command{
  command = "target", input = { doc }, env = { VALUE = doc.outer.missing.value },
} }
"#,
        ),
        (
            "template-intermediate-missing",
            "WFR003",
            r#"
description: template intermediate missing
schemas:
  document:
    type: object
    properties:
      outer:
        type: object
        properties:
          value: string
nodes:
  main:
    command: "echo {{ doc.outer.missing.value }}"
    input:
      - doc: document
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.object{ properties = { value = r.schema.string{} } },
} }
local doc = r.input("doc", document)
return r.workflow{ description = "template intermediate missing", main = r.command{
  command = "echo {{ doc.outer.missing.value }}", input = { doc },
} }
"#,
        ),
        (
            "items-intermediate-missing",
            "WFR003",
            r#"
description: items intermediate missing
schemas:
  result:
    type: object
    properties:
      batch:
        type: object
        properties:
          values:
            type: array
            items: item
  item: string
nodes:
  main:
    sequence:
      children: [source, spread]
  source:
    command: source
    artifact: result
  spread:
    fanout:
      items: source.batch.missing.values
      children: [worker]
  worker:
    command: worker
    input: [item]
"#,
            r#"local r = require("releash")
local item = r.schema.string{}
local result = r.schema.object{ properties = {
  batch = r.schema.object{ properties = { values = r.schema.array{ items = item } } },
} }
local source = r.command{ name = "source", command = "source", artifact = result }
local worker = r.command{ name = "worker", command = "worker", input = { r.input("item") } }
local spread = r.fanout{ name = "spread", items = source.batch.missing.values, children = { r.child{ node = worker } } }
return r.workflow{ description = "items intermediate missing", main = r.sequence{ children = {
  r.child{ node = source }, r.child{ node = spread },
} } }
"#,
        ),
        (
            "wiring-non-object",
            "WFR007",
            r#"
description: wiring non-object
schemas:
  result:
    type: object
    properties:
      outer: string
nodes:
  main:
    sequence:
      children:
        - source
        - target:
            inputs:
              value: source.outer.value
  source:
    command: source
    artifact: result
  target:
    command: target
    input: [value]
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = { outer = r.schema.string{} } }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target", input = { r.input("value") } }
return r.workflow{ description = "wiring non-object", main = r.sequence{ children = {
  r.child{ node = source },
  r.child{ node = target, inputs = { value = source.outer.value } },
} } }
"#,
        ),
        (
            "env-non-object",
            "WFR003",
            r#"
description: env non-object
schemas:
  document:
    type: object
    properties:
      outer: string
nodes:
  main:
    command: target
    input:
      - doc: document
    env:
      VALUE: doc.outer.value
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.string{},
} }
local doc = r.input("doc", document)
return r.workflow{ description = "env non-object", main = r.command{
  command = "target", input = { doc }, env = { VALUE = doc.outer.value },
} }
"#,
        ),
        (
            "template-non-object",
            "WFR003",
            r#"
description: template non-object
schemas:
  document:
    type: object
    properties:
      outer: string
nodes:
  main:
    command: "echo {{ doc.outer.value }}"
    input:
      - doc: document
"#,
            r#"local r = require("releash")
local document = r.schema.object{ name = "document", properties = {
  outer = r.schema.string{},
} }
local doc = r.input("doc", document)
return r.workflow{ description = "template non-object", main = r.command{
  command = "echo {{ doc.outer.value }}", input = { doc },
} }
"#,
        ),
        (
            "when-non-object",
            "WFT001",
            r#"
description: when non-object
schemas:
  result:
    type: object
    properties:
      outer: string
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - when:
                  on: outer.flag
                  then: "yes"
                next: "no"
        - "yes"
        - "no"
  source:
    command: source
    artifact: result
  "yes":
    command: yes
  "no":
    command: no
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = { outer = r.schema.string{} } }
local source = r.command{ name = "source", command = "source", artifact = result }
local yes = r.command{ name = "yes", command = "yes" }
local no = r.command{ name = "no", command = "no" }
return r.workflow{ description = "when non-object", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.when{ on = source.outer.flag, on_true = yes, next = no } } },
  r.child{ node = yes }, r.child{ node = no },
} } }
"#,
        ),
        (
            "switch-non-object",
            "WFT002",
            r#"
description: switch non-object
schemas:
  result:
    type: object
    properties:
      outer: string
nodes:
  main:
    sequence:
      children:
        - source:
            rules:
              - switch:
                  on: outer.verdict
                  cases:
                    A: target
        - target
  source:
    command: source
    artifact: result
  target:
    command: target
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = { outer = r.schema.string{} } }
local source = r.command{ name = "source", command = "source", artifact = result }
local target = r.command{ name = "target", command = "target" }
return r.workflow{ description = "switch non-object", main = r.sequence{ children = {
  r.child{ node = source, rules = { r.switch{ on = source.outer.verdict, cases = { A = target } } } },
  r.child{ node = target },
} } }
"#,
        ),
        (
            "items-non-object",
            "WFR003",
            r#"
description: items non-object
schemas:
  result:
    type: object
    properties:
      outer: string
nodes:
  main:
    sequence:
      children: [source, spread]
  source:
    command: source
    artifact: result
  spread:
    fanout:
      items: source.outer.values
      children: [worker]
  worker:
    command: worker
    input: [item]
"#,
            r#"local r = require("releash")
local result = r.schema.object{ properties = { outer = r.schema.string{} } }
local source = r.command{ name = "source", command = "source", artifact = result }
local worker = r.command{ name = "worker", command = "worker", input = { r.input("item") } }
local spread = r.fanout{ name = "spread", items = source.outer.values, children = { r.child{ node = worker } } }
return r.workflow{ description = "items non-object", main = r.sequence{ children = {
  r.child{ node = source }, r.child{ node = spread },
} } }
"#,
        ),
    ];

    for (name, code, yaml_source, lua_source) in cases {
        // When
        let yaml = diagnose_workflow_source(yaml_source, Some(name));
        let lua = diagnose_lua(&format!("{name}.lua"), lua_source, Some(name));
        // Then
        let yaml_item = yaml
            .diagnostics
            .iter()
            .find(|item| item.code == code)
            .unwrap_or_else(|| panic!("{name} YAML: {:?}", yaml.diagnostics));
        let lua_item = lua
            .diagnostics
            .iter()
            .find(|item| item.code == code)
            .unwrap_or_else(|| panic!("{name} Lua: {:?}", lua.diagnostics));
        assert_eq!(lua_item.code, yaml_item.code, "{name}");
        assert_eq!(lua_item.stage, yaml_item.stage, "{name}");
        assert_eq!(lua_item.message, yaml_item.message, "{name}");
    }
}
#[test]
fn test_lua診断_別のsequenceの子への遷移と空のcommandを各builder行で報告する() {
    // Given
    let source = r#"local r=require('releash')
local a=r.command{name='inner_a',command='true'}
local b=r.command{name='inner_b',command='true'}
local group=r.sequence{name='group',children={r.child{node=a,rules={}},r.child{node=b,rules={}}}}
local first=r.command{name='first',command=''}
local main=r.sequence{children={r.child{node=first,rules={r.next(b)}},r.child{node=group}}}
return r.workflow{description='test',main=main}"#;
    let yaml="\ndescription: test\nnodes:\n  main: {sequence: {children: [{first: {rules: [{next: inner_b}]}}, group]}}\n  first: {command: ''}\n  group: {sequence: {children: [{inner_a: {rules: []}}, {inner_b: {rules: []}}]}}\n  inner_a: {command: 'true'}\n  inner_b: {command: 'true'}";
    // When
    let lua = diagnose_lua("sample.lua", source, Some("sample"));
    let expected = diagnose_workflow_source(yaml, None);
    // Then
    assert_eq!(lua.diagnostics.len(), 4, "{:?}", lua.diagnostics);
    assert_eq!(expected.diagnostics.len(), 4);
    assert_same_diagnostics(&lua, &expected);
    for item in lua.diagnostics {
        let line = match (item.code.as_str(), item.node_name.as_deref()) {
            ("WFC006" | "WFC001", Some("group")) => 4,
            ("WFC001", Some("inner_b")) => 3,
            ("WFS006", Some("first")) => 5,
            _ => panic!("{item:?}"),
        };
        assert_eq!(item.span.unwrap().start_line, line);
    }
}

#[test]
fn test_lua変換_同名の遷移先を区別し配列を含む無名contractを共有する() {
    // Given
    let source = r#"local r=require('releash')
local function result(name)
 return r.schema.object{name=name,properties={files=r.schema.array{items=r.schema.object{properties={path=r.schema.string{}}}}}}
end
local a=r.command{name='work',command='first',artifact=result()}
local b=r.command{name='work',command='second',artifact=result()}
local c=r.command{name='endnode',command='last',artifact=result('named')}
local main=r.sequence{children={r.child{node=a,rules={r.next(b)}},r.child{node=b,rules={r.next(c)}}}}
return r.workflow{description='test',main=main}"#;
    // When
    let result = diagnose_lua("sample.lua", source, None);
    // Then
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    let children = &wf.root_sequence().unwrap().children;
    assert_ne!(children[0].name, children[1].name);
    let first = wf.node_by_name(&children[0].name).unwrap();
    let second = wf.node_by_name(&children[1].name).unwrap();
    assert!(first.artifact.is_some());
    assert_eq!(first.artifact, second.artifact);
    assert_ne!(first.artifact, wf.node_by_name("endnode").unwrap().artifact);
}

#[test]
fn test_lua診断_同名の契約をyamlと同じ診断で拒否する() {
    // Given
    let source = r#"local r=require('releash')
local a=r.schema.object{name='out',properties={p=r.schema.string{}}}
local b=r.schema.object{name='out',properties={q=r.schema.string{}}}
local first=r.command{name='first',command='true',artifact=a}
local second=r.command{name='second',command='true',artifact=b}
local main=r.sequence{children={r.child{node=first},r.child{node=second}}}
return r.workflow{description='test',main=main}"#;
    let compact = "\ndescription: test\nschemas:\n  out: {type: object, properties: {p: string}}\n  out: {type: object, properties: {q: string}}\nnodes:\n  main: {sequence: {children: [first, second]}}\n  first: {command: 'true', artifact: out}\n  second: {command: 'true', artifact: out}";
    let yaml = r#"
description: test
schemas:
  out:
    properties:
      q: string
    type: object
  out:
    properties:
      p: string
    type: object
nodes:
  main: {sequence: {children: [first, second]}}
  first: {command: 'true', artifact: out}
  second: {command: 'true', artifact: out}
"#;
    // When
    let lua = diagnose_lua("sample.lua", source, Some("sample"));
    let expected = diagnose_workflow_source(yaml, None);
    let compact_result = diagnose_workflow_source(compact, None);
    // Then
    assert!(expected.has_errors(), "{expected:?}");
    assert_same_diagnostics(&lua, &expected);
    assert_eq!(lua.diagnostics.len(), 1);
    assert_eq!(compact_result.diagnostics.len(), 1);
    for (item, other) in lua.diagnostics.iter().zip(compact_result.diagnostics) {
        assert!(item.node_name.is_none());
        let span = item.span.as_ref().unwrap();
        assert_eq!(span.source.as_deref(), Some("sample.lua"));
        assert_eq!(span.start_line, 6);
        assert_eq!(item.code, other.code);
        assert_eq!(item.stage, other.stage);
        assert_eq!(item.severity, other.severity);
        for message in [&item.message, &other.message] {
            assert!(message.contains("duplicate mapping key: out"), "{message}");
        }
    }
}

#[test]
fn test_起点の診断_luaの必須引数の省略とyamlの起点欠落を区別する() {
    // Given
    let source = "local r=require('releash')\nreturn r.workflow{description='test'}";
    let yaml = "\ndescription: test\nnodes:\n  other: {command: 'true'}";
    // When
    let lua = diagnose_lua("sample.lua", source, Some("sample"));
    let yaml = diagnose_workflow_source(yaml, None);
    // Then
    assert_eq!(lua.diagnostics.len(), 1);
    let item = &lua.diagnostics[0];
    assert_eq!(item.code, "WFS002");
    assert_eq!(item.stage, DiagnosticStage::ParseShape);
    assert_eq!(item.field.as_deref(), Some("main"));
    assert!(
        yaml.diagnostics
            .iter()
            .any(|d| d.code == "WFR006" && d.stage == DiagnosticStage::Resolve),
        "{yaml:?}"
    );
}

#[test]
fn test_lua診断_明示名が無名の子の内部名と重なってもyamlの名前検査に委ねる() {
    // Given
    let source = r#"local r=require('releash')
local first=r.command{name='main#1',command='true'}
local second=r.command{command='true'}
return r.workflow{description='test',main=r.sequence{children={r.child{node=first},r.child{node=second}}}}"#;
    let yaml = r#"
description: test
nodes:
  main: {sequence: {children: ['main#1', {command: 'true'}]}}
  'main#1': {command: 'true'}
"#;
    // When
    let lua = diagnose_lua("sample.lua", source, None);
    let expected = diagnose_workflow_source(yaml, None);
    // Then
    assert!(expected.has_errors());
    assert_same_diagnostics(&lua, &expected);
}

#[test]
fn test_lua診断_無名の子の環境変数名が不正なら子の宣言行を指す() {
    // Given
    let source = r#"local r=require('releash')
local text=r.input('text')
local child=r.command{command='true',input={text},env={['BAD-NAME']=text}}
local main=r.sequence{children={r.child{node=child}}}
return r.workflow{description='test',main=main}"#;
    let yaml = r#"
description: test
nodes:
  main:
    sequence:
      children:
        - command: 'true'
          input: [text]
          env: {BAD-NAME: text}
"#;
    // When
    let lua = diagnose_lua("sample.lua", source, None);
    let expected = diagnose_workflow_source(yaml, None);
    // Then
    assert_same_diagnostics(&lua, &expected);
    assert_eq!(lua.diagnostics.len(), 1);
    let item = &lua.diagnostics[0];
    assert_eq!(item.node_name.as_deref(), Some("main#0"));
    let span = item.span.as_ref().unwrap();
    assert_eq!(span.source.as_deref(), Some("sample.lua"));
    assert_eq!(span.start_line, 3);
}

fn workflow_with_two_contracts(second: &str) -> String {
    format!(
        r#"local r=require('releash')
local a=r.schema.object{{properties={{p=r.schema.string{{}}}}}}
local b=r.schema.object{{{second}}}
local first=r.command{{name='first',command='true',artifact=a}}
local second=r.command{{name='second',command='true',artifact=b}}
return r.workflow{{description='test',main=r.sequence{{children={{r.child{{node=first}},r.child{{node=second}}}}}}}}"#
    )
}

#[test]
fn test_lua契約_中身の異なる無名契約を別々に登録する() {
    // Given
    let source = workflow_with_two_contracts("properties={q=r.schema.string{}}");
    // When
    let result = diagnose_lua("sample.lua", &source, None);
    // Then
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    assert_eq!(wf.schemas.len(), 2);
    let a = wf.node_by_name("first").unwrap().artifact.as_ref().unwrap();
    let b = wf
        .node_by_name("second")
        .unwrap()
        .artifact
        .as_ref()
        .unwrap();
    assert_ne!(a, b);
    assert_ne!(wf.schemas[a], wf.schemas[b]);
}

#[test]
fn test_lua契約_生成名に重なる明示名を保ち無名契約に別の名前を付ける() {
    // Given
    let source = workflow_with_two_contracts("name='schema-1',properties={p=r.schema.string{}}");
    // When
    let result = diagnose_lua("sample.lua", &source, None);
    // Then
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let wf = result.workflow.unwrap();
    assert_eq!(wf.schemas.len(), 2);
    let a = wf.node_by_name("first").unwrap().artifact.as_ref().unwrap();
    let b = wf
        .node_by_name("second")
        .unwrap()
        .artifact
        .as_ref()
        .unwrap();
    assert_ne!(a, b);
    assert_eq!(b, "schema-1");
    assert_eq!(wf.schemas[a], wf.schemas[b]);
}

#[test]
fn test_lua契約_配列の要素と子の入力に別々に作った同じ無名契約を使える() {
    // Given
    let source = r#"local r=require('releash')
local function topic() return r.schema.object{properties={label=r.schema.string{}},required={'label'}} end
local scan=r.command{command='scan',artifact=r.schema.object{properties={topics=r.schema.array{items=topic()}},required={'topics'}}}
local worker=r.command{command='work',input={r.input('topic',topic())}}
local spread=r.fanout{items=scan.topics,children={r.child{node=worker,inputs={topic=r.items}}}}
return r.workflow{description='test',main=r.sequence{children={r.child{node=scan},r.child{node=spread}}}}"#;
    // When
    let result = diagnose_lua("sample.lua", source, None);
    // Then
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(result.workflow.unwrap().schemas.len(), 2);
}
