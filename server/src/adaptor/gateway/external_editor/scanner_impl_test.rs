use super::*;

#[test]
fn test_エディタ探索_常にシステムを含めホーム指定時は利用者のアプリも探す() {
    // Given
    let system = PathBuf::from("/Applications");
    // When
    let without_home = application_dirs(None);
    let with_home = application_dirs(Some("/Users/test".into()));
    // Then
    assert_eq!(without_home, [system.clone()]);
    assert_eq!(with_home.len(), 2);
    assert!(with_home.contains(&system));
    assert!(with_home.contains(&PathBuf::from("/Users/test/Applications")));
}
