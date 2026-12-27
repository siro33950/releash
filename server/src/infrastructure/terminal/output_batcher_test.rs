use std::time::Duration;
use tokio::time::Instant;

use super::TerminalOutputBatcher;

#[tokio::test(start_paused = true)]
async fn test_連続outputを2msか16kib境界まで内容と順序を変えず結合する() {
    // Given
    let mut batcher = TerminalOutputBatcher::default();
    for parts in [["x"; 4], ["a", "b", "c", "d"]] {
        let chunks = parts.map(|part| part.repeat(4 * 1024));
        // When / Then
        for chunk in &chunks[..3] {
            assert!(batcher
                .push(Instant::now().into_std(), chunk.clone())
                .is_empty());
            tokio::time::advance(Duration::from_micros(500)).await;
        }
        assert_eq!(
            batcher.push(Instant::now().into_std(), chunks[3].clone()),
            vec![chunks.concat()]
        );
    }

    assert!(batcher
        .push(Instant::now().into_std(), "a".to_string())
        .is_empty());
    tokio::time::advance(Duration::from_micros(1999)).await;
    assert_eq!(batcher.flush_due(Instant::now().into_std()), None);
    tokio::time::advance(Duration::from_micros(1)).await;
    assert_eq!(
        batcher.flush_due(Instant::now().into_std()),
        Some("a".to_string())
    );
}

#[tokio::test(start_paused = true)]
async fn test_16kib超のoutputはcode_unit境界で分割して返す() {
    // Given
    for (head, tail) in [
        ("y".repeat(16 * 1024), "y".repeat(100)),
        ("あ".repeat(16 * 1024 - 1), "😀z".to_string()),
    ] {
        let mut batcher = TerminalOutputBatcher::default();
        // When
        let ready = batcher.push(Instant::now().into_std(), format!("{head}{tail}"));
        // Then
        assert_eq!(ready, vec![head]);
        assert_eq!(batcher.flush(), Some(tail));
    }
}

#[tokio::test(start_paused = true)]
async fn test_exit前flushで保留outputを返す() {
    // Given
    let mut batcher = TerminalOutputBatcher::default();
    assert!(batcher
        .push(Instant::now().into_std(), "before-exit".to_string())
        .is_empty());
    // When / Then
    assert_eq!(batcher.flush(), Some("before-exit".to_string()));
    assert_eq!(batcher.flush(), None);
}
