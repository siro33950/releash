const CURRENT: &str = r#"{
  "runtime.version": "Lua 5.4",
  "workspace.library": [
    ".types"
  ]
}
"#;
use releashd::test_support::integration::workflow::generate_editor_support;

#[test]
fn test_lua補完_空のディレクトリに公開型と設定を生成する() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    // When
    generate_editor_support(dir.path()).unwrap();
    // Then
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".luarc.json")).unwrap(),
        CURRENT
    );
    let stub = std::fs::read_to_string(dir.path().join(".types/releash.lua")).unwrap();
    for class in [
        "ChildOptions",
        "SessionOptions",
        "CommandOptions",
        "FanoutOptions",
        "SequenceOptions",
    ] {
        for flag in ["approval", "isolated"] {
            assert_eq!(
                class_fields(&stub, class).any(|line| line == format!("---@field {flag}? boolean")),
                class == "ChildOptions",
                "{class}.{flag}"
            );
        }
    }
    for annotation in [
        "run string",
        "provider string",
        "system? string[]",
        "user? string[]",
        "each? ReleashInput",
        "next? ReleashNode|ReleashExit|ReleashCheck|ReleashMatch",
        "loop_guard? ReleashLoopGuard",
        "check ReleashArtifactField",
        "match ReleashArtifactField",
        "default ReleashNode|ReleashExit",
        "item ReleashSource",
        "exit ReleashExit",
    ] {
        assert!(
            stub.lines()
                .any(|line| line == format!("---@field {annotation}")),
            "{annotation}"
        );
    }
    for removed in [
        "ReleashWorktree",
        "ReleashCompletion",
        "ReleashPredicate",
        "ReleashProvider",
        "ReleashItems",
        "ReleashRule",
    ] {
        assert!(!stub.contains(removed));
    }
    assert_permission_types(&stub);
    let mut fields = class_fields(&stub, "WorkflowOptions").collect::<Vec<_>>();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["---@field description string", "---@field main ReleashNode"]
    );
    assert!(!dir.path().join(".releash/prompts.lua").exists());
    assert!(!dir.path().join(".releash/prompts").exists());
}

fn class_fields<'a>(stub: &'a str, class: &str) -> impl Iterator<Item = &'a str> {
    stub.split_once(&format!("---@class Releash{class}\n"))
        .unwrap()
        .1
        .lines()
        .take_while(|line| line.starts_with("---@field "))
}

fn assert_permission_types(stub: &str) {
    let permission_aliases = stub
        .lines()
        .filter(|line| line.starts_with("---@alias ReleashPermission "))
        .collect::<Vec<_>>();
    assert_eq!(
        permission_aliases,
        vec!["---@alias ReleashPermission \"manual\" | \"auto\" | \"bypass\" | \"read-only\""]
    );

    let permission_fields = stub
        .lines()
        .filter(|line| line.starts_with("---@field permission? "))
        .collect::<Vec<_>>();
    assert_eq!(
        permission_fields,
        vec!["---@field permission? ReleashPermission"]
    );
}

pub(crate) mod tests {

    use releashd::test_support::integration::workflow::generate_editor_support;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    pub fn test_lua補完_再生成しても同じ内容になり既存の設定を保つ() {
        // Given
        let directory = TempDir::new().unwrap();
        let instructions = directory.path().join("instructions");
        fs::create_dir_all(&instructions).unwrap();
        fs::write(instructions.join("custom.md"), "# Custom prompt\nBody").unwrap();
        fs::write(directory.path().join(".luarc.json"), "{\"custom\":true}").unwrap();

        // When
        generate_editor_support(directory.path()).unwrap();
        let first = fs::read_to_string(directory.path().join(".types/releash.lua")).unwrap();
        generate_editor_support(directory.path()).unwrap();
        // Then
        assert!(first.contains("---@class ReleashNode: ReleashSource"));
        assert!(first.contains("---@field sequence fun(options: ReleashSequenceOptions)"));
        assert!(first.contains("---@field workflow fun(options: ReleashWorkflowOptions)"));
        assert!(first.contains("---@field pass ReleashNode"));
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
}

#[test]
fn test_lua補完_生成した各項目の値と省略可否を実際のbuilderで確かめる() {
    // Given
    use releashd::test_support::integration::workflow::load_lua_workflow;
    let dir = tempfile::tempdir().unwrap();
    generate_editor_support(dir.path()).unwrap();
    let stub = std::fs::read_to_string(dir.path().join(".types/releash.lua")).unwrap();
    for (class, builder) in [
        ("CommandOptions", "command"),
        ("SessionOptions", "session"),
        ("FanoutOptions", "fanout"),
        ("SequenceOptions", "sequence"),
        ("ChildOptions", "child"),
        ("ChildOptions", "fanout_child"),
        ("SessionPrompts", "prompts"),
        ("WorkflowOptions", "workflow"),
        ("StringSchemaOptions", "schema.string"),
        ("ObjectSchemaOptions", "schema.object"),
        ("ArraySchemaOptions", "schema.array"),
    ] {
        let fields = class_fields(&stub, class)
            .map(|line| {
                let (field, kind) = line
                    .trim_start_matches("---@field ")
                    .split_once(' ')
                    .unwrap();
                let name = field.trim_end_matches('?');
                let value = match name {
                    "name" => "'step'",
                    "description" => "'example'",
                    "run" => "'echo'",
                    "provider" => "'codex'",
                    "permission" => "'auto'",
                    "lifetime" => "'singleton'",
                    "model" => "'model'",
                    "node" | "main" => "step",
                    "next" => "r.exit",
                    "loop_guard" => "{max_iterations=2,on_exhausted=r.exit}",
                    "each" => "input",
                    "children" if builder == "fanout" => "{r.child{node=step}}",
                    "children" => "{r.child{node=step,next=r.exit}}",
                    "input" => "{input}",
                    "inputs" => "{key=r.request}",
                    "env" => "{TEST=input}",
                    "approval" | "isolated" => "true",
                    "prompts" => "{user={'a'}}",
                    "system" | "user" | "enum" | "required" => "{'value'}",
                    "properties" => "{value=r.schema.string{}}",
                    "items" => "r.schema.string{}",
                    "artifact" => "result",
                    _ => panic!("{name}"),
                };
                (
                    name,
                    field.ends_with('?') && !(builder == "child" && name == "next"),
                    value,
                    kind,
                )
            })
            .filter(|(name, ..)| match builder {
                "child" => *name != "each",
                "fanout_child" => !matches!(*name, "next" | "loop_guard" | "lifetime"),
                _ => true,
            })
            .collect::<Vec<_>>();
        assert!(!fields.is_empty());
        let run = |args: &str| {
            let call = if builder == "fanout_child" {
                format!("r.child{{{args}}}")
            } else if builder == "prompts" {
                format!("r.session{{provider='codex',prompts={{{args}}}}}")
            } else {
                format!("r.{builder}{{{args}}}")
            };
            let main = match builder {
                "child" => "r.sequence{children={candidate}}",
                "fanout_child" => "r.fanout{children={candidate}}",
                b if b.starts_with("schema.") => "r.command{run='echo',artifact=candidate}",
                _ => "candidate",
            };
            let returned = if builder == "workflow" {
                "candidate".into()
            } else {
                format!("r.workflow{{description='sample',main={main}}}")
            };
            let source=format!("local r=require('releash')\nlocal input=r.input('data')\nlocal step=r.session{{provider='codex'}}\nlocal result=r.schema.object{{properties={{value=r.schema.string{{}}}}}}\nlocal candidate={call}\nreturn {returned}");
            load_lua_workflow("test.lua", &source, dir.path())
        };
        let args = |skip: &str| {
            fields
                .iter()
                .filter(|(name, ..)| *name != skip)
                .map(|(name, _, v, _)| format!("{name}={v}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        // When / Then
        run(&args("")).unwrap_or_else(|e| panic!("{class} {e}"));
        assert_eq!(
            run(&format!("{},unknown=true", args(""))).unwrap_err().code,
            "WFS002"
        );
        for (name, optional, _, kind) in fields.iter().copied() {
            let missing = run(&args(name));
            if optional {
                missing.unwrap_or_else(|e| panic!("{class}.{name} {e}"));
            } else {
                assert_eq!(missing.unwrap_err().code, "WFS003", "{class}.{name}");
            }
            let invalid = if kind == "boolean" { "'true'" } else { "false" };
            let bad = format!("{name}={invalid},{}", args(name));
            assert_eq!(
                run(&bad).expect_err(&format!("{class}.{name}")).code,
                "WFS004",
                "{class}.{name}"
            );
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
