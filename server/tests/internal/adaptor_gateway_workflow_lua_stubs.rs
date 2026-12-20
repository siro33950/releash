use releashd::test_support::integration::workflow::generate_editor_support;

#[test]
pub fn test_worktreeのstub_生成物が型とhandleと全builderの公開契約を持つ() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    // When
    generate_editor_support(directory.path()).unwrap();
    let stub = std::fs::read_to_string(directory.path().join(".releash/releash.lua")).unwrap();
    // Then
    assert!(stub.lines().any(|line| line == "---@class ReleashWorktree"));
    let class = |name: &str| {
        stub.split(&format!("---@class {name}\n"))
            .nth(1)
            .unwrap()
            .split("---@class ")
            .next()
            .unwrap()
    };
    for handle in ["shared", "isolated"] {
        assert!(class("ReleashWorktreeModule")
            .contains(&format!("---@field {handle} ReleashWorktree\n")));
    }
    assert!(class("ReleashModule").contains("---@field worktree ReleashWorktreeModule\n"));
    for builder in ["Command", "Session", "Fanout", "Sequence"] {
        assert!(
            class(&format!("Releash{builder}Options"))
                .contains("---@field worktree? ReleashWorktree\n"),
            "{builder}"
        );
        let result = if builder == "Session" {
            "ReleashSession"
        } else {
            "ReleashNode"
        };
        assert!(
            class("ReleashModule").contains(&format!(
                "---@field {} fun(options: Releash{builder}Options): {result}\n",
                builder.to_lowercase()
            )),
            "{builder}"
        );
    }
}

#[test]
pub fn test_lua述語stub_生成物の型とbuilderが公開apiと一致する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    // When
    generate_editor_support(directory.path()).unwrap();
    let stub = std::fs::read_to_string(directory.path().join(".releash/releash.lua")).unwrap();
    // Then
    assert!(stub.contains("---@class ReleashPredicate"));
    for class in ["ReleashNode", "ReleashArtifactField"] {
        assert!(stub.contains(&format!(
            "---@class {class}: ReleashSource\n---@field [string] ReleashArtifactField\n"
        )));
    }
    assert!(stub.contains(
        "---@class ReleashWhenOptions\n---@field on ReleashArtifactField|ReleashPredicate"
    ));
    for builder in ["all", "any"] {
        assert!(stub.contains(&format!("---@field {builder} fun(elements: (ReleashArtifactField|ReleashPredicate)[]): ReleashPredicate")));
    }
    assert!(stub.contains("---@class ReleashSwitchOptions\n---@field on ReleashArtifactField\n"));
}

#[test]
pub fn test_completionのstub_要求tableと承認handleの型を区別する() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    // When
    generate_editor_support(directory.path()).unwrap();
    let stub = std::fs::read_to_string(directory.path().join(".releash/releash.lua")).unwrap();
    // Then
    assert!(stub
        .contains("---@class ReleashCompletion\n---@field require ReleashCompletionRequirement\n"));
    assert!(stub.contains("---@field approval ReleashCompletionRequirement\n"));
    assert_eq!(
        stub.matches("---@field completion? ReleashCompletion\n")
            .count(),
        4
    );
}

pub(crate) mod tests {

    use releashd::test_support::integration::workflow::facet_document_url;
    use releashd::test_support::integration::workflow::generate_editor_support;
    use releashd::test_support::integration::workflow::FacetKind;
    use releashd::test_support::integration::workflow::LUARC;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    #[test]
    pub fn test_lua補完_再生成しても同じ内容になり既存の設定を保つ() {
        // Given
        let directory = TempDir::new().unwrap();
        let instructions = directory.path().join("instructions");
        fs::create_dir_all(&instructions).unwrap();
        fs::write(instructions.join("custom.md"), "# Custom facet\nBody").unwrap();
        fs::write(directory.path().join(".luarc.json"), "{\"custom\":true}").unwrap();

        // When
        generate_editor_support(directory.path()).unwrap();
        let first = fs::read_to_string(directory.path().join(".releash/facets.lua")).unwrap();
        let builtin_path = directory.path().join(".releash/facets/policies/coding.md");
        let first_builtin = fs::read_to_string(&builtin_path).unwrap();
        generate_editor_support(directory.path()).unwrap();

        // Then
        assert_eq!(
            fs::read_to_string(directory.path().join(".luarc.json")).unwrap(),
            "{\"custom\":true}"
        );
        assert_eq!(
            fs::read_to_string(directory.path().join(".releash/facets.lua")).unwrap(),
            first
        );
        assert_eq!(fs::read_to_string(&builtin_path).unwrap(), first_builtin);
        assert_eq!(
            first_builtin,
            releashd::test_support::integration::workflow::get_builtin_facet(
                FacetKind::Policy,
                "coding"
            )
            .unwrap()
        );
        assert!(first.contains("custom ReleashFacet Custom facet"));
        assert!(first.contains(&format!(
            "file://{}",
            instructions.join("custom.md").display()
        )));
        assert!(first.contains(&format!("file://{}", builtin_path.display())));
        let releash = fs::read_to_string(directory.path().join(".releash/releash.lua")).unwrap();
        assert!(releash.contains("---@class ReleashNode: ReleashSource"));
        assert!(releash.contains("---@field sequence fun(options: ReleashSequenceOptions)"));
        assert!(releash.contains("---@field workflow fun(options: ReleashWorkflowOptions)"));
        assert!(releash.contains("---@field on_true ReleashNode"));
        assert!(releash.contains("---@field env? table<string, ReleashInput>"));
        assert!(!releash.contains("---@field equals ReleashNode"));
    }

    #[test]
    pub fn test_lua補完_無効なfacetキーを出力しない() {
        // Given
        let dir = tempfile::tempdir().unwrap();
        let policies = dir.path().join("policies");
        fs::create_dir_all(&policies).unwrap();
        let invalid_keys = ["bad key!", "bad\nkey", "bad\\"];
        for key in invalid_keys {
            fs::write(policies.join(format!("{key}.md")), "invalid policy").unwrap();
        }
        fs::write(policies.join("valid-policy.md"), "valid policy").unwrap();

        // When
        generate_editor_support(dir.path()).unwrap();
        let stub = fs::read_to_string(dir.path().join(".releash/facets.lua")).unwrap();

        // Then
        assert!(stub.contains("---@field [\"valid-policy\"] ReleashFacet "));
        for key in invalid_keys {
            assert!(!stub.contains(key));
        }
    }

    #[test]
    pub fn test_編集支援生成_permission補完を4値unionに限定する() {
        // Given
        let directory = TempDir::new().unwrap();

        // When
        generate_editor_support(directory.path()).unwrap();
        let releash = fs::read_to_string(directory.path().join(".releash/releash.lua")).unwrap();

        // Then
        let permission_aliases = releash
            .lines()
            .filter(|line| line.starts_with("---@alias ReleashPermission "))
            .collect::<Vec<_>>();
        assert_eq!(
            permission_aliases,
            vec!["---@alias ReleashPermission \"manual\" | \"auto\" | \"bypass\" | \"read-only\""]
        );

        let permission_fields = releash
            .lines()
            .filter(|line| line.starts_with("---@field permission? "))
            .collect::<Vec<_>>();
        assert_eq!(
            permission_fields,
            vec!["---@field permission? ReleashPermission"]
        );
    }

    #[test]
    pub fn facet_links_percent_encode_paths_with_spaces() {
        let directory = TempDir::new().unwrap();
        let base = directory.path().join("Application Support");
        let instructions = base.join("instructions");
        fs::create_dir_all(&instructions).unwrap();
        fs::write(instructions.join("custom.md"), "# Custom facet\nBody").unwrap();

        generate_editor_support(&base).unwrap();

        let facets = fs::read_to_string(base.join(".releash/facets.lua")).unwrap();
        assert!(facets.contains("Application%20Support"));
        assert!(!facets.contains("Application Support"));
    }

    #[test]
    pub fn facet_document_url_absolutizes_relative_paths() {
        let url = facet_document_url(Path::new("releash/workflows/policies/coding.md")).unwrap();

        assert!(url.starts_with("file:///"), "{url}");
        assert!(
            url.ends_with("/releash/workflows/policies/coding.md"),
            "{url}"
        );
    }

    #[test]
    pub fn test_lua補完_組み込みと同名のfacetは利用者の文書にリンクする() {
        // Given
        let directory = TempDir::new().unwrap();
        let policies = directory.path().join("policies");
        fs::create_dir_all(&policies).unwrap();
        let custom_path = policies.join("coding.md");
        fs::write(&custom_path, "# Custom coding\nBody").unwrap();

        // When
        generate_editor_support(directory.path()).unwrap();

        // Then
        let facets = fs::read_to_string(directory.path().join(".releash/facets.lua")).unwrap();
        let generated_builtin = directory.path().join(".releash/facets/policies/coding.md");
        assert!(facets.contains("coding ReleashFacet Custom coding"));
        assert!(facets.contains(&format!("file://{}", custom_path.display())));
        assert!(!facets.contains(&format!("file://{}", generated_builtin.display())));
    }

    #[test]
    pub fn generated_builtin_document_is_not_a_runtime_facet_source() {
        let directory = TempDir::new().unwrap();
        generate_editor_support(directory.path()).unwrap();
        let generated_builtin = directory.path().join(".releash/facets/policies/coding.md");
        let expected = releashd::test_support::integration::workflow::get_builtin_facet(
            FacetKind::Policy,
            "coding",
        )
        .unwrap()
        .to_string();

        fs::write(&generated_builtin, "stale generated content").unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::load_facet(
                FacetKind::Policy,
                "coding",
                directory.path()
            )
            .unwrap(),
            expected
        );

        fs::remove_file(generated_builtin).unwrap();
        assert_eq!(
            releashd::test_support::integration::workflow::load_facet(
                FacetKind::Policy,
                "coding",
                directory.path()
            )
            .unwrap(),
            expected
        );
    }

    #[test]
    pub fn generates_luarc_only_when_absent() {
        let directory = TempDir::new().unwrap();

        generate_editor_support(directory.path()).unwrap();

        assert_eq!(
            fs::read_to_string(directory.path().join(".luarc.json")).unwrap(),
            LUARC
        );
    }
}

fn builder_workflow(builder: &str, args: &str) -> String {
    let call = match builder {
        "facets" => format!("r.session{{provider=r.provider.codex,facets={{{args}}}}}"),
        "completion" => format!("r.command{{command='true',completion={{{args}}}}}"),
        _ => format!("r.{builder}{{{args}}}"),
    };
    let main = match builder {
        "workflow" => "return value",
        "schema.object"|"schema.array"|"schema.string" => "local main=r.command{command='true',input={r.input('param',value)}}",
        "child" if args.contains("r.items") => "local main=r.fanout{items={1},children={value}}",
        "child" if args.contains("rules={}") => "local main=r.sequence{children={value}}",
        "child" => "local main=r.sequence{input={input},children={r.child{node=producer},value,r.child{node=done}}}",
        "when"|"switch" => "local main=r.sequence{children={r.child{node=subject,rules={value}},r.child{node=node}}}",
        "loop_guard" => "local main=r.sequence{children={r.child{node=subject,rules={value,r.next(subject)}},r.child{node=node}}}",
        "fanout" => "local main=r.sequence{children={r.child{node=producer},r.child{node=value}}}",
        _ => "local main=value",
    };
    let subject = if builder == "switch" && !args.contains("next=") {
        "r.session{provider=r.provider.codex,facets={policy=f.policy.coding},artifact=r.schema.object{required={'status'},properties={status=r.schema.string{enum={'yes'}}}}}"
    } else {
        "r.command{command='true',artifact=result}"
    };
    let finish = if builder == "workflow" {
        ""
    } else {
        "return r.workflow{name='probe',description='test',main=main}"
    };
    format!(
        r#"local r=require('releash')
local f=require('facets')
local schema=r.schema.string{{}}
local input=r.input('doc')
local result=r.schema.object{{required={{'flag','status'}},properties={{values=r.schema.array{{items=schema}},flag=r.schema.boolean(),status=r.schema.string{{enum={{'yes','1','false'}}}}}}}}
local producer=r.command{{name='producer',command='true',artifact=result}}
local node=r.command{{name='worker',command='true',input={{r.input('key')}}}}
local done=r.command{{name='done',command='true'}}
local subject={subject}
local value={call}
{main}
{finish}"#
    )
}

#[test]
pub fn test_lua補完_生成した各項目の値と省略可否を実際のbuilderで確かめる() {
    // Given
    use releashd::test_support::integration::workflow::{load_workflow, Severity, StorageError};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.lua");
    for (folder, key) in [
        ("instructions", "work"),
        ("knowledge", "info"),
        ("policies", "coding"),
    ] {
        let base = dir.path().join(folder);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join(format!("{key}.md")), "# Example").unwrap();
    }
    // When
    generate_editor_support(dir.path()).unwrap();
    let stub = std::fs::read_to_string(dir.path().join(".releash/releash.lua")).unwrap();
    // Then
    assert!(stub.contains("---@alias ReleashLiteral boolean | number | string | ReleashLiteral[] | table<string, ReleashLiteral> # numbers must be finite"));
    assert!(stub.contains("---@class ReleashInputDeclaration: ReleashInput\n"));
    assert!(stub.contains(
        "---@field input fun(name: string, contract?: ReleashSchema): ReleashInputDeclaration\n"
    ));
    assert!(
        stub.contains("---@class ReleashInput: ReleashSource\n---@field [string] ReleashInput\n")
    );
    assert!(stub.contains("---@class ReleashObjectSchema: ReleashSchema"));
    assert!(stub.contains(
        "---@field object fun(options: ReleashObjectSchemaOptions): ReleashObjectSchema"
    ));
    let all_fields = stub
        .lines()
        .filter_map(|line| {
            line.strip_prefix("---@field ")?
                .split_once(' ')
                .map(|(key, _)| key.trim_end_matches('?'))
                .filter(|key| !key.starts_with('['))
        })
        .collect::<std::collections::BTreeSet<_>>();
    for (class, builder) in [
        ("CommandOptions", "command"),
        ("SessionOptions", "session"),
        ("FanoutOptions", "fanout"),
        ("SequenceOptions", "sequence"),
        ("ChildOptions", "child"),
        ("WhenOptions", "when"),
        ("SwitchOptions", "switch"),
        ("LoopGuardOptions", "loop_guard"),
        ("ObjectSchemaOptions", "schema.object"),
        ("ArraySchemaOptions", "schema.array"),
        ("StringSchemaOptions", "schema.string"),
        ("WorkflowOptions", "workflow"),
        ("SessionFacets", "facets"),
        ("Completion", "completion"),
    ] {
        let prefix = format!("---@class Releash{class}\n");
        let fields = stub
            .split_once(&prefix)
            .unwrap()
            .1
            .lines()
            .take_while(|l| l.starts_with("---@field "))
            .map(|l| {
                let (name, kind) = l.trim_start_matches("---@field ").split_once(' ').unwrap();
                let name_only = name.trim_end_matches('?');
                let value = match kind {
                    "string" if builder == "workflow" && name_only == "name" => "'probe'",
                    "string" => "'text'",
                    "integer # 0..4294967295" => "2",
                    "ReleashSchema" if name_only == "artifact" => "result",
                    "ReleashSchema" => "schema",
                    "ReleashNode" => "node",
                    "ReleashProvider" => "r.provider.codex",
                    "ReleashPermission" => "'auto'",
                    r#""transient"|"singleton""# => "'singleton'",
                    "ReleashWorktree" => "r.worktree.shared",
                    "ReleashCompletion" => "{require=r.completion.approval}",
                    "ReleashCompletionRequirement" => "r.completion.approval",
                    "ReleashSessionFacets" => "{policy=f.policy.coding}",
                    "ReleashFacet" if name_only == "instruction" => "f.instruction.work",
                    "ReleashFacet" => "f.policy.coding",
                    "ReleashFacet[]" => "{f.knowledge.info}",
                    "ReleashChild[]" => "{r.child{node=node}}",
                    "ReleashRule[]" => "{r.next(done)}",
                    "ReleashInputDeclaration[]" => "{input}",
                    "string[]" => "{'key'}",
                    "table<string, ReleashSchema>" => "{key=schema}",
                    "table<string|integer|boolean, ReleashNode>" => "{yes=node}",
                    "table<string, ReleashInput>" => "{DOC=input}",
                    "table<string, ReleashSource>" => "{key=r.request}",
                    "ReleashArtifactField|ReleashLiteral[]" => "{1,2}",
                    "ReleashArtifactField|ReleashPredicate" => "r.all{subject.flag}",
                    "ReleashArtifactField" => "subject.status",
                    _ => panic!("{l}"),
                };
                (name_only, name.ends_with('?'), value, kind)
            })
            .collect::<Vec<_>>();
        assert!(!fields.is_empty());
        if matches!(builder, "command" | "session" | "sequence" | "fanout") {
            assert!(
                fields
                    .iter()
                    .any(|&(name, _, _, kind)| name == "input"
                        && kind == "ReleashInputDeclaration[]"),
                "{builder}.input"
            );
        }
        // Given
        let check = |args: String| {
            let source = builder_workflow(builder, &args);
            std::fs::write(&path, source).unwrap();
            load_workflow(&path, dir.path()).map_err(|error| match error {
                StorageError::Diagnostics(items) => items
                    .into_iter()
                    .find(|item| item.severity == Severity::Error)
                    .expect("load failure must report an error"),
                other => panic!("{builder}: {other:?}"),
            })
        };
        let args = |omit: &str| {
            fields
                .iter()
                .filter(|(name, ..)| {
                    *name != omit && !(builder == "command" && omit == "input" && *name == "env")
                })
                .map(|(name, _, value, _)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        // When
        let complete = check(args(""));
        // Then
        complete.unwrap_or_else(|e| panic!("{builder}: {e:?}"));
        for &(name, optional, _, kind) in &fields {
            // Given
            let rest = args(name);
            // When
            let result = check(rest.clone());
            // Then
            if builder == "session" && name == "facets" {
                assert!(optional);
                assert_eq!(result.unwrap_err().code, "WFR900");
            } else if optional {
                result.unwrap_or_else(|e| panic!("{builder}.{name}: {e:?}"));
            } else {
                assert_eq!(result.unwrap_err().code, "WFS002", "{builder}.{name}");
            }
            // Given
            let (valid, invalid): (&[&str], &[&str]) = match kind {
                "integer # 0..4294967295" => (&["1", "4294967295"], &["-1", "4294967296", "1.5"]),
                "ReleashPermission" => (&["'manual'", "'bypass'", "'read-only'"], &["'other'"]),
                "ReleashProvider" => (&["r.provider.claude"], &["node"]),
                "ReleashWorktree" => (&["r.worktree.isolated"], &["input"]),
                r#""transient"|"singleton""# => (&["'transient'"], &["'other'"]),
                "table<string|integer|boolean, ReleashNode>" => {
                    (&["{[1]=node,[false]=node}"], &["{yes=input}"])
                }
                "table<string, ReleashInput>" => {
                    (&["{DOC=input.field}"], &["{DOC=node}", "{input}"])
                }
                "table<string, ReleashSource>" => (
                    &[
                        "{key=producer}",
                        "{key=input}",
                        "{key=input.field}",
                        "{key=r.items}",
                    ],
                    &["{node}", "{key=1}"],
                ),
                "table<string, ReleashSchema>" => {
                    (&["{key=r.schema.number()}"], &["{schema}", "{key=input}"])
                }
                "ReleashArtifactField|ReleashLiteral[]" => (
                    &[
                        "producer.values",
                        "{'a',true}",
                        "{{nested={1,false,'x'}}}",
                        "{-1.5, 1.7976931348623157e308}",
                    ],
                    &[
                        "{key='v'}",
                        "{1/0}",
                        "{-1/0}",
                        "{0/0}",
                        "{{nested={1/0}}}",
                        "{node}",
                        "{{nested=node}}",
                        "input",
                        "input.field",
                        "r.input('producer').values",
                        "r.request",
                        "r.items",
                        "node",
                    ],
                ),
                "ReleashArtifactField|ReleashPredicate" => {
                    (&["subject.flag", "r.any{subject.flag}"], &["schema"])
                }
                "ReleashArtifactField" => (&["subject.status"], &["schema"]),
                "ReleashFacet" if name == "instruction" => {
                    (&[], &["f.policy.coding", "f.knowledge.info"])
                }
                "ReleashFacet" => (&[], &["f.instruction.work", "f.knowledge.info"]),
                "ReleashFacet[]" => (
                    &["{}"],
                    &[
                        "{false}",
                        "{f.instruction.work}",
                        "{f.knowledge.info,f.policy.coding}",
                    ],
                ),
                "ReleashChild[]" => (&[], &["{false}"]),
                "string[]" if name == "enum" => (&["{'one','two'}"], &["{false}"]),
                "ReleashInputDeclaration[]" => (
                    &["{}"],
                    &["{false}", "{input.field}", "{input,input.field}"],
                ),
                "ReleashRule[]" | "string[]" => (&["{}"], &["{false}"]),
                "ReleashSchema" if name == "artifact" => {
                    (&["r.schema.object{properties={}}"], &["input"])
                }
                "ReleashSchema" => (
                    &[
                        "r.schema.boolean()",
                        "r.schema.integer()",
                        "r.schema.array{items=schema}",
                        "r.schema.object{properties={}}",
                    ],
                    &["input"],
                ),
                _ => (&[], &[]),
            };
            let (rejected, code): (&[&str], &str) = match kind {
                "ReleashArtifactField" | "ReleashArtifactField|ReleashPredicate" => (
                    &["input", "input.field", "r.request", "r.items", "node"],
                    "WFS002",
                ),
                "integer # 0..4294967295" => (&["0"], "WFC005"),
                "ReleashChild[]" => (&["{}"], "WFS008"),
                "string[]" if name == "enum" => (&["{}"], "WFS002"),
                "ReleashSchema" if name == "artifact" => (
                    &[
                        "schema",
                        "r.schema.number()",
                        "r.schema.boolean()",
                        "r.schema.integer()",
                        "r.schema.array{items=schema}",
                    ],
                    "WFT004",
                ),
                _ => (&[], ""),
            };
            for value in valid {
                // Given
                let arguments = if *value == "{key=r.items}" {
                    format!("node=node,inputs={value}")
                } else {
                    format!("{name}={value},{rest}")
                };
                // When
                let result = check(arguments);
                // Then
                result.unwrap_or_else(|e| panic!("{builder}.{name}={value}: {e:?}"));
            }
            for (values, expected) in [
                (&["false"][..], "WFS002"),
                (invalid, "WFS002"),
                (rejected, code),
            ] {
                for value in values {
                    // When
                    let result = check(format!("{name}={value},{rest}"));
                    // Then
                    let error = result.unwrap_err();
                    assert_eq!(error.code, expected, "{builder}.{name}={value}: {error:?}");
                    if builder == "fanout" && name == "items" {
                        assert_eq!(error.field.as_deref(), Some("items"), "{value}");
                    }
                }
            }
        }
        for extra in all_fields
            .iter()
            .copied()
            .chain(["nosuch"])
            .filter(|extra| !fields.iter().any(|(name, ..)| name == extra))
        {
            // When
            let result = check(format!("{extra}=schema,{}", args("")));
            // Then
            let error = result.unwrap_err();
            assert_eq!(error.code, "WFS002");
            assert_eq!(
                error.message,
                if builder == "completion" {
                    "completion map only accepts the key 'require'".to_owned()
                } else {
                    format!("unknown field '{extra}'")
                },
                "{builder}.{extra}"
            );
        }
    }
}

#[test]
fn test_lua補完_各facetの型がsessionの対応する項目と一致する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let kinds = [
        ("instruction", "instructions", "ReleashInstructionFacet", ""),
        ("policy", "policies", "ReleashPolicyFacet", ""),
        ("knowledge", "knowledge", "ReleashKnowledgeFacet", "[]"),
    ];
    for (_, folder, _, _) in kinds {
        let path = dir.path().join(folder);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("example.md"), "# Example").unwrap();
    }
    // When
    generate_editor_support(dir.path()).unwrap();
    let facets = std::fs::read_to_string(dir.path().join(".releash/facets.lua")).unwrap();
    let stub = std::fs::read_to_string(dir.path().join(".releash/releash.lua")).unwrap();
    // Then
    assert!(facets.starts_with("---@meta\n\n---@class ReleashFacet\n\n"));
    for (field, _, kind, suffix) in kinds {
        assert!(stub.contains(&format!("---@field {field}? ReleashFacet{suffix}\n")));

        assert!(facets.contains(&format!("---@field {field} {kind}s\n")));
        let section = facets
            .split_once(&format!("---@class {kind}s\n"))
            .unwrap()
            .1
            .split("\n\n")
            .next()
            .unwrap();
        assert!(
            section.contains("---@field example ReleashFacet "),
            "{section}"
        );
    }
}

#[test]
fn test_lua補完_成果物の項目を要求するbuilderは戻り値を使わなくても不正な参照を拒否する() {
    // Given
    use releashd::test_support::integration::workflow::load_lua_workflow;
    let dir = tempfile::tempdir().unwrap();
    for call in [
        "r.fanout{items=VALUE,children={r.child{node=node}}}",
        "r.when{on=VALUE,on_true=node,next=node}",
        "r.switch{on=VALUE,cases={yes=node}}",
        "r.all{VALUE}",
        "r.any{VALUE}",
    ] {
        for value in [
            "node",
            "input",
            "input.field",
            "r.request",
            "r.items",
            "{node}",
            "node.flag",
        ] {
            let expression = call.replace("VALUE", value);
            let source = format!(
                r#"local r=require('releash')
local input=r.input('doc')
local node=r.command{{command='true'}}
{expression}
return r.workflow{{name='probe',description='test',main=node}}"#
            );
            // When
            let result = load_lua_workflow("probe.lua", &source, dir.path());
            // Then
            if value == "node.flag" {
                result.unwrap_or_else(|e| panic!("{expression}: {e:?}"));
            } else {
                let error = result.unwrap_err();
                assert_eq!(error.code, "WFS002", "{expression}");
                assert_eq!(error.location.unwrap().line, 4, "{expression}");
            }
        }
    }
}
