use super::*;
use std::sync::Arc;

#[test]
fn test_要対応判定_六種類の失敗の意味だけから決まる() {
    for (kind, expected) in [
        (Failure::Business(BusinessFailure::VersionConflict), false),
        (Failure::Business(BusinessFailure::Other), true),
        (Failure::Technical(TechnicalFailureNature::Transient), false),
        (Failure::Technical(TechnicalFailureNature::TimedOut), true),
        (Failure::Technical(TechnicalFailureNature::Cancelled), false),
        (Failure::Technical(TechnicalFailureNature::Other), true),
    ] {
        assert_eq!(requires_attention(kind), expected);
    }
}

#[test]
fn test_やり直しの判断_版の競合は読み直し一時的な失敗は続行で他はやり直さない() {
    assert_eq!(
        next_attempt(Failure::Business(BusinessFailure::VersionConflict)),
        Some(AttemptProgress::Reload)
    );
    assert_eq!(
        next_attempt(Failure::Technical(TechnicalFailureNature::Transient)),
        Some(AttemptProgress::Continue)
    );
    for kind in [
        Failure::Business(BusinessFailure::Other),
        Failure::Technical(TechnicalFailureNature::TimedOut),
        Failure::Technical(TechnicalFailureNature::Cancelled),
        Failure::Technical(TechnicalFailureNature::Other),
    ] {
        assert_eq!(next_attempt(kind), None);
    }
}

#[test]
fn test_記録する失敗_作業の失敗は文面をそのまま他はdebug表記を使う() {
    let failure = WorkFailure {
        kind: Failure::Business(BusinessFailure::Other),
        message: "plain".into(),
    };
    assert_eq!(failure.work_failure(), failure);
    let error = crate::domain::workflow::WorkflowError::Conflict("stale".into());
    let recorded = error.work_failure();
    assert_eq!(
        recorded.kind,
        Failure::Business(BusinessFailure::VersionConflict)
    );
    assert_eq!(recorded.message, format!("{error:?}"));
}

#[test]
fn test_失敗記録_usecaseが要対応を判定してrepositoryへ渡す() {
    // Given
    let store = Arc::new(RecordingFailures::default());
    let recording = FailureRecordingUsecase::new(store.clone(), None);
    let key = FailureKey::new("workflow_start", "tree");
    // When
    recording.observed(
        &key,
        WorkFailure {
            kind: Failure::Business(BusinessFailure::Other),
            message: "repair".into(),
        },
    );
    // Then
    assert!(store.records("tree")[0].requires_attention);
    // When
    recording.observed(
        &key,
        WorkFailure {
            kind: Failure::Technical(TechnicalFailureNature::Transient),
            message: "busy".into(),
        },
    );
    // Then
    assert!(!store.records("tree").last().unwrap().requires_attention);
}

fn presenter() -> (
    FailureRecordingUsecase,
    Arc<RecordingFailures>,
    tokio::sync::broadcast::Receiver<crate::usecase::state_subscription::StateChangeSource>,
) {
    let output = crate::test_support::state_subscription::test_subscriptions();
    let changes = crate::test_support::state_subscription::changes(&output);
    let store = Arc::new(RecordingFailures::default());
    (
        FailureRecordingUsecase::new(store.clone(), Some(output)),
        store,
        changes,
    )
}

#[tokio::test]
async fn test_要対応の通知_設定と解除で同じ購読対象に通知する() {
    // Given
    let (presenter, store, mut changes) = presenter();
    let key = FailureKey::new("workflow_recovery", "tree");
    // When
    presenter.observed(
        &key,
        WorkFailure {
            kind: Failure::Business(BusinessFailure::Other),
            message: "repair".into(),
        },
    );
    presenter.observed(
        &key,
        WorkFailure {
            kind: Failure::Business(BusinessFailure::Other),
            message: "new repair reason".into(),
        },
    );
    let records = store.records("tree");
    presenter.resolved(&key);
    let received = [
        changes.try_recv().unwrap(),
        changes.try_recv().unwrap(),
        changes.try_recv().unwrap(),
    ];
    // Then
    assert_eq!(
        received,
        [
            crate::usecase::state_subscription::StateChangeSource::WorkspaceList,
            crate::usecase::state_subscription::StateChangeSource::WorkspaceList,
            crate::usecase::state_subscription::StateChangeSource::WorkspaceList,
        ]
    );
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
    assert_eq!(records[0].record.message, "new repair reason");
}

#[tokio::test]
async fn test_要対応の通知_workflow以外の操作と要対応でない失敗は通知しない() {
    // Given
    let (presenter, _, mut changes) = presenter();
    // When
    presenter.observed(
        &FailureKey::new("repository_scan", "/repo"),
        WorkFailure {
            kind: Failure::Business(BusinessFailure::Other),
            message: "broken".into(),
        },
    );
    presenter.observed(
        &FailureKey::new("workflow_recovery", "tree"),
        WorkFailure {
            kind: Failure::Technical(TechnicalFailureNature::Transient),
            message: "busy".into(),
        },
    );
    presenter.resolved(&FailureKey::new("workflow_recovery", "tree"));
    // Then
    assert!(matches!(
        changes.try_recv(),
        Err(tokio::sync::broadcast::error::TryRecvError::Empty)
    ));
}

#[derive(Clone)]
struct Observation {
    record: WorkFailure,
    requires_attention: bool,
}
#[derive(Default)]
struct RecordingFailures(std::sync::Mutex<std::collections::HashMap<FailureKey, Observation>>);
impl RecordingFailures {
    fn records(&self, target: &str) -> Vec<Observation> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.target == target)
            .map(|(_, value)| value.clone())
            .collect()
    }
}
impl crate::domain::failure::FailureRecordRepository for RecordingFailures {
    fn record_observed(
        &self,
        key: &FailureKey,
        record: WorkFailure,
        requires_attention: bool,
    ) -> bool {
        let mut records = self.0.lock().unwrap();
        let previous = records.insert(
            key.clone(),
            Observation {
                record: record.clone(),
                requires_attention,
            },
        );
        previous
            .as_ref()
            .filter(|value| value.requires_attention)
            .map(|value| &value.record)
            != requires_attention.then_some(&record)
    }
    fn record_resolved(&self, key: &FailureKey) -> bool {
        let mut records = self.0.lock().unwrap();
        let Some(value) = records.get_mut(key) else {
            return false;
        };
        std::mem::replace(&mut value.requires_attention, false)
    }
    fn attention_messages(&self, target: &str) -> Vec<String> {
        self.records(target)
            .into_iter()
            .filter(|value| value.requires_attention)
            .map(|value| value.record.message)
            .collect()
    }
}
