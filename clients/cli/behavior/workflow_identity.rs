use super::{run, success, RunningServer};
use serde_json::Value;

#[test]
fn test_例のworkflow定義を診断するとエラーが出ない() {
    // Given
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let _server = RunningServer(root.join("data"));
    success(run(root, &["server", "start"]));
    let directory = root.join("workflows");
    std::fs::create_dir(&directory).unwrap();
    let filename = "full-cycle-development.yml";
    let examples =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows/examples");
    std::fs::copy(examples.join(filename), directory.join(filename)).unwrap();
    for (kind, names) in [
        (
            "instructions",
            &[
                "behavior_report",
                "check_fix_policy_consistency",
                "check_implementation_task",
                "check_integration",
                "collect_inputs",
                "correct_fix_policy",
                "create_detailed_design",
                "create_fix_plan",
                "decide_fix_policy",
                "design_report",
                "fix_integration",
                "full-review-verify-and-classify",
                "implement",
                "implement_fix_task",
                "implementation_confirmation",
                "implementation_report",
                "merge_fixes",
                "merge_implementations",
                "refine_behavior",
                "refine_requirements",
                "review-acceptance",
                "review-architecture",
                "review-quality",
                "review-security",
                "review-structure",
                "review-test",
                "spec_confirmation",
                "verify_fix",
                "write_behavior",
                "write_design",
                "write_requirements",
            ][..],
        ),
        (
            "policies",
            &["coding", "planning", "reporting", "reviewing", "triage"][..],
        ),
        (
            "knowledge",
            &[
                "implement-task",
                "releash-thread-cli",
                "spec-behavior",
                "spec-design",
                "spec-requirements",
            ][..],
        ),
    ] {
        let facets = directory.join("prompts").join(kind);
        std::fs::create_dir_all(&facets).unwrap();
        for name in names {
            std::fs::write(facets.join(format!("{name}.md")), "Test facet").unwrap();
        }
    }
    // When
    let output = run(
        root,
        &[
            "workflow",
            "diagnostics",
            "--dir",
            directory.to_str().unwrap(),
            "--json",
        ],
    );
    // Then
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        super::integer(
            &report["workflows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["name"] == "full-cycle-development")
                .unwrap()["summary"]["error_count"]
        ),
        0
    );
}
