use super::{diff_buffers, CodeError};
use crate::common::{
    operation_context::{sync_scope, Deadline, OperationContext},
    test_helpers::CancelAfter,
};
use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};

#[test]
fn test_差分計算_途中の取消を空や部分結果へ変換しない() {
    // Given
    use std::sync::{atomic::AtomicUsize, Arc};
    for after in [0, 2, 4, 6, 8] {
        let context = OperationContext::new(
            None,
            Arc::new(CancelAfter {
                remaining: AtomicUsize::new(after),
            }),
        );
        // When / Then
        assert!(matches!(
            sync_scope(context, || diff_buffers("a\nb\n", "c\nd\n", None)),
            Err(CodeError::Technical(TechnicalFailure {
                nature: TechnicalFailureNature::Cancelled,
                ..
            }))
        ));
    }
    let context =
        OperationContext::default().with_deadline(Deadline::new(std::time::Instant::now()));
    assert!(matches!(
        sync_scope(context, || diff_buffers("a", "b", None)),
        Err(CodeError::Technical(TechnicalFailure {
            nature: TechnicalFailureNature::TimedOut,
            ..
        }))
    ));
}

#[test]
fn test_差分計算_同一内容は空() {
    // Given — 同じ内容の二つの入力
    // When
    let hunks = diff_buffers("hello\nworld\n", "hello\nworld\n", None).unwrap();
    // Then
    assert!(hunks.is_empty());
}

#[test]
fn test_差分計算_空ファイルを含む追加と削除に符号を付ける() {
    // Given
    for (before, after, expected, starts) in [
        ("line1\nline2\n", "line1\nline2\nline3\n", "+line3", (1, 1)),
        ("line1\nline2\nline3\n", "line1\nline3\n", "-line2", (1, 1)),
        ("", "new content\n", "+new content", (0, 1)),
        ("content\n", "", "-content", (1, 0)),
    ] {
        // When
        let hunks = diff_buffers(before, after, None).unwrap();
        // Then
        assert_eq!(hunks.len(), 1);
        assert!(
            hunks[0].lines.iter().any(|line| line == expected),
            "{expected}"
        );
        assert_eq!((hunks[0].old_start, hunks[0].new_start), starts);
    }
}

#[test]
fn test_差分計算_変更行検出() {
    // Given — 変更を含む二つの入力
    // When
    let hunks = diff_buffers("line1\noriginal\nline3\n", "line1\nmodified\nline3\n", None).unwrap();
    // Then
    assert_eq!(hunks.len(), 1);
    assert!(hunks[0].lines.iter().any(|l| l == "-original"));
    assert!(hunks[0].lines.iter().any(|l| l == "+modified"));
}

#[test]
fn test_差分計算_複数hunk検出() {
    // Given
    let lines = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\nm\nn\no\np\nq\nr\ns\nt\n";
    let modified = lines.replace("b\n", "B\n").replace("r\n", "R\n");
    // When
    let hunks = diff_buffers(lines, &modified, None).unwrap();
    // Then
    assert_eq!(hunks.len(), 2);
}
