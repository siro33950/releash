use super::IncrementalCheckpointJournal;
use crate::infrastructure::terminal::terminal_emulator::{
    NativeTerminalCheckpoint, NativeTerminalCheckpointRecord,
};

fn base() -> NativeTerminalCheckpoint {
    NativeTerminalCheckpoint {
        replay: String::new(),
        sequence: 0,
        cols: 80,
        rows: 24,
    }
}

#[test]
fn test_増分収集_連番をdrainし失敗時は同じ順序で戻す() {
    // Given
    let mut journal = IncrementalCheckpointJournal::new(base(), false);
    journal
        .record(NativeTerminalCheckpointRecord::Output {
            sequence: 1,
            data: "first".into(),
        })
        .unwrap();
    journal
        .record(NativeTerminalCheckpointRecord::Resize {
            sequence: 1,
            cols: 100,
            rows: 30,
        })
        .unwrap();

    // When
    let flush = journal.take_pending();
    // Then
    assert_eq!(flush.base.as_ref().map(|base| base.sequence), Some(0));
    let assert_first = |records: &[NativeTerminalCheckpointRecord]| {
        assert!(matches!(records, [
            NativeTerminalCheckpointRecord::Output {sequence: 1, data},
            NativeTerminalCheckpointRecord::Resize {sequence: 1, cols:100, rows:30},
        ] if data.as_ref()=="first"));
    };
    assert_first(&flush.records);
    assert!(journal.take_pending().records.is_empty());

    // When
    journal
        .record(NativeTerminalCheckpointRecord::Output {
            sequence: 2,
            data: "second".into(),
        })
        .unwrap();
    journal.restore_failed(flush);
    let retry = journal.take_pending();
    // Then
    assert_eq!(retry.base.as_ref().map(|base| base.sequence), Some(0));
    assert_first(&retry.records[..2]);
    assert!(
        matches!(&retry.records[2..], [NativeTerminalCheckpointRecord::Output {sequence:2,data}] if data.as_ref()=="second")
    );
}

#[test]
fn test_増分収集_重複逆転欠落を拒否する() {
    // Given
    let mut journal = IncrementalCheckpointJournal::new(base(), true);
    let output = |sequence| NativeTerminalCheckpointRecord::Output {
        sequence,
        data: "x".into(),
    };
    journal.record(output(1)).unwrap();
    // When / Then
    for sequence in [1, 0, 3] {
        assert!(journal.record(output(sequence)).is_err(), "{sequence}");
    }
    journal.record(output(2)).unwrap();
    assert!(matches!(
        journal.take_pending().records.as_slice(),
        [
            NativeTerminalCheckpointRecord::Output { sequence: 1, .. },
            NativeTerminalCheckpointRecord::Output { sequence: 2, .. },
        ]
    ));
}

#[test]
fn test_増分収集_出力前の寸法変更と終了は同番号で保持する() {
    // Given
    let mut journal = IncrementalCheckpointJournal::new(base(), true);
    // When
    journal
        .record(NativeTerminalCheckpointRecord::Resize {
            sequence: 0,
            cols: 100,
            rows: 30,
        })
        .unwrap();
    journal.compacted(base());
    journal
        .record(NativeTerminalCheckpointRecord::Barrier { sequence: 0 })
        .unwrap();
    // Then
    let records = journal.take_pending().records;
    assert!(matches!(
        records.as_slice(),
        [
            NativeTerminalCheckpointRecord::Resize {
                sequence: 0,
                cols: 100,
                rows: 30
            },
            NativeTerminalCheckpointRecord::Barrier { sequence: 0 }
        ]
    ));
    assert!(journal
        .record(NativeTerminalCheckpointRecord::Resize {
            sequence: 1,
            cols: 120,
            rows: 40
        })
        .is_err());
}
