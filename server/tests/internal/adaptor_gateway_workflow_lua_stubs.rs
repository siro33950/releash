const CURRENT: &str = r#"{
  "runtime.version": "Lua 5.4",
  "workspace.library": [
    ".types"
  ]
}
"#;
use releashd::test_support::integration::workflow::generate_editor_support;

#[test]
pub fn test_worktreeのstub_生成物が型とhandleと全builderの公開契約を持つ() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    // When
    generate_editor_support(directory.path()).unwrap();
    let stub = std::fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();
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
    let stub = std::fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();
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
    let stub = std::fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();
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

    use super::CURRENT;
    use releashd::test_support::integration::workflow::generate_editor_support;
    use std::fs;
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
        let first = fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();
        generate_editor_support(directory.path()).unwrap();
        // Then
        assert!(first.contains("---@class ReleashNode: ReleashSource"));
        assert!(first.contains("---@field sequence fun(options: ReleashSequenceOptions)"));
        assert!(first.contains("---@field workflow fun(options: ReleashWorkflowOptions)"));
        assert!(first.contains("---@field on_true ReleashNode"));
        assert!(first.contains("---@field env? table<string, ReleashInput>"));
        assert!(!first.contains("---@field equals ReleashNode"));
        assert_eq!(
            fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap(),
            first
        );
        assert_eq!(
            fs::read_to_string(directory.path().join(".luarc.json")).unwrap(),
            r#"{"custom":true}"#
        );
    }
    #[test]
    pub fn test_編集支援生成_permission補完を4値unionに限定する() {
        // Given
        let directory = TempDir::new().unwrap();

        // When
        generate_editor_support(directory.path()).unwrap();
        let releash = fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();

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
    pub fn generates_luarc_only_when_absent() {
        let directory = TempDir::new().unwrap();

        generate_editor_support(directory.path()).unwrap();

        assert_eq!(
            fs::read_to_string(directory.path().join(".luarc.json")).unwrap(),
            CURRENT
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
        "r.session{provider=r.provider.codex,facets={policy='coding'},artifact=r.schema.object{required={'status'},properties={status=r.schema.string{enum={'yes'}}}}}"
    } else {
        "r.command{command='true',artifact=result}"
    };
    let finish = if builder == "workflow" {
        ""
    } else {
        "return r.workflow{description='test',main=main}"
    };
    format!(
        r#"local r=require('releash')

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
    use releashd::test_support::integration::workflow::{load_workflow, Severity, WorkflowError};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.lua");
    for path in ["work", "info", "coding"] {
        std::fs::write(dir.path().join(path), "# Example").unwrap();
    }
    // When
    generate_editor_support(dir.path()).unwrap();
    let stub = std::fs::read_to_string(dir.path().join(".types/releash.lua")).unwrap();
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
                    "string" if builder == "facets" && name_only == "instruction" => "'work'",
                    "string" if builder == "facets" => "'coding'",
                    "string[]" if builder == "facets" => "{'info'}",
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
                    "ReleashSessionFacets" => "{policy='coding'}",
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
                WorkflowError::Diagnostics(items) => items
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
                "string[]" if builder == "facets" => {
                    (&["{}", "{'work','coding'}"], &["{false}", "false"])
                }
                "string" if builder == "facets" => (&["'info'"], &["false"]),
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
fn test_lua補完_パスと配列を宣言する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    // When
    releashd::test_support::integration::workflow::generate_editor_support(dir.path()).unwrap();
    // Then
    let stub = std::fs::read_to_string(dir.path().join(".types/releash.lua")).unwrap();
    let fields = stub
        .split_once("---@class ReleashWorkflowOptions\n")
        .unwrap()
        .1
        .lines()
        .take_while(|line| line.starts_with("---@field "))
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        ["---@field description string", "---@field main ReleashNode"]
    );
    for field in [
        "policy? string",
        "instruction? string",
        "knowledge? string[]",
    ] {
        assert!(stub.contains(field));
    }
    assert!(!dir.path().join(".releash/facets.lua").exists());
    assert!(!dir.path().join(".releash/facets").exists());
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
return r.workflow{{description='test',main=node}}"#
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

#[cfg(unix)]
#[test]
fn test_補完生成_旧設定を更新し辞書のリンク先には書かない() {
    use releashd::test_support::integration::workflow::generate_editor_support;
    use std::fs;
    // Given
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let config = root.path().join(".luarc.json");
    fs::write(&config, CURRENT.replace(".types", ".releash")).unwrap();
    let types = root.path().join(".types");
    std::os::unix::fs::symlink(outside.path(), &types).unwrap();
    // When / Then
    assert!(generate_editor_support(root.path()).is_err());
    assert!(!outside.path().join("releash.lua").exists());
    fs::remove_file(types).unwrap();
    generate_editor_support(root.path()).unwrap();
    assert_eq!(fs::read_to_string(config).unwrap(), CURRENT);
}

#[test]
fn test_補完生成_現行の設定を書き直さない() {
    use releashd::test_support::integration::workflow::generate_editor_support;
    use std::fs;
    // Given
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join(".luarc.json");
    fs::write(&config, CURRENT).unwrap();
    fs::File::open(&config)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86400))
        .unwrap();
    let before = fs::metadata(&config).unwrap().modified().unwrap();
    // When
    generate_editor_support(root.path()).unwrap();
    // Then
    assert_eq!(fs::metadata(&config).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read_to_string(config).unwrap(), CURRENT);
}
