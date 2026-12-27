use super::LuaModuleName;

#[test]
fn test_部品名_直下と階層を解決し空要素や区切りを拒む() {
    // Given / When / Then
    for invalid in ["", ".types.releash", "a..b", "a.", "a/b", "../x", "β"] {
        assert_eq!(
            LuaModuleName::new(invalid).unwrap_err().to_string(),
            format!("invalid require module name '{invalid}'")
        );
    }
    assert_eq!(
        LuaModuleName::new("checks").unwrap().relative_path(),
        "checks.lua"
    );
    assert_eq!(
        LuaModuleName::new("lib.x-1_a").unwrap().relative_path(),
        "lib/x-1_a.lua"
    );
}
