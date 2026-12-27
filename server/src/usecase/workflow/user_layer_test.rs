use super::*;
use crate::domain::workflow::UserLayerCandidates;
use std::sync::Mutex;

#[derive(Default)]
struct Migration {
    fail: &'static str,
    calls: Mutex<Vec<&'static str>>,
}

impl Migration {
    fn record(&self, call: &'static str) -> Result<(), WorkflowError> {
        self.calls.lock().unwrap().push(call);
        if self.fail == call {
            return Err(WorkflowError::technical(call));
        }
        Ok(())
    }
}
impl UserLayerMigrationService for Migration {
    fn candidates(&self) -> Result<UserLayerCandidates, WorkflowError> {
        self.record("candidates")?;
        Ok(UserLayerCandidates::Unspecified {
            home: "/home".into(),
            home_exists: false,
            legacy: Some("/old".into()),
        })
    }
    fn apply(&self, placement: UserLayerPlacement) -> Result<UserLayerPlacement, WorkflowError> {
        assert_eq!(placement.migrate_from(), Some(std::path::Path::new("/old")));
        assert_eq!(placement.directory().path(), std::path::Path::new("/home"));
        self.record("apply")?;
        Ok(UserLayerPlacement::decide(
            UserLayerCandidates::Unspecified {
                home: "/home".into(),
                home_exists: true,
                legacy: Some("/old".into()),
            },
        ))
    }
}
impl LuaEditorSupportService for Migration {
    fn generate(&self, directory: &WorkflowDirectory) -> Result<(), WorkflowError> {
        assert_eq!(directory.path(), std::path::Path::new("/home"));
        self.record("generate")
    }
}

#[test]
fn test_利用者の層_決めた場所に移してから補完を用意し各段階の失敗を返す() {
    for fail in ["candidates", "apply", "generate", ""] {
        // Given
        let gateway = Arc::new(Migration {
            fail,
            ..Default::default()
        });
        let app = UserLayerUsecase::new(gateway.clone(), gateway.clone());
        // When
        let placement = app.place();
        // Then
        if let Ok(placed) = &placement {
            assert_eq!(placed.leftover(), Some(std::path::Path::new("/old")));
            assert_eq!(placed.migrate_from(), None);
        }
        // When
        let result = placement.and_then(|placed| app.generate_editor_support(placed.directory()));
        // Then
        let calls = ["candidates", "apply", "generate"];
        let end = calls.iter().position(|c| *c == fail).unwrap_or(2);
        assert_eq!(*gateway.calls.lock().unwrap(), calls[..=end]);
        if fail.is_empty() {
            result.unwrap();
        } else {
            assert_eq!(result, Err(WorkflowError::technical(fail)));
        }
    }
}
