use super::ReviewBlobContentType;

#[test]
fn test_画像の判別_大文字の拡張子とsvgを受け付けバイナリと区別する() {
    // Given — 大文字の拡張子とSVGとバイナリ
    // When
    let png = ReviewBlobContentType::from_path("assets/LOGO.PNG");
    // Then
    assert!(png.is_image());

    let svg = ReviewBlobContentType::image_from_path("icons/app.svg").unwrap();
    assert!(svg.is_image());

    let binary = ReviewBlobContentType::from_path("archive.bin");
    assert!(!binary.is_image());
    assert_eq!(ReviewBlobContentType::image_from_path("archive.bin"), None);
}

#[test]
fn test_表示分類_欠損と非utf8とnulを区別する() {
    use crate::domain::code::ReviewSideBytes;
    // Given / When / Then
    for (bytes, binary) in [
        (ReviewSideBytes::Missing, false),
        (ReviewSideBytes::Present(b"text".to_vec()), false),
        (ReviewSideBytes::Present(vec![0]), true),
        (ReviewSideBytes::Present(vec![255]), true),
    ] {
        assert_eq!(super::review_bytes_are_binary(&bytes), binary);
    }
}

#[test]
fn test_表示分類_画像と属性でのbinaryをdomainが決める() {
    use super::ReviewPresentation as Presentation;
    use crate::domain::code::ReviewSideBytes;
    // Given / When / Then
    let missing = ReviewSideBytes::Missing;
    assert_eq!(
        Presentation::classify("file.png", false, &missing, &missing),
        Presentation::Image
    );
    assert_eq!(
        Presentation::classify("file.rs", true, &missing, &missing),
        Presentation::Binary
    );
    assert_eq!(
        Presentation::classify("file.rs", false, &missing, &missing),
        Presentation::Text
    );
}

#[test]
fn test_初期表示_比較元と同じならファイルを変更があれば差分を表示する() {
    // Given
    use super::{FileMode, ReviewPresentation};
    for (matches, changed, expected) in
        [(true, false, FileMode::File), (false, true, FileMode::Diff)]
    {
        // When / Then
        assert_eq!(ReviewPresentation::initial_file_mode(matches), expected);
        assert_eq!(FileMode::for_change(changed), expected);
    }
}
