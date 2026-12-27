use super::*;

#[test]
fn test_表示状態のファイル整理_未保存設定と未選択状態を保持する() {
    // Given
    let state = WorkspaceState::default();
    // When / Then
    assert_eq!(
        filter_missing_files(state.clone(), |_| panic!("no file reference")),
        state
    );
    let mut state = state;
    state.tabs = Some(crate::domain::workspace_state::value_objects::WorkspaceTabsState {
        editors: vec![crate::domain::workspace_state::value_objects::workspace_tabs_state::WorkspaceTabEntry { path: "live".into(), name: "live".into() }],
    });
    assert_eq!(filter_missing_files(state.clone(), |_| true), state);
}

#[test]
fn test_表示状態のファイル整理_削除されたファイルのタブだけを除く() {
    use crate::domain::workspace_state::value_objects::workspace_tabs_state::{
        WorkspaceTabEntry, WorkspaceTabsState,
    };
    // Given
    let existing = WorkspaceTabEntry {
        path: "src/lib.rs".into(),
        name: "lib.rs".into(),
    };
    let state = WorkspaceState {
        tabs: Some(WorkspaceTabsState {
            editors: vec![
                WorkspaceTabEntry {
                    path: "src/main.rs".into(),
                    name: "main.rs".into(),
                },
                existing.clone(),
            ],
        }),
        ..Default::default()
    };
    // When
    let filtered = filter_missing_files(state, |path| path == "src/lib.rs");
    // Then
    assert_eq!(filtered.tabs.unwrap().editors, [existing]);
}
