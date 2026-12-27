use releashd::test_support::integration::platform::open_paths_with;
use releashd::test_support::integration::platform::EditorError;

#[test]
pub fn test_外部編集_フォルダとファイルを一度の起動に順に渡す() {
    // Given
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("workflow folder");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("definition.yml");
    std::fs::write(&file, "definition").unwrap();
    let paths = [folder, file];
    for (editor, expected) in [
        (
            "Visual Studio Code",
            open::with_command(&paths[0], "Visual Studio Code"),
        ),
        ("", open::commands(&paths[0]).remove(0)),
    ] {
        // When
        let mut launches = 0;
        open_paths_with(&paths, editor, "定義", |command| {
            launches += 1;
            // Then
            assert_eq!(command.get_program(), expected.get_program());
            let mut args = expected.get_args().collect::<Vec<_>>();
            args.push(paths[1].as_os_str());
            assert_eq!(command.get_args().collect::<Vec<_>>(), args);
            #[cfg(target_os = "macos")]
            if !editor.is_empty() {
                assert_eq!(
                    command.get_args().collect::<Vec<_>>(),
                    [
                        "-a",
                        "Visual Studio Code",
                        "--",
                        paths[0].to_str().unwrap(),
                        paths[1].to_str().unwrap()
                    ]
                );
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(launches, 1);
    }
}

#[test]
pub fn test_外部編集_空パスや存在しないパスではエディタの指定によらず起動しない() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    let paths = [dir.path().to_path_buf(), dir.path().join("missing.yml")];
    for editor in ["", "Code"] {
        for input in [&paths[..0], &paths[..]] {
            // When
            let result = open_paths_with(input, editor, "定義", |_| panic!("起動されない"));
            // Then
            assert!(
                matches!(result, Err(EditorError::Launch(message)) if message.contains("エディタで定義を開けませんでした:"))
            );
        }
    }
}

#[test]
pub fn test_外部編集_起動失敗に対象を付けて返す() {
    // Given
    let dir = tempfile::tempdir().unwrap();
    // When
    let error = open_paths_with(&[dir.path().to_path_buf()], "Code", "定義", |_| {
        Err(std::io::Error::other("launch failed"))
    })
    .unwrap_err();
    // Then
    assert_eq!(
        error.to_string(),
        "エディタで定義を開けませんでした: launch failed"
    );
}
