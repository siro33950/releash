use releashd::test_support::integration::workflow::{
    UserLayerCandidates, UserLayerMigration, UserLayerMigrationService,
};
use releashd::test_support::{EnvVarGuard, TEST_ENV_LOCK};

#[test]
fn test_移行候補_環境変数の指定を優先し未指定なら新旧の保存先の有無を返す() {
    // Given
    let _lock = TEST_ENV_LOCK.lock();
    for (home_exists, legacy_exists) in [(false, false), (false, true), (true, false), (true, true)]
    {
        let root = tempfile::tempdir().unwrap();
        let _home = EnvVarGuard::set_path("HOME", root.path());
        let _config = EnvVarGuard::set_path("XDG_CONFIG_HOME", &root.path().join("config"));
        let home = root.path().join(".releash");
        let legacy = root.path().join(if cfg!(target_os = "macos") {
            "Library/Application Support/releash/workflows"
        } else {
            "config/releash/workflows"
        });
        if home_exists {
            std::fs::create_dir(&home).unwrap();
        }
        if legacy_exists {
            std::fs::create_dir_all(&legacy).unwrap();
        }
        let custom = root.path().join("custom");
        // When
        let _empty = EnvVarGuard::set_value("RELEASH_WORKFLOWS_DIR", "");
        let default = UserLayerMigration.candidates().unwrap();
        let _override = EnvVarGuard::set_path("RELEASH_WORKFLOWS_DIR", &custom);
        let specified = UserLayerMigration.candidates().unwrap();
        // Then
        assert_eq!(
            default,
            UserLayerCandidates::Unspecified {
                home,
                home_exists,
                legacy: legacy_exists.then_some(legacy),
            }
        );
        assert_eq!(specified, UserLayerCandidates::Specified(custom));
    }
}
