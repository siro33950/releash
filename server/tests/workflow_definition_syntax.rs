use releashd::test_support::integration::workflow::{
    diagnose_lua_workflow_source, diagnose_workflow_source,
};
use std::path::Path;

#[test]
fn test_定義の診断_builtinと開発例を読み込める() {
    // Given
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../workflows");
    for name in [
        "bugfix",
        "simple",
        "development",
        "review",
        "review-fix",
        "examples/full-cycle-development",
    ] {
        for ext in ["yml", "lua"] {
            if name.starts_with("examples/") && ext == "lua" {
                continue;
            }
            let directory = if ext == "lua" {
                root.join("lua")
            } else {
                root.clone()
            };
            let file = format!("{name}.{ext}");
            let source = std::fs::read_to_string(directory.join(&file)).unwrap();
            let hint = name.rsplit('/').next();

            // When
            let result = if ext == "lua" {
                diagnose_lua_workflow_source(&file, &source, &directory, hint)
            } else {
                diagnose_workflow_source(&source, hint)
            };

            // Then
            assert!(
                !result.has_errors() && result.workflow.is_some(),
                "{file} {:?}",
                result.diagnostics
            );
        }
    }
}
