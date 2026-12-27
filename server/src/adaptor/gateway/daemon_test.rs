use crate::{adaptor, domain};
use adaptor::gateway::local_event_store::store::LocalEventStoreOpenError as E;
use domain::daemon::StartupFailureKind as K;

#[test]
fn test_store起動失敗_内部情報を除いて起動失敗の分類へ変換する() {
    // Given
    for (error, expected) in [
        (E::WriterLockHeld, K::StoreInUse),
        (
            E::StorageUnavailable(domain::failure::TechnicalFailure {
                nature: domain::failure::TechnicalFailureNature::Other,
                message: "disk full".into(),
            }),
            K::StorageUnavailable(domain::failure::TechnicalFailureNature::Other),
        ),
        (
            E::StorageUnavailable(domain::failure::TechnicalFailure {
                nature: domain::failure::TechnicalFailureNature::Transient,
                message: "source".into(),
            }),
            K::StorageUnavailable(domain::failure::TechnicalFailureNature::Transient),
        ),
        (
            E::StorageUnavailable(domain::failure::TechnicalFailure {
                nature: domain::failure::TechnicalFailureNature::TimedOut,
                message: "source".into(),
            }),
            K::StorageUnavailable(domain::failure::TechnicalFailureNature::TimedOut),
        ),
        (E::UnsupportedRuntime, K::UnsupportedRuntime),
        (E::UnsupportedStoreVersion, K::UnsupportedStoreVersion),
        (E::InitializationStateInvalid, K::InitializationStateInvalid),
        (E::StoreValidationFailed, K::StoreValidationFailed),
        (E::SchemaEvolutionFailed, K::SchemaEvolutionFailed),
    ] {
        // When / Then
        assert_eq!(K::from(error), expected);
    }
}
