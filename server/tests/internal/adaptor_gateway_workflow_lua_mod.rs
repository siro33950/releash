use releashd::test_support::integration::workflow::load_lua_workflow;
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;
    #[test]
    pub fn test_lua定義_同じ子の再利用を共通検査で拒否する() {
        // Given
        use releashd::test_support::integration::workflow::{load_workflow, WorkflowError};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("review.lua");
        std::fs::write(
            &path,
            r#"
local r = require("releash")
local child = r.command{ run = "echo" }
return r.workflow{
  description = "Review",
  main = r.sequence{ children = {
    r.child{ next=r.exit, node = child }, r.child{ next=r.exit, node = child },
  } },
}
"#,
        )
        .unwrap();
        // When
        let result = load_workflow(&path, directory.path());
        // Then
        let Err(WorkflowError::Diagnostics(errors)) = result else {
            panic!("{result:?}")
        };
        assert!(errors.iter().any(|e| e.code() == "WFN003"), "{errors:?}");
    }

    #[test]
    pub fn test_lua定義_require先の未使用の参照を読み飛ばす() {
        // Given
        let directory = TempDir::new().unwrap();
        let component = directory.path().join("component.lua");
        fs::write(
            &component,
            r#"
local r = require("releash")
return function()
  local child = r.command{ run = "echo" }
  local invalid = child.missing
  return child
end
"#,
        )
        .unwrap();

        let source = r#"
local r = require("releash")
local component = require("component")
return r.workflow{ description = "Review", main = component() }
"#;
        // When
        let loaded = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        // Then
        assert_eq!(loaded.workflow.entry_node().unwrap().name, "main");
    }

    #[test]
    pub fn test_lua定義_同じ部品の呼び出しごとに独立した子を作る() {
        // Given
        let directory = TempDir::new().unwrap();
        fs::write(
            directory.path().join("component.lua"),
            r#"
local r = require("releash")
return function(command)
  local leaf = r.command{ run = command }
  return r.sequence{
    children = { r.child{ next=r.exit, node = leaf } },
  }
end
"#,
        )
        .unwrap();
        // When
        let loaded = load_lua_workflow(
            "review.lua",
            r#"
local r = require("releash")
local component = require("component")
return r.workflow{
  description = "Review",
  main = r.fanout{ children = {
    r.child{ approval=true, node = component("one") },
    r.child{ approval=true, node = component("two") },
  } },
}
"#,
            directory.path(),
        )
        .unwrap();

        // Then
        assert_eq!(loaded.workflow.nodes.len(), 5);
        let mut names = loaded
            .workflow
            .nodes
            .iter()
            .map(|node| node.name.as_str())
            .collect::<Vec<_>>();
        names.sort_unstable();
        let mut expected = ["main", "node", "node-2", "node-3", "node-4"];
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert_eq!(
            loaded
                .workflow
                .entry_node()
                .unwrap()
                .fanout()
                .unwrap()
                .children[0]
                .approval,
            true
        );
        assert!(loaded.workflow.node_by_name("node").unwrap().is_sequence());
    }

    #[test]
    pub fn test_lua定義_範囲外のinputを共通検査で拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local outer = r.input("outer")
local leaf = r.command{ run = "echo", input = { r.input("value") } }
local inner = r.sequence{
  children = { r.child{ next=r.exit, node = leaf, inputs = { value = outer } } },
}
return r.workflow{
  description = "Review",
  main = r.sequence{
    input = { outer },
    children = { r.child{ next=r.exit, node = inner } },
  },
}
"#;
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("review.lua");
        fs::write(&path, source).unwrap();
        // When
        let result =
            releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
        // Then
        let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(errors)) =
            result
        else {
            panic!("{result:?}")
        };
        assert!(
            errors.iter().any(|e| e.code() == "WFR001"
                && e.severity() == releashd::test_support::integration::workflow::Severity::Error),
            "{errors:?}"
        );
    }

    #[test]
    pub fn test_lua配線_範囲外の型なしinputを共通検査で拒否する() {
        // Given
        let source = r#"
local r = require("releash")
local payload = r.input("payload")
local leaf = r.command{ run = "echo", input = { r.input("value") } }
return r.workflow{
  description = "Review",
  main = r.sequence{
    children = { r.child{ next=r.exit, node = leaf, inputs = { value = payload.message } } },
  },
}
"#;
        let directory = TempDir::new().unwrap();
        let path = directory.path().join("review.lua");
        fs::write(&path, source).unwrap();
        // When
        let result =
            releashd::test_support::integration::workflow::load_workflow(&path, directory.path());
        // Then
        let Err(releashd::test_support::integration::workflow::WorkflowError::Diagnostics(errors)) =
            result
        else {
            panic!("{result:?}")
        };
        assert!(
            errors.iter().any(|e| e.code() == "WFR001"
                && e.severity() == releashd::test_support::integration::workflow::Severity::Error),
            "{errors:?}"
        );
    }

    #[test]
    pub fn test_lua定義_補完ファイルがなくても古くても同じ定義を読み込む() {
        // Given
        let directory = TempDir::new().unwrap();
        let source = r#"
local r = require("releash")

return r.workflow{
  description = "Review",
  main = r.session{
    provider = 'claude',
    prompts = { user = {'live'} },
  },
}
"#;

        let without_stubs = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        fs::create_dir_all(directory.path().join(".releash")).unwrap();
        fs::write(
            directory.path().join(".releash/releash.lua"),
            "error('stale runtime stub must not run')",
        )
        .unwrap();
        fs::write(
            directory.path().join(".releash/prompts.lua"),
            "return { instruction = {} }",
        )
        .unwrap();

        // When
        let with_stale_stubs = load_lua_workflow("review.lua", source, directory.path()).unwrap();

        // Then
        assert_eq!(with_stale_stubs.workflow, without_stubs.workflow);
    }

    #[test]
    pub fn test_lua定義_同じファイル群を繰り返し読むと同じ定義になる() {
        // Given
        let directory = TempDir::new().unwrap();
        fs::write(
            directory.path().join("component.lua"),
            r#"
local r = require("releash")
return function(label)
  return r.command{ run = "echo " .. label }
end
"#,
        )
        .unwrap();
        let source = r#"
local r = require("releash")
local component = require("component")
return r.workflow{
  description = "Review",
  main = r.fanout{ children = {
    r.child{ node = component("one") },
    r.child{ node = component("two") },
  } },
}
"#;

        // When
        let first = load_lua_workflow("review.lua", source, directory.path()).unwrap();
        let second = load_lua_workflow("review.lua", source, directory.path()).unwrap();

        // Then
        assert_eq!(second.workflow, first.workflow);
    }
}
#[test]
pub fn test_builtin変換_luaから生成したyamlが同梱した定義と一致する() {
    // Given
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../workflows/lua");
    let root = dir.parent().unwrap();
    for name in ["development", "simple", "bugfix", "review", "review-fix"] {
        let file = format!("{name}.lua");
        let source = std::fs::read_to_string(dir.join(&file)).unwrap();
        let yaml = std::fs::read_to_string(root.join(format!("{name}.yml"))).unwrap();
        // When
        let loaded = load_lua_workflow(&file, &source, &dir).unwrap();
        // Then
        assert_eq!(loaded.yaml, yaml, "{name}");
        assert_eq!(loaded.workflow.name, name);
    }
}

#[test]
pub fn test_lua定義_128キビバイトを超える定義を読み込んで一覧に表示する() {
    // Given
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("example.lua");
    let source = format!(
        r#"local r = require('releash')
return r.workflow{{ description = 'large definition', main = r.sequence{{
  children = {{ r.child{{ node = r.command{{ name = 'check', run = 'true' }},next=r.exit }} }},
}} }}
--{}
"#,
        " ".repeat(128 * 1024)
    );
    std::fs::write(&path, &source).unwrap();

    // When
    let loaded =
        releashd::test_support::integration::workflow::load_workflow(&path, tmp.path()).unwrap();
    let data = tempfile::tempdir().unwrap();
    let read = releashd::test_support::integration::platform::build_workflow_usecase(
        data.path(),
        Some(tmp.path().into()),
    );
    let summaries = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(read.list_workflow_summaries(None))
        .unwrap();
    // Then
    assert!(source.len() > 128 * 1024);
    assert_eq!(loaded.name, "example");
    let custom: Vec<_> = summaries
        .iter()
        .filter_map(|(w, _)| w.content().ok())
        .filter(|c| c.name == "example")
        .collect();
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].name, "example");
    assert_eq!(custom[0].description, "large definition");
}

#[test]
fn test_lua評価_部品を使わない定義は探索先が存在しなくても読める() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let source="local r=require('releash'); return r.workflow{description='example',main=r.command{run='true'}}";
    // When
    let loaded = load_lua_workflow("flow.lua", source, &dir.path().join("missing")).unwrap();
    // Then
    assert_eq!(loaded.workflow.description, "example");
}
