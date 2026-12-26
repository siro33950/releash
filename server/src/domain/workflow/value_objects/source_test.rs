use super::*;
#[test]
fn test_出所_直下の利用者ファイルだけを編集できる() {
    // Given
    let [user, builtin]: [_; 2] =
        DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
            .directories()
            .try_into()
            .unwrap();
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

#[test]
fn test_層の順序_信用したときだけリポジトリを探し重複しても最優先の定義を示す() {
    use crate::domain::workflow::{
        ManagedWorktree, RepositoryLayerUse as Usage, RepositoryTrust as Trust, WorkflowCatalog,
    };
    // Given
    let base = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into());
    for (trust, usage) in [
        (Trust::Undecided, Usage::AwaitingDecision),
        (Trust::Declined, Usage::Declined),
        (Trust::Trusted, Usage::Read),
    ] {
        let worktree = ManagedWorktree::new("/wt".into(), "/repo".into(), trust);
        // When
        let origins = base.for_worktree(&worktree);
        let dirs = origins.directories();
        // Then
        assert_eq!(origins.worktree(), Some(&worktree));
        assert_eq!(
            ManagedWorktree::layer_directory_of(Path::new("/wt")),
            worktree.layer_directory()
        );
        assert_eq!(origins.repository_layer(true).unwrap().usage(), usage);
        assert_eq!(
            origins.repository_layer(false).unwrap().usage(),
            Usage::Absent
        );
        if trust != Trust::Trusted {
            assert_eq!(dirs, base.directories());
            continue;
        }
        assert_eq!(dirs.len(), 3);
        let mut files: Vec<_> = dirs.iter().map(|dir| dir.child("x.lua").unwrap()).collect();
        assert_eq!(
            files[0].editor_paths().unwrap(),
            [
                PathBuf::from("/wt/.releash"),
                PathBuf::from("/wt/.releash/x.lua")
            ]
        );
        files.push(dirs[0].child("x.yml").unwrap());
        let catalog = WorkflowCatalog::new(files);
        let winner = catalog.get("x").unwrap();
        assert_eq!(winner.origin(), DefinitionOrigin::Repository);
        assert_eq!(winner.diagnostics().len(), 2);
        for hidden in &catalog.entries()[1..] {
            assert_eq!(hidden.hidden_by(), winner.files());
        }
    }
}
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

#[test]
fn test_層の探索_通常ファイルを不在とみなすのはリポジトリだけ() {
    use crate::domain::workflow::{ManagedWorktree, RepositoryTrust};
    // Given
    let tree = ManagedWorktree::new("/wt".into(), "/repo".into(), RepositoryTrust::Trusted);
    let origins = DefinitionOrigins::new(WorkflowDirectory::new("/user".into()), "/builtin".into())
        .for_worktree(&tree);
    // When
    let absent = origins
        .directories()
        .iter()
        .map(OriginDirectory::non_directory_is_absent)
        .collect::<Vec<_>>();
    // Then
    assert_eq!(absent, [true, false, false]);
}
