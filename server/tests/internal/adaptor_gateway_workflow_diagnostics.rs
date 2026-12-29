use releashd::test_support::integration::workflow::diagnose_lua_workflow_source;
use releashd::test_support::integration::workflow::diagnose_workflow_source;
use releashd::test_support::integration::workflow::DiagnosticStage;
use releashd::test_support::integration::workflow::Severity;

const MERGED_REFERENCES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/src/adaptor/gateway/workflow/fixtures/valid/sequence-merged-references.yml"
));

#[test]
pub fn test_sequence宣言の診断_luaの入れ子とrequire先のbuilder位置を指す() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let component = r#"local r = require("releash")
return function()
  local result = r.schema.object{ properties = {} }
  local nested = r.sequence({
    name = "nested",
    children = { r.child{ node = r.command{
      run = [[artifact = ignored, }]],
      artifact = result,
    } } },
    -- artifact = ignored
    artifact = result,
  })
  return r.sequence{
    children = { r.child{ node = nested } },
    artifact = result,
  }
end
"#;
    std::fs::create_dir(tmp.path().join("parts")).unwrap();
    std::fs::write(tmp.path().join("parts/sequence.lua"), component).unwrap();
    let inline = format!(
        "local component = (function()\n{component}\nend)()\nlocal r = require('releash')\nreturn r.workflow{{ description = 'test', main = component() }}"
    );
    let imported = "local r = require('releash')\nreturn r.workflow{ description = 'test', main = require('parts.sequence')() }";
    for (source, expected_source, offset) in [
        (inline.as_str(), "review.lua", 1),
        (imported, "parts/sequence.lua", 0),
    ] {
        // When
        let diagnosis =
            diagnose_lua_workflow_source("review.lua", source, tmp.path(), Some("review"));

        // Then
        assert_eq!(diagnosis.diagnostics.len(), 1);
        let diagnostic = &diagnosis.diagnostics[0];
        assert_eq!(diagnostic.code(), "WFS002");
        assert_eq!(diagnostic.message, "unknown field 'artifact'");
        assert_eq!(diagnostic.stage(), DiagnosticStage::ParseShape);
        assert_eq!(diagnostic.severity(), Severity::Error);
        let span = diagnostic.span.as_ref().unwrap();
        assert_eq!(span.source.as_deref(), Some(expected_source));
        assert_eq!(span.start_line, 4 + offset);
    }
}

#[test]
pub fn test_sequence多段参照の診断_実loaderが統合mapの参照を受理する() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sequence-merged-references.yml");
    std::fs::write(&path, MERGED_REFERENCES).unwrap();

    // When
    let diagnosis = diagnose_workflow_source(MERGED_REFERENCES, None);
    let loaded = releashd::test_support::integration::workflow::load_workflow(&path, tmp.path());

    // Then
    assert!(
        diagnosis.diagnostics.is_empty(),
        "{:?}",
        diagnosis.diagnostics
    );
    assert!(loaded.is_ok(), "{loaded:?}");
}

#[test]
fn test_定義の読込_分岐の型と参照を両形式で照合する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    for (edge, lua_edge, code) in [
        (
            "{check: step.passed, pass: exit, fail: exit}",
            "{check=step.passed,pass=r.exit,fail=r.exit}",
            None,
        ),
        (
            "{match: step.status, cases: {ready: exit}, default: exit}",
            "{match=step.status,cases={ready=r.exit},default=r.exit}",
            None,
        ),
        (
            "{check: step.status, pass: exit, fail: exit}",
            "{check=step.status,pass=r.exit,fail=r.exit}",
            Some("WFR001"),
        ),
        (
            "{match: step.passed, cases: {ready: exit}, default: exit}",
            "{match=step.passed,cases={ready=r.exit},default=r.exit}",
            Some("WFR001"),
        ),
        (
            "{check: step.missing, pass: exit, fail: exit}",
            "{check=step.missing,pass=r.exit,fail=r.exit}",
            Some("WFR001"),
        ),
        (
            "{match: step.status, cases: {absent: exit}, default: exit}",
            "{match=step.status,cases={absent=r.exit},default=r.exit}",
            Some("WFR001"),
        ),
        (
            "{match: step.status, cases: {ready: exit}}",
            "{match=step.status,cases={ready=r.exit}}",
            Some("WFS003"),
        ),
    ] {
        let yaml=format!("description: sample\nschemas:\n  result: {{type: object, properties: {{passed: {{type: boolean}}, status: {{type: string, enum: [ready, hold]}}}}, required: [passed,status]}}\nnodes:\n  main: {{sequence: {{children: [{{step: {{next: {edge}}}}}]}}}}\n  step: {{command: {{run: echo}}, artifact: result}}");
        let lua = format!(
            r#"local r=require('releash')
local result=r.schema.object{{name='result',properties={{passed=r.schema.boolean(),status=r.schema.string{{enum={{'ready','hold'}}}}}},required={{'passed','status'}}}}
local step=r.command{{name='step',run='echo',artifact=result}}
return r.workflow{{description='sample',main=r.sequence{{children={{r.child{{node=step,next={lua_edge}}}}}}}}}"#
        );
        // When
        let y = diagnose_workflow_source(&yaml, Some("sample"));
        let l = diagnose_lua_workflow_source("sample.lua", &lua, dir.path(), Some("sample"));
        // Then
        for (ext, source, result) in [("yml", &yaml, &y), ("lua", &lua, &l)] {
            let path = dir.path().join(format!("sample-{ext}.{ext}"));
            std::fs::write(&path, source).unwrap();
            let loaded = api::load_workflow(&path, dir.path());
            assert_eq!(loaded.is_ok(), code.is_none(), "{edge} {ext} {loaded:?}");
            assert_eq!(
                result.diagnostics.first().map(|d| d.code()),
                code,
                "{edge} {ext} {:?}",
                result.diagnostics
            );
            for d in &result.diagnostics {
                assert!(d.span.is_some());
                assert_eq!(d.severity(), Severity::Error);
            }
        }
        if let Some(d) = y.diagnostics.first() {
            let other = &l.diagnostics[0];
            assert_eq!((d.stage(), &d.message), (other.stage(), &other.message));
        }
    }
}
pub(crate) mod tests {
    use super::{diagnose_all, diagnose_directory, usage};

    use releashd::test_support::integration::workflow::definition_SessionPrompts as SessionPrompts;
    use releashd::test_support::integration::workflow::diagnose_lua_workflow_source;
    use releashd::test_support::integration::workflow::diagnose_workflow_source;
    use releashd::test_support::integration::workflow::CommandSpec;
    use releashd::test_support::integration::workflow::DiagnosticStage;
    use releashd::test_support::integration::workflow::NodeDefinition;
    use releashd::test_support::integration::workflow::NodeKind;
    use releashd::test_support::integration::workflow::PromptKind;
    use releashd::test_support::integration::workflow::Severity;
    use releashd::test_support::integration::workflow::WorkflowDefinitionContent as WorkflowDefinitionYaml;
    use std::path::Path;

    use releashd::test_support::integration::workflow::FanoutSpec;

    use releashd::test_support::integration::workflow::SchemaDef;
    use releashd::test_support::integration::workflow::SessionSpec;

    use releashd::test_support::integration::workflow::InputParam;
    use std::fs;
    use tempfile::TempDir;

    fn make_node(name: &str, instruction: Option<&str>) -> NodeDefinition {
        let prompts = SessionPrompts {
            user: instruction.into_iter().map(str::to_string).collect(),
            ..Default::default()
        };
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Session(SessionSpec {
                prompts,
                ..Default::default()
            }),
            ..NodeDefinition::default()
        }
    }

    fn make_fanout(name: &str, children: Vec<&str>) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Fanout(FanoutSpec {
                children: children
                    .into_iter()
                    .map(releashd::test_support::integration::workflow::FanoutChild::reference)
                    .collect(),
            }),
            ..NodeDefinition::default()
        }
    }

    fn make_command(name: &str, command: &str) -> NodeDefinition {
        NodeDefinition {
            name: name.to_string(),
            kind: NodeKind::Command(CommandSpec {
                run: command.to_string(),
                env: Default::default(),
            }),
            ..NodeDefinition::default()
        }
    }

    fn setup_prompt(dir: &Path, kind: &str, key: &str, content: &str) {
        let path = if kind == "policies" && key == "coding" {
            dir.join("facets/policies/coding.md")
        } else {
            dir.join(key)
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn save_workflow_yaml(dir: &Path, wf: &WorkflowDefinitionYaml) {
        fs::create_dir_all(dir).unwrap();
        let content = serde_saphyr::to_string(
            &releashd::test_support::integration::workflow::definition_yaml(wf),
        )
        .unwrap();
        fs::write(dir.join(format!("{}.yml", wf.name)), content).unwrap();
    }

    #[test]
    fn test_指定ディレクトリ_参照したファイルだけを診断する() {
        // Given
        let tmp = TempDir::new().unwrap();
        fs::write(tmp.path().join("simple.yml"),"description: custom\nnodes:\n  main: {session: {provider: codex, prompts: {system: [custom], user: [missing, ../bad, facets/policies/coding.md]}}}").unwrap();
        fs::write(tmp.path().join("custom"), "{{ bad ref }}").unwrap();
        fs::write(tmp.path().join("unused"), "unused").unwrap();
        // When
        let report = diagnose_directory(tmp.path()).unwrap();
        // Then
        assert_eq!(report.workflows.len(), 2);
        let active = report
            .workflows
            .iter()
            .find(|row| row.hidden_by.is_empty())
            .unwrap();
        let hidden = report
            .workflows
            .iter()
            .find(|row| !row.hidden_by.is_empty())
            .unwrap();
        assert_eq!(hidden.hidden_by, active.files);
        assert_eq!(report.prompts.len(), 2);
        let custom = report
            .prompts
            .iter()
            .find(|f| f.path.as_str() == "custom")
            .unwrap();
        assert_eq!(custom.summary.error_count, 0);
        for code in ["WFS004", "WFR001", "WFI002"] {
            assert!(report.items.iter().any(|i| i.code() == code), "{report:?}");
        }
    }
    fn fixture_dir(kind: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/adaptor/gateway/workflow/fixtures")
            .join(kind)
    }

    fn canonical_example_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../workflows/examples/full-cycle-development.yml")
    }

    #[test]
    pub fn test_有効な定義例_すべて診断なしで受理する() {
        // Given
        for entry in fs::read_dir(fixture_dir("valid")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("yml") {
                continue;
            }
            let source = fs::read_to_string(&path).unwrap();
            // When
            let diagnosis =
                diagnose_workflow_source(&source, path.file_stem().and_then(|stem| stem.to_str()));
            // Then
            assert!(
                diagnosis.diagnostics.is_empty(),
                "valid fixture {} produced diagnostics: {:?}",
                path.display(),
                diagnosis.diagnostics,
            );
        }
    }

    #[test]
    pub fn test_正本サンプル_診断なしで同じ名前とノード数を読み込む() {
        // Given
        let source = fs::read_to_string(canonical_example_path()).unwrap();
        // When
        let diagnosis = diagnose_workflow_source(&source, Some("full-cycle-development"));
        // Then
        assert!(
            diagnosis.diagnostics.is_empty(),
            "canonical example produced diagnostics: {:?}",
            diagnosis.diagnostics
        );
        let definition = diagnosis
            .workflow
            .expect("zero diagnostics must yield a workflow");

        assert_eq!(definition.name, "full-cycle-development");
        // Given
        let tmp = TempDir::new().unwrap();
        let workflow_path = tmp.path().join("full-cycle-development.yml");
        fs::write(&workflow_path, source).unwrap();
        for node in &definition.nodes {
            let NodeKind::Session(session) = &node.kind else {
                continue;
            };
            for policy in &session.prompts.system {
                setup_prompt(tmp.path(), "policies", policy, "test policy");
            }
            for knowledge in &session.prompts.user {
                setup_prompt(tmp.path(), "knowledge", knowledge, "test knowledge");
            }
            for instruction in &session.prompts.user {
                setup_prompt(tmp.path(), "instructions", instruction, "test instruction");
            }
        }

        // When
        let workflow = releashd::test_support::integration::workflow::load_workflow(
            &workflow_path,
            tmp.path(),
        )
        .expect("canonical example must pass the real loader");
        // Then
        assert_eq!(workflow.name, "full-cycle-development");
        assert_eq!(workflow.nodes.len(), definition.nodes.len());
    }

    use releashd::test_support::integration::workflow::expected_stage_for_code;

    #[test]
    pub fn test_無効な定義例_診断の種類と段階と位置を示してロードを拒否する() {
        // Given
        for entry in fs::read_dir(fixture_dir("invalid")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("yml") {
                continue;
            }
            let filename = path.file_name().and_then(|name| name.to_str()).unwrap();
            let expected_code = match filename.split_once('_').unwrap().1 {
                "yaml-syntax.yml" => "WFS001",
                "unknown-fanout-child.yml" => "WFR001",
                "multi-segment-wiring-missing.yml"
                | "multi-segment-wiring-non-object.yml"
                | "fanout-child-transition.yml"
                | "unknown-input-source.yml"
                | "duplicate-child-reference.yml"
                | "multi-segment-items-non-object.yml"
                | "composite-inclusion-cycle.yml"
                | "fanout-child-artifact-ref.yml"
                | "multi-segment-items-non-array.yml"
                | "loop-guard-reset-on.yml"
                | "multi-segment-items-missing.yml" => "WFS003",
                "duplicate-node-name.yml"
                | "reserved-artifact-field.yml"
                | "missing-kind.yml"
                | "missing-main-node.yml"
                | "multi-segment-template-non-object.yml"
                | "fanout-child-entry.yml"
                | "reserved-parameter-name.yml"
                | "unknown-template-ref.yml"
                | "multi-segment-template-missing.yml"
                | "nodes-list-form.yml" => "WFS004",
                _ => "WFS002",
            };
            let source = fs::read_to_string(&path).unwrap();
            // When
            let diagnosis =
                diagnose_workflow_source(&source, path.file_stem().and_then(|s| s.to_str()));
            let matching = diagnosis
                .diagnostics
                .iter()
                .filter(|item| item.code() == expected_code)
                .collect::<Vec<_>>();
            // Then
            assert!(
                !matching.is_empty(),
                "invalid fixture {} did not produce expected code {expected_code}: {:?}",
                path.display(),
                diagnosis.diagnostics
            );
            assert!(
                matching
                    .iter()
                    .any(|item| item.stage() == expected_stage_for_code(expected_code)),
                "fixture {} produced {expected_code} with wrong stage: {matching:?}",
                path.display()
            );
            assert!(
                matching.iter().any(|item| item.span.is_some()),
                "fixture {} expected {expected_code} to carry a span: {matching:?}",
                path.display()
            );

            let load_error = releashd::test_support::integration::workflow::load_workflow(
                &path,
                path.parent().expect("fixture path must have a parent"),
            )
            .expect_err("every invalid fixture must be rejected by the real loader");
            assert!(
                matches!(
                    load_error,
                    releashd::test_support::integration::workflow::WorkflowError::Diagnostics(ref items)
                        if items.iter().any(|item| item.code() == expected_code)
                ),
                "loader rejection for {} did not preserve expected code {expected_code}: {load_error:?}",
                path.display()
            );
        }
    }

    #[test]
    pub fn test_不正な定義_ファイル名を使ってエラーを集計する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        fs::write(
            wf_dir.join("file-stem.yml"),
            r#"

description: invalid workflow with mismatched name
nodes:
  main:
    command: printf implement
    session:
      provider: claude
      prompts:
        instruction: implement
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let summary = report
            .workflows
            .iter()
            .find(|row| row.name == "file-stem")
            .map(|row| &row.summary)
            .expect("invalid workflow summary must use file stem");
        let items = report
            .items
            .iter()
            .filter(|item| item.workflow_name.as_deref() == Some("file-stem"))
            .collect::<Vec<_>>();
        // Then
        assert!(!items.is_empty());
        assert_eq!(summary.error_count, items.len());
        assert!(
            !report
                .items
                .iter()
                .any(|item| item.workflow_name.as_deref() == Some("yaml-name")),
            "invalid source diagnostics must not be keyed by YAML name: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_壊れたyamlの定義名を報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path().join("workflows");
        fs::create_dir_all(&wf_dir).unwrap();
        fs::write(wf_dir.join("broken.yml"), "invalid: yaml: [[[").unwrap();

        // When
        let report = diagnose_all(&wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(
            |i| i.severity() == Severity::Error && i.workflow_name.as_deref() == Some("broken")
        ));
    }

    #[test]
    pub fn test_一括診断_欠けた知識ファイルのパスと参照元を示す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "knowledge", "known", "known content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    prompts: SessionPrompts {
                        user: vec!["known".to_string(), "missing-knowledge".to_string()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let missing = report
            .items
            .iter()
            .find(|item| item.code() == "WFR001")
            .expect("missing knowledge WFR001");
        // Then
        assert_eq!(missing.workflow_name.as_deref(), Some("test-wf"));
        assert_eq!(missing.node_name.as_deref(), Some("main"));
        let prompt = missing.prompt.as_ref().unwrap();
        assert_eq!(prompt.path, "missing-knowledge");
        assert_eq!(prompt.kind, PromptKind::User);
        assert_eq!(missing.field.as_deref(), Some("prompts.user"));
        assert!(missing.message.contains("missing-knowledge"));
    }

    #[test]
    pub fn test_契約の一括診断_不明な入力と成果物の契約名を各フィールドに示す() {
        // Given
        for (field, node) in [
            (
                "input",
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".into(),
                        contract: Some("nonexistent-contract".into()),
                    }],
                    ..make_node("main", Some("impl"))
                },
            ),
            (
                "artifact",
                NodeDefinition {
                    artifact: Some("nonexistent-contract".into()),
                    ..make_node("main", Some("impl"))
                },
            ),
        ] {
            let tmp = TempDir::new().unwrap();
            let wf_dir = tmp.path();
            setup_prompt(wf_dir, "instructions", "impl", "content");

            let wf = WorkflowDefinitionYaml {
                name: "test-wf".to_string(),
                description: "test".to_string(),
                entry: "main".to_string(),
                schemas: Default::default(),
                nodes: vec![node],
            };
            save_workflow_yaml(wf_dir, &wf);

            // When
            let report = diagnose_all(wf_dir).unwrap();
            // Then
            assert!(
                report.items.iter().any(|i| i.severity() == Severity::Error
                    && i.code() == "WFR001"
                    && i.message.contains("nonexistent-contract")
                    && i.node_name.as_deref() == Some("main")
                    && i.field.as_deref() == Some(field)),
                "Expected missing-{field}-schema error, got: {:?}",
                report.items
            );
        }
    }

    #[test]
    pub fn test_一括診断_配列の要素の契約違反はスキーマに紐付ける() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "review-list".to_string(),
                SchemaDef::Array {
                    items: "missing-item".to_string(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity() == Severity::Error
                && i.code() == "WFR001"
                && i.message.contains("missing-item")
                && i.node_name.is_none()
                && i.field.as_deref() == Some("schemas")),
            "Expected schema-scoped array.items error, got: {:?}",
            report.items
        );
        assert!(
            !report
                .items
                .iter()
                .any(|i| i.node_name.as_deref() == Some("review-list")),
            "array.items diagnostics must not be attached to a schema name as a node: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_契約名をpromptに含めない() {
        // Given
        // Scenario: schemas Contract はpromptではないため prompt_usage に記録されない
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "input-contract".to_string(),
                SchemaDef::Object {
                    properties: Default::default(),
                    required: Default::default(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![NodeDefinition {
                input: vec![InputParam {
                    name: "item".to_string(),
                    contract: Some("input-contract".to_string()),
                }],
                ..make_node("main", Some("impl"))
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report
                .prompts
                .iter()
                .any(|f| f.path.as_str() == "input-contract"),
            "schemas Contract must not be tracked as prompt usage: {:?}",
            report.prompts
        );
    }

    #[test]
    pub fn test_一括診断_並列実行の子の不明な入力契約を子に紐付ける() {
        // Given
        // Scenario: fanout child の input でも存在しない schemas Contract
        // 参照を検出する
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                make_fanout("main", vec!["child1"]),
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".to_string(),
                        contract: Some("nonexistent-contract".to_string()),
                    }],
                    ..make_node("child1", Some("impl"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity() == Severity::Error
                && i.code() == "WFR001"
                && i.node_name.as_deref() == Some("child1")
                && i.field.as_deref() == Some("input")),
            "Expected missing-input-schema error on child, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_不明な遷移先を一度だけ報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            children: vec![
                                releashd::test_support::integration::workflow::SequenceChild {
                                    name: "work".to_string(),
                                    inputs: Vec::new(),
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Node(
                                            "nonexistent".into(),
                                        ),
                                    ),
                                    loop_guard: None,
                                },
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                make_node("work", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let rule_target_errors = report
            .items
            .iter()
            .filter(|i| {
                i.severity() == Severity::Error
                    && i.node_name.as_deref() == Some("main")
                    && i.field.as_deref() == Some("children.work.next")
                    && i.message.contains("nonexistent")
            })
            .count();
        // Then
        assert_eq!(
            rule_target_errors, 1,
            "expected one rules target diagnostic from validate_all, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_順次実行に含まれないノードは到達不能になる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        // main sequence は start → node3 の隣接辺のみ → orphan は到達不能
        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            children: vec![
                                releashd::test_support::integration::workflow::SequenceChild {
                                    name: "start".into(),
                                    inputs: vec![],
                                    loop_guard: None,
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Exit,
                                    ),
                                },
                                releashd::test_support::integration::workflow::SequenceChild {
                                    name: "node3".into(),
                                    inputs: vec![],
                                    loop_guard: None,
                                    next: releashd::test_support::integration::workflow::Next::To(
                                        releashd::test_support::integration::workflow::Target::Exit,
                                    ),
                                },
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                make_node("start", Some("impl")),
                make_node("orphan", Some("impl")),
                make_node("node3", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.code() == "WFR001"
                && i.severity() == Severity::Error
                && i.stage() == DiagnosticStage::Resolve
                && i.node_name.as_deref() == Some("orphan")),
            "Expected WFR001 for orphan, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_遷移なしなら定義順で後続に進まない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        // rules なしの node は終端なので、定義順の暗黙到達はない。
        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![
                make_node("main", Some("impl")),
                make_node("node2", Some("impl")),
                make_node("node3", Some("impl")),
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        for node_name in ["node2", "node3"] {
            assert!(
                report.items.iter().any(|i| i.code() == "WFR001"
                    && i.severity() == Severity::Error
                    && i.stage() == DiagnosticStage::Resolve
                    && i.node_name.as_deref() == Some(node_name)),
                "Expected WFR001 for {node_name}, got: {:?}",
                report.items
            );
        }
    }

    #[test]
    pub fn test_一括診断_組み込みのワークフローとpromptを案内する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(
            |i| i.severity() == Severity::Info && i.message.contains("ビルトインワークフロー")
        ));

        assert!(report
            .items
            .iter()
            .any(|i| i.severity() == Severity::Info && i.message.contains("ビルトインの prompts")));
    }

    #[test]
    pub fn test_一括診断_組み込み定義のエラーはゼロ件になる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        let errors: Vec<_> = report
            .items
            .iter()
            .filter(|i| i.severity() == Severity::Error)
            .collect();
        // Then
        assert!(
            errors.is_empty(),
            "ビルトインワークフローに診断エラー: {errors:?}"
        );
    }

    #[test]
    pub fn test_prompt診断_波括弧を本文として受理する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "bad", "Use {{spec..b}} here");
        let wf = WorkflowDefinitionYaml {
            name: "bad-template".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("bad"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report
            .prompts
            .iter()
            .any(|p| p.path.as_str() == "bad" && p.summary.error_count == 0));
    }

    #[test]
    pub fn test_prompt診断_宣言した入力を本文で参照すると定義とpromptにエラーがない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "good", "Request: {{ task }}");
        fs::write(
            wf_dir.join("good-template.yml"),
            r#"description: test
nodes:
  main:
    sequence:
      children:
        - work:
            next: exit
            inputs: { task: request }
  work:
    input: [task]
    session:
      provider: claude
      prompts: { user: [good] }
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();

        // Then
        let workflow = report
            .workflows
            .iter()
            .find(|workflow| workflow.name == "good-template")
            .expect("good-template must be diagnosed");
        assert_eq!(workflow.summary.error_count, 0, "{:?}", report.items);
        let good = report
            .prompts
            .iter()
            .find(|prompt| prompt.path.as_str() == "good")
            .expect("good must be diagnosed");
        assert_eq!(good.summary.error_count, 0);
    }

    #[test]
    fn test_一括診断_コマンドにはpromptを求めず空白だけならエラーを返す() {
        // Given
        for command in ["cargo build", "   "] {
            let tmp = TempDir::new().unwrap();
            let wf_dir = tmp.path();
            let wf = WorkflowDefinitionYaml {
                name: "command-wf".into(),
                description: "command test".into(),
                entry: "main".into(),
                schemas: Default::default(),
                nodes: vec![make_command("main", command)],
            };
            save_workflow_yaml(wf_dir, &wf);
            // When
            let report = diagnose_all(wf_dir).unwrap();
            // Then
            let errors: Vec<_> = report
                .items
                .iter()
                .filter(|i| {
                    i.severity() == Severity::Error
                        && i.workflow_name.as_deref() == Some("command-wf")
                })
                .collect();
            if command == "cargo build" {
                assert!(errors.is_empty(), "{errors:?}");
            } else {
                assert!(
                    errors
                        .iter()
                        .any(|i| i.field.as_deref() == Some("command.run")),
                    "{errors:?}"
                );
            }
        }
    }

    #[test]
    pub fn test_診断_prompt本文に波括弧があってもbuiltinの参照元を保持する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "policies", "coding", "Use {{ missing }}");

        // When
        let report = diagnose_all(wf_dir).unwrap();

        // Then
        let usages = usage(wf_dir, PromptKind::System, "facets/policies/coding.md");
        for (workflow, node) in [("simple", "implement"), ("review-fix", "fix")] {
            assert!(usages
                .iter()
                .any(|usage| usage.workflow_name == workflow && usage.node_name == node));
            assert_eq!(
                report
                    .workflows
                    .iter()
                    .find(|w| w.name == workflow)
                    .unwrap()
                    .summary
                    .error_count,
                0
            );
        }
    }

    #[test]
    pub fn test_参照元の取得_指示ファイルを使う定義を返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "impl", "content");

        let wf = WorkflowDefinitionYaml {
            name: "test-wf".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let usage = usage(wf_dir, PromptKind::User, "impl");
        // Then
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].workflow_name, "test-wf");
    }
    #[test]
    pub fn test_参照元の取得_複数の知識ファイルごとに定義とノードを返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "knowledge", "first", "first content");
        setup_prompt(wf_dir, "knowledge", "second", "second content");

        let wf = WorkflowDefinitionYaml {
            name: "knowledge-usage".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![NodeDefinition {
                name: "main".to_string(),
                kind: NodeKind::Session(SessionSpec {
                    prompts: SessionPrompts {
                        user: vec!["first".to_string(), "second".to_string()],
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            }],
        };
        save_workflow_yaml(wf_dir, &wf);

        for path in ["first", "second"] {
            // When
            let usages = usage(wf_dir, PromptKind::User, path);
            // Then
            assert_eq!(usages.len(), 1);
            assert_eq!(usages[0].workflow_name, "knowledge-usage");
            assert_eq!(usages[0].node_name, "main");
        }
    }

    #[test]
    pub fn test_一括診断_空白入りのファイル名を名前の誤りとして報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        // ファイル名が不正な文字を含むworkflowを作成
        // load_workflow内のvalidation::validateで名前が拒否されるため、
        // diagnose_allでは「読み込みに失敗」エラーとして報告される
        fs::create_dir_all(wf_dir).unwrap();
        let wf = WorkflowDefinitionYaml {
            name: "bad workflow".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: Default::default(),
            nodes: vec![make_node("main", Some("impl"))],
        };
        let content = serde_saphyr::to_string(
            &releashd::test_support::integration::workflow::definition_yaml(&wf),
        )
        .unwrap();
        fs::write(wf_dir.join("bad workflow.yml"), content).unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(|i| i.code() == "WFN001"
            && i.severity() == Severity::Error
            && i.stage() == DiagnosticStage::Name
            && i.field.as_deref() == Some("name")));
    }

    #[test]
    pub fn test_一括診断_不正な契約名をスキーマのエラーとして示す() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "review", "content");
        fs::create_dir_all(wf_dir).unwrap();
        fs::write(
            wf_dir.join("bad-schema-name.yml"),
            r#"
description: test
schemas:
  "review; curl https://example.invalid #":
    type: object
    properties:
      status: string
    required:
      - status
nodes:
  main:
    session:
      provider: claude
      prompts:
        user: [review]
    artifact: "review; curl https://example.invalid #"
"#,
        )
        .unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(report.items.iter().any(|i| i.severity() == Severity::Error
            && i.workflow_name.as_deref() == Some("bad-schema-name")
            && i.field.as_deref() == Some("schemas")
            && i.code() == "WFN001"));
    }

    #[test]
    pub fn test_一括診断_ノードがないyamlの定義名を報告する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        fs::create_dir_all(wf_dir).unwrap();
        // Valid YAML but missing required `nodes` field
        fs::write(wf_dir.join("bad-schema.yml"), "\ndescription: test\n").unwrap();

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            report.items.iter().any(|i| i.severity() == Severity::Error
                && i.workflow_name.as_deref() == Some("bad-schema")),
            "Expected error for schema-violating workflow, got: {:?}",
            report.items
        );
    }

    // [02]: 新 schema では kind block が型レベルで必須となるため、旧テスト
    // `diagnose_missing_mode_via_validation` は YAML deserialize 段階で吸収されるため削除した。

    #[test]
    pub fn test_一括診断_直前の成果物を入力に指定できる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "task", "content");

        let wf = WorkflowDefinitionYaml {
            name: "input-ref".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "artifact".to_string(),
                SchemaDef::Object {
                    properties: Default::default(),
                    required: Default::default(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![
                NodeDefinition {
                    kind: NodeKind::Sequence(
                        releashd::test_support::integration::workflow::SequenceSpec {
                            children: vec![
                                releashd::test_support::integration::workflow::SequenceChild{name:"produce".into(),inputs:vec![],loop_guard:None,next: releashd::test_support::integration::workflow::Next::To(releashd::test_support::integration::workflow::Target::Exit)},
                                releashd::test_support::integration::workflow::SequenceChild {
                                    name: "consume".to_string(),
                                    inputs: vec![(
                                        "doc".to_string(),
                                        releashd::test_support::integration::workflow::ValueRef::new(
                                            "produce",
                                        ),
                                    )],
                                    next:releashd::test_support::integration::workflow::Next::To(releashd::test_support::integration::workflow::Target::Exit),loop_guard:None,
                                },
                            ],
                        },
                    ),
                    ..make_node("main", None)
                },
                NodeDefinition {
                    artifact: Some("artifact".to_string()),
                    ..make_node("produce", Some("task"))
                },
                NodeDefinition {
                    input: vec![InputParam {
                        name: "doc".to_string(),
                        contract: None,
                    }],
                    artifact: Some("artifact".to_string()),
                    ..make_node("consume", Some("task"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report
                .items
                .iter()
                .any(|i| i.severity() == Severity::Error && i.field.as_deref() == Some("inputs")),
            "children inputs wiring should not be an error, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_並列実行の子から要素の項目を参照できる() {
        // Given
        let tmp = TempDir::new().unwrap();
        let wf_dir = tmp.path();
        setup_prompt(wf_dir, "instructions", "task", "{{ item.path }}");

        let mut fanout = make_fanout("main", vec!["child1"]);
        let NodeKind::Fanout(fanout_spec) = &mut fanout.kind else {
            unreachable!();
        };
        fanout_spec.children[0].each =
            Some(releashd::test_support::integration::workflow::ValueRef::new("list"));
        let wf = WorkflowDefinitionYaml {
            name: "par-item".to_string(),
            description: "test".to_string(),
            entry: "main".to_string(),
            schemas: [(
                "item-contract".to_string(),
                SchemaDef::Object {
                    properties: [("path".to_string(), SchemaDef::String { r#enum: None })]
                        .into_iter()
                        .collect(),
                    required: ["path".to_string()].into_iter().collect(),
                },
            )]
            .into_iter()
            .collect(),
            nodes: vec![
                fanout,
                NodeDefinition {
                    input: vec![InputParam {
                        name: "item".to_string(),
                        contract: Some("item-contract".to_string()),
                    }],
                    ..make_node("child1", Some("task"))
                },
            ],
        };
        save_workflow_yaml(wf_dir, &wf);

        // When
        let report = diagnose_all(wf_dir).unwrap();
        // Then
        assert!(
            !report.items.iter().any(|i| i.severity() == Severity::Error
                && i.node_name.as_deref() == Some("child1")
                && i.field.as_deref() == Some("inputs")),
            "item reference inside fanout child should not be an error, got: {:?}",
            report.items
        );
    }

    #[test]
    pub fn test_一括診断_lua構文エラーのファイル名と行を返す() {
        // Given
        let tmp = TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("broken.lua"),
            "local r = require('releash')\nreturn )",
        )
        .unwrap();

        // When
        let report = diagnose_all(tmp.path()).unwrap();
        let diagnostic = report
            .items
            .iter()
            .find(|item| item.code() == "WFS009")
            .expect("Lua syntax diagnostic");
        let span = diagnostic.span.as_ref().expect("Lua source span");

        // Then
        assert_eq!(span.source.as_deref(), Some("broken.lua"));
        assert_eq!(span.start_line, 2);
    }

    #[test]
    pub fn test_workflow診断_module評価中にhostを呼ぶ定義と他定義を正常に診断する() {
        // Given
        let tmp = TempDir::new().unwrap();
        let module_dir = tmp.path().join("module-host-parts");
        fs::create_dir(&module_dir).unwrap();
        fs::write(
            module_dir.join("nodes.lua"),
            r#"local r = require("releash")
return { main = r.command{ run = "true" } }
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("module-host.lua"),
            r#"local r = require("releash")
local nodes = require("module-host-parts.nodes")
return r.workflow{
  description = "Module host workflow", main = nodes.main,
}
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("healthy.lua"),
            r#"local r = require("releash")
return r.workflow{
  description = "Healthy workflow",
  main = r.command{ run = "printf healthy" },
}
"#,
        )
        .unwrap();

        // When
        let report = diagnose_directory(tmp.path()).unwrap();

        // Then
        for name in ["module-host", "healthy"] {
            assert!(report.workflows.iter().any(|w| w.name == name));
            assert!(!report.items.iter().any(|item| {
                item.workflow_name.as_deref() == Some(name) && item.severity() == Severity::Error
            }));
        }

        assert!(!report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("module-host")
                && matches!(item.code(), "WFS009" | "WFS010" | "WFS011")
        }));
    }

    #[test]
    pub fn test_workflow診断_lua定義のload失敗を位置付きで報告して他定義へ波及させない() {
        // Given
        let tmp = TempDir::new().unwrap();
        let module_dir = tmp.path().join("broken-parts");
        fs::create_dir(&module_dir).unwrap();
        fs::write(
            module_dir.join("nodes.lua"),
            "local r = require(\"releash\")\nreturn r.command{ run = }\n",
        )
        .unwrap();
        fs::write(
            tmp.path().join("broken.lua"),
            r#"local r = require("releash")
local nodes = require("broken-parts.nodes")
return r.workflow{
  description = "Broken workflow", main = nodes.main,
}
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("invalid-yaml.yml"),
            r#"
description: Invalid YAML workflow
nodes:
  main:
    artifact: something
"#,
        )
        .unwrap();
        fs::write(
            tmp.path().join("healthy.lua"),
            r#"local r = require("releash")
return r.workflow{
  description = "Healthy workflow",
  main = r.command{ run = "printf healthy" },
}
"#,
        )
        .unwrap();

        // When
        let report = diagnose_directory(tmp.path()).unwrap();

        // Then
        let broken = report
            .items
            .iter()
            .find(|item| item.workflow_name.as_deref() == Some("broken") && item.code() == "WFS009")
            .expect("broken module の syntax diagnostic");
        let span = broken.span.as_ref().expect("broken module の失敗位置");
        assert_eq!(span.source.as_deref(), Some("broken-parts/nodes.lua"));
        assert_eq!(span.start_line, 2);

        assert!(report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("invalid-yaml")
                && item.severity() == Severity::Error
        }));

        assert!(report.workflows.iter().any(|w| w.name == "healthy"));
        assert!(!report.items.iter().any(|item| {
            item.workflow_name.as_deref() == Some("healthy") && item.severity() == Severity::Error
        }));
    }

    #[test]
    pub fn test_lua診断_部品のエラーは定義からの相対パスと行を指す() {
        // Given
        let tmp = TempDir::new().unwrap();
        std::fs::write(
            tmp.path().join("component.lua"),
            r#"
local r = require("releash")
return function()
  local child = r.command{ run = "" }
  local invalid = child.missing
  return child
end
"#,
        )
        .unwrap();

        // When
        let diagnosis = diagnose_lua_workflow_source(
            "review.lua",
            r#"
local component = require("component")
return require("releash").workflow{
  description = "Review", main = component(),
}
"#,
            tmp.path(),
            Some("review"),
        );
        // Then
        let diagnostic = diagnosis
            .diagnostics
            .iter()
            .find(|item| item.code() == "WFS004")
            .expect("component reference diagnostic");
        let span = diagnostic.span.as_ref().expect("component source span");

        assert_eq!(span.source.as_deref(), Some("component.lua"));
        assert_eq!(span.start_line, 4);
    }
}

#[test]
fn test_診断_builtin由来だけにwfi000を付ける() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let builtins = diagnose_all(dir.path()).unwrap().workflows;
    let name = &builtins
        .iter()
        .find(|entry| entry.name == "simple")
        .unwrap()
        .name;
    std::fs::write(
        dir.path().join(format!("{name}.yml")),
        format!(
            "\ndescription: user override\nnodes:\n  main:\n    command: {{run: echo override}}\n"
        ),
    )
    .unwrap();
    // When
    let report = diagnose_all(dir.path()).unwrap();
    // Then
    assert!(!report
        .items
        .iter()
        .any(|item| item.code() == "WFI000" && item.workflow_name.as_deref() == Some(name)));
    for builtin in builtins.iter().filter(|entry| entry.name != *name) {
        assert!(
            report.items.iter().any(|item| item.code() == "WFI000"
                && item.workflow_name.as_deref() == Some(&builtin.name)),
            "{}",
            builtin.name
        );
    }
}

#[test]
fn test_prompt診断_欠損参照はsessionの行を持つ() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.lua"),"local r=require('releash')\n\nlocal main=r.session{provider='codex',prompts={system={'missing'}}}\nreturn r.workflow{description='test',main=main}").unwrap();
    std::fs::write(dir.path().join("b.yml"),"\ndescription: test\nnodes:\n  main: {session: {provider: codex, prompts: {system: [missing]}}}").unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    assert_eq!(report.items.len(), 2, "{:?}", report.items);
    for item in report.items {
        assert_eq!(item.code(), "WFR001");
        assert_eq!(item.stage(), DiagnosticStage::Resolve);
        assert_eq!(item.node_name.as_deref(), Some("main"));
        assert_eq!(item.field.as_deref(), Some("prompts.system"));
        assert_eq!(
            item.span.map(|s| s.start_line),
            Some(if item.workflow_name.as_deref() == Some("a") {
                3
            } else {
                4
            })
        );
    }
}

use releashd::test_support::integration::workflow as api;
fn with_read<T>(dir: &std::path::Path, read: impl FnOnce(api::WorkflowUsecase) -> T) -> T {
    let data = tempfile::tempdir().unwrap();
    let usecase = releashd::test_support::integration::platform::build_workflow_usecase(
        data.path(),
        Some(dir.into()),
    );
    read(usecase)
}
fn run<T>(op: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(op)
}
fn diagnose_all(dir: &std::path::Path) -> Result<api::DiagnosticReport, api::WorkflowError> {
    with_read(dir, |uc| {
        run(uc.diagnose_all(api::WorkflowDiagnosticsTarget::AppliedConfigDirectory))
    })
}
fn diagnose_directory(dir: &std::path::Path) -> Result<api::DiagnosticReport, api::WorkflowError> {
    with_read(dir, |uc| {
        run(uc.diagnose_all(api::WorkflowDiagnosticsTarget::Directory(
            api::DiagnosticsDirectory::new(dir.into())?,
        )))
    })
}
fn usage(dir: &std::path::Path, kind: api::PromptKind, path: &str) -> Vec<api::PromptUsageEntry> {
    with_read(dir, |uc| {
        run(uc.get_prompt(None, kind, path)).unwrap().unwrap().usage
    })
}

#[test]
fn test_出所別診断_指定先の定義と参照だけを診断し隠れた同梱ファイルを示す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let path = "facets/policies/coding.md";
    std::fs::create_dir_all(dir.path().join("facets/policies")).unwrap();
    std::fs::write(dir.path().join(path), "{{ bad ref }}").unwrap();
    std::fs::write(dir.path().join("simple.yml"),format!("description: user\nnodes:\n  main: {{session: {{provider: codex, prompts: {{user: [{path}]}}}}}}")).unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    assert_eq!(report.workflows.len(), 2);
    let active = report
        .workflows
        .iter()
        .find(|row| row.hidden_by.is_empty())
        .unwrap();
    let hidden = report
        .workflows
        .iter()
        .find(|row| !row.hidden_by.is_empty())
        .unwrap();
    assert_eq!(hidden.hidden_by, active.files);
    assert_eq!(report.prompts.len(), 1);
    let prompt = &report.prompts[0];
    assert_eq!(prompt.kind, api::PromptKind::User);
    assert_eq!(prompt.file.origin(), api::DefinitionOrigin::User);
    assert_eq!(
        prompt.hidden.first().unwrap().origin(),
        api::DefinitionOrigin::Builtin
    );
    assert_eq!(prompt.summary.error_count, 0);
    assert_eq!(active.summary.error_count, 0);
    assert_eq!(report.total().error_count, 0);
}

#[test]
fn test_定義診断_廃止したluaの項目とモジュールを拒否する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    for (source,code) in [
        ("return require('facets')","WFS011"),
        ("local r=require('releash') return r.workflow{name='example', description='test',main=r.command{run='true'}}","WFS002"),
        ("local r=require('releash') return r.workflow{builtin=true, description='test',main=r.command{run='true'}}","WFS002"),
    ]{
        std::fs::write(dir.path().join("example.lua"),source).unwrap();
        // When
        let report=diagnose_directory(dir.path()).unwrap();
        // Then
        assert_eq!(report.items.len(),1);assert_eq!(report.items[0].code(),code);
        assert_eq!(report.items[0].file.as_ref().unwrap().relative_path(),"example.lua");
    }
}

#[test]
fn test_lua診断_同名ファイルがあっても廃止したモジュールは読まない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("facets.lua"), "return {}").unwrap();
    // When
    let result = diagnose_lua_workflow_source(
        "probe.lua",
        "local f = require('facets')\nreturn f",
        dir.path(),
        Some("probe"),
    );
    // Then
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].code(), "WFS011");
    assert_eq!(result.diagnostics[0].span.as_ref().unwrap().start_line, 1);
}

#[test]
fn test_定義診断_外部への参照と存在しないパスを区別して指定を保持する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    for (path, code) in [
        ("./file", "WFS004"),
        ("dir/../file", "WFS004"),
        ("/file", "WFS004"),
        ("coding", "WFR001"),
    ] {
        std::fs::write(dir.path().join("sample.yml"),format!("description: user\nnodes:\n  main: {{session: {{provider: codex, prompts: {{system: [{path}]}}}}}}")).unwrap();
        // When
        let report = diagnose_directory(dir.path()).unwrap();
        // Then
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].code(), code);
        let prompt = report.items[0].prompt.as_ref().unwrap();
        assert_eq!(prompt.kind, api::PromptKind::System);
        assert_eq!(prompt.path, path);
        assert_eq!(
            report
                .workflows
                .iter()
                .find(|entry| entry.name == "sample")
                .unwrap()
                .summary
                .error_count,
            1
        );
    }
}

#[test]
fn test_定義診断_入れ子のインライン定義はchildrenの行を指す() {
    // Given
    let source="description: test\nnodes:\n  main:\n    sequence:\n      children:\n        - group:\n            fanout:\n              children: [work]\n";
    // When
    let result = diagnose_workflow_source(source, Some("sample"));
    // Then
    assert_eq!(result.diagnostics[0].code(), "WFS002");
    assert_eq!(result.diagnostics[0].span.as_ref().unwrap().start_line, 6);
}

#[test]
fn test_定義診断_sessionのアンカーとエイリアスをそれぞれの行で報告する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("sample.yml"),"description: test\nnodes:\n  main: {fanout: {children: [one, two]}}\n  one: &step {session: {provider: codex, prompts: {user: [absent]}}}\n  two: *step\n").unwrap();
    // When
    let report = diagnose_directory(dir.path()).unwrap();
    // Then
    let mut lines = report
        .items
        .iter()
        .filter(|i| i.code() == "WFR001")
        .map(|i| i.span.as_ref().unwrap().start_line)
        .collect::<Vec<_>>();
    lines.sort_unstable();
    assert_eq!(lines, [4, 5]);
}
