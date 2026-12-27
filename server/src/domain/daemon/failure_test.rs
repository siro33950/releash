use super::StartupFailureKind;

#[test]
fn test_daemon起動失敗_すべての分類の説明に内部の詳細を含まない() {
    // Given
    let kinds = [
        StartupFailureKind::StoreInUse,
        StartupFailureKind::StorageUnavailable(
            crate::domain::failure::TechnicalFailureNature::Transient,
        ),
        StartupFailureKind::StorageUnavailable(
            crate::domain::failure::TechnicalFailureNature::TimedOut,
        ),
        StartupFailureKind::StorageUnavailable(
            crate::domain::failure::TechnicalFailureNature::Cancelled,
        ),
        StartupFailureKind::StorageUnavailable(
            crate::domain::failure::TechnicalFailureNature::Other,
        ),
        StartupFailureKind::UnsupportedRuntime,
        StartupFailureKind::UnsupportedStoreVersion,
        StartupFailureKind::InitializationStateInvalid,
        StartupFailureKind::StoreValidationFailed,
        StartupFailureKind::SchemaEvolutionFailed,
    ];
    for kind in kinds {
        // When
        let description = kind.safe_description().to_ascii_lowercase();
        // Then
        for forbidden in [
            "select ",
            "pragma ",
            "sqlite_",
            ".db",
            "/users/",
            "\\users\\",
            "session",
            "workflow",
        ] {
            assert!(
                !description.contains(forbidden),
                "{kind:?} leaked forbidden detail {forbidden:?}"
            );
        }
    }
}
