pub(crate) mod tests {

    use releashd::test_support::integration::platform::alias_name_for_profile;
    use releashd::test_support::integration::platform::ensure_alias_wrapper;
    use releashd::test_support::integration::platform::BuildProfile;
    use releashd::test_support::integration::platform::PathAlias;
    use releashd::test_support::integration::platform::PathAliases;
    use std::path::PathBuf;

    #[test]
    pub fn from_runtime_uses_build_profile_for_alias_name() {
        let aliases = PathAliases::from_runtime(PathBuf::from("/tmp/data")).unwrap();
        let releash = aliases.releash();
        assert_eq!(
            releash.name,
            alias_name_for_profile(BuildProfile::current())
        );
        assert_eq!(releash.data_dir, PathBuf::from("/tmp/data"));
    }

    #[cfg(unix)]
    #[test]
    pub fn ensure_alias_wrapper_exports_data_dir_only_when_unset() {
        let tmp = tempfile::TempDir::new().unwrap();
        let exe = tmp.path().join("releash-bin");
        std::fs::write(&exe, "").unwrap();
        let alias = PathAlias {
            name: "releash-test".to_string(),
            exe_path: exe,
            data_dir: tmp.path().join("data"),
        };
        let bin_dir = ensure_alias_wrapper(&alias).unwrap();
        let wrapper = bin_dir.join("releash-test");
        let script = std::fs::read_to_string(&wrapper).unwrap();
        // wrapper は `RELEASH_DATA_DIR` 未設定時のみ alias 内包値を export する
        // （spec 解決順序: 明示指定 > alias 内包値）。
        assert!(
            script.contains(r#"if [ -z "$RELEASH_DATA_DIR" ]; then"#),
            "wrapper must guard RELEASH_DATA_DIR export: {script}"
        );
        assert!(
            script.contains("export RELEASH_DATA_DIR="),
            "wrapper must export alias data_dir when unset: {script}"
        );
    }

    #[cfg(unix)]
    #[test]
    pub fn ensure_alias_wrapper_creates_executable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::TempDir::new().unwrap();
        let exe = tmp.path().join("releash-bin");
        std::fs::write(&exe, "").unwrap();
        let alias = PathAlias {
            name: "releash-test".to_string(),
            exe_path: exe,
            data_dir: tmp.path().join("data"),
        };
        let bin_dir = ensure_alias_wrapper(&alias).unwrap();
        let wrapper = bin_dir.join("releash-test");
        let mode = std::fs::metadata(&wrapper).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "wrapper should be executable");
    }

    #[cfg(unix)]
    #[test]
    fn test_環境別のコマンド配置_内容が同じでも失われた実行権限を復旧する() {
        use std::os::unix::fs::PermissionsExt;

        // Given
        let tmp = tempfile::tempdir().unwrap();
        let aliases = PathAliases::from_runtime(tmp.path().to_owned()).unwrap();
        let bin = aliases.ensure_wrappers().unwrap();
        let wrappers = [bin.join("releash"), bin.join(&aliases.releash().name)];
        for path in &wrappers {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }

        // When
        aliases.ensure_wrappers().unwrap();

        // Then
        for path in wrappers {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_ne!(mode & 0o100, 0);
        }
    }
}
