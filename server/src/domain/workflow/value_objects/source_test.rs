use super::*;
#[test]
fn test_出所_直下の利用者ファイルだけを編集できる() {
    // Given
    let [user, builtin] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories();
    // When / Then
    for name in ["", ".", "..", "sub/a", "a/"] {
        assert!(user.child(name).is_none());
    }
    assert_eq!(
        user.child("review.yml").unwrap().editor_paths(),
        Some(["/user".into(), "/user/review.yml".into()])
    );
    assert!(builtin
        .child("review.yml")
        .unwrap()
        .editor_paths()
        .is_none());
}
