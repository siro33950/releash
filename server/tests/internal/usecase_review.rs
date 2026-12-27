use crate::state_subscription_reads::Fixture;
use crate::test_support_git::add_and_commit;
use releashd::test_support::integration::platform::ReviewFileViewDto;
use std::path::Path;

#[tokio::test]
async fn test_ファイルタブ_indexが非テキストでもheadと作業ツリーの差分を返す() {
    for bytes in [[0xff], [0]] {
        // Given
        let fixture = Fixture::new();
        let repo = git2::Repository::open(&fixture.path).unwrap();
        let path = Path::new("file.rs");
        let file = repo.workdir().unwrap().join(path);
        add_and_commit(&repo, "file.rs", "old\n", "old");
        std::fs::write(&file, bytes).unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(path).unwrap();
        index.write().unwrap();
        std::fs::write(&file, "new\n").unwrap();

        // When
        let view = fixture
            .reads
            .review
            .get_file_tab_view(&fixture.path, "file.rs", "head")
            .unwrap();

        // Then
        assert_eq!(view.initial_mode.as_str(), "diff");
        assert!(view.patch.contains("-old\n+new\n"));
        let ReviewFileViewDto::TextDiff(text) = view.view else {
            panic!("text diff")
        };
        assert_eq!(text.original, "old\n");
        assert_eq!(text.modified, "new\n");
    }
}
