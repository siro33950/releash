use super::*;
const TEST_SCROLLBACK_ROWS: usize = 1_000;

#[test]
fn test_入力モード再生_全分割位置のsnapshot後も設定と保存スタックを復元する() {
    // Given
    let output =
        "\x1b[?2004h\x1b[>7u\x1b[?1004h\x1b[?1049h\x1b[>7u\x1b[?1007l\x1b[?1000;1002;1003;1006h";
    for split in 0..=output.len() {
        let mut emulator = NativeTerminalEmulator::new(80, 24, TEST_SCROLLBACK_ROWS);
        emulator.apply(&output[..split]);
        // When
        let mut restored =
            NativeTerminalEmulator::restore(&emulator.snapshot(1), TEST_SCROLLBACK_ROWS);
        restored.apply(&output[split..]);
        // Then
        for continuation in [
            "",
            "\x1b[<u",
            "\x1b[?1049l\x1b[<u",
            "\x1b[?1003;1006;1004;2004l\x1b[?1007h\x1b[=8;2u",
        ] {
            let mut actual =
                NativeTerminalEmulator::restore(&restored.snapshot(2), TEST_SCROLLBACK_ROWS);
            let mut expected = NativeTerminalEmulator::new(80, 24, TEST_SCROLLBACK_ROWS);
            expected.apply(output);
            actual.apply(continuation);
            expected.apply(continuation);
            let mut actual_modes = String::new();
            actual.input_modes.append_keyboard_replay(&mut actual_modes);
            actual.input_modes.append_replay(&mut actual_modes);
            let mut expected_modes = String::new();
            expected
                .input_modes
                .append_keyboard_replay(&mut expected_modes);
            expected.input_modes.append_replay(&mut expected_modes);
            assert_eq!(
                actual_modes, expected_modes,
                "split={split}, continuation={continuation:?}"
            );
        }
    }
}

#[test]
fn test_ターミナル画面再生_旧64kib生出力末尾ではなく画面意味を保持する() {
    let mut surface = NativeTerminalEmulator::new(200, 24, TEST_SCROLLBACK_ROWS);
    let output = format!("oldest-marker{}newest-marker", "x".repeat(70 * 1024));
    surface.apply(&output);
    let checkpoint = surface.snapshot(1);
    let restored = NativeTerminalEmulator::restore(&checkpoint, TEST_SCROLLBACK_ROWS);
    let text = restored.terminal.text().join("\n");

    assert!(text.contains("oldest-marker"));
    assert!(text.contains("newest-marker"));
    assert_eq!(checkpoint.sequence, 1);
}

#[test]
fn test_ターミナル画面再現_復元点生成時だけドメイン連番を受け取る() {
    // Given
    let mut emulator = NativeTerminalEmulator::new(80, 24, TEST_SCROLLBACK_ROWS);

    let (): () = emulator.apply("first");
    let (): () = emulator.apply("second");

    // When
    let checkpoint = emulator.snapshot(17);
    // Then
    assert_eq!(checkpoint.sequence, 17);
    let restored = NativeTerminalEmulator::restore(&checkpoint, TEST_SCROLLBACK_ROWS);
    assert!(restored.terminal.text().join("\n").contains("firstsecond"));
}

#[test]
fn test_ターミナル画面再現_本番1000行履歴の境界markerを厳密に保持する() {
    const ROWS: u16 = 4;
    const TOTAL_MARKERS: usize = 1_014;
    const FIRST_RETAINED_MARKER: usize = 11;
    let mut emulator = NativeTerminalEmulator::new(40, ROWS, TEST_SCROLLBACK_ROWS);
    for index in 0..TOTAL_MARKERS {
        emulator.apply(&format!("boundary-marker-{index:04}\r\n"));
    }

    let checkpoint = emulator.snapshot(1);
    let restored = NativeTerminalEmulator::restore(&checkpoint, 10_000);
    let text = restored.terminal.text().join("\n");

    assert_eq!(restored.terminal.lines().count(), 1_005);
    assert!(!text.contains(&format!("boundary-marker-{:04}", FIRST_RETAINED_MARKER - 1)));
    assert!(text.contains(&format!("boundary-marker-{FIRST_RETAINED_MARKER:04}")));
    assert!(text.contains("boundary-marker-1013"));
}

#[test]
fn test_checkpoint失敗_文脈を加えてもio種類を保持する() {
    // Given
    for kind in [
        std::io::ErrorKind::WouldBlock,
        std::io::ErrorKind::TimedOut,
        std::io::ErrorKind::PermissionDenied,
    ] {
        let original = std::io::Error::new(kind, "source failure");
        // When
        let error = checkpoint_io_error(original, "repair", std::path::Path::new("/checkpoint"));
        // Then
        assert_eq!(error.kind(), kind);
        assert_eq!(error.to_string(), "repair /checkpoint: source failure");
    }
}

mod restored_memory_tests {
    use super::*;

    #[test]
    fn test_入力モード再生_swiftterm用fixtureがサーバの生成結果と一致する() {
        // Given
        #[derive(serde::Deserialize)]
        struct Fixture {
            name: String,
            output: String,
            checkpoint: NativeTerminalCheckpoint,
        }
        let fixtures: Vec<Fixture> = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/terminal-input-modes.json"
        )))
        .unwrap();
        assert!(!fixtures.is_empty());
        for fixture in fixtures {
            let mut emulator = NativeTerminalEmulator::new(80, 24, TEST_SCROLLBACK_ROWS);
            // When
            emulator.apply(&fixture.output);
            // Then
            let generated = emulator.snapshot(1);
            assert_eq!(generated.cols, fixture.checkpoint.cols);
            assert_eq!(generated.rows, fixture.checkpoint.rows);
            assert_eq!(generated.sequence, fixture.checkpoint.sequence);
            assert_eq!(
                generated.replay, fixture.checkpoint.replay,
                "{}",
                fixture.name
            );
        }
    }

    #[derive(serde::Deserialize)]
    struct BackendXtermCheckpointFixture {
        initial_cols: u16,
        initial_rows: u16,
        resized_cols: u16,
        resized_rows: u16,
        sequence: u64,
        before_resize: String,
        after_resize: String,
        checkpoint: NativeTerminalCheckpoint,
    }

    #[test]
    pub fn test_ターミナル画面再現_backend生成checkpointが実xterm用golden_fixtureと一致する() {
        let fixture: BackendXtermCheckpointFixture = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/terminal-surface-checkpoint-v1.json"
        )))
        .unwrap();
        let mut emulator = NativeTerminalEmulator::new(
            fixture.initial_cols,
            fixture.initial_rows,
            TEST_SCROLLBACK_ROWS,
        );
        emulator.apply(&fixture.before_resize);
        emulator.resize(fixture.resized_cols, fixture.resized_rows);
        emulator.apply(&fixture.after_resize);

        let generated = emulator.snapshot(fixture.sequence);

        assert_eq!(generated.replay, fixture.checkpoint.replay);
        assert_eq!(generated.sequence, fixture.checkpoint.sequence);
        assert_eq!(generated.cols, fixture.checkpoint.cols);
        assert_eq!(generated.rows, fixture.checkpoint.rows);
    }
}
