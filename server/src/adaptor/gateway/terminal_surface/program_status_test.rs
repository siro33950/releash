use super::*;

#[test]
fn test_端末通知_読み取りの境界によらず終端まで届いた通知を順に読む() {
    // Given
    let bytes = b"\x1b[0m\x1b]7;file:///\x07\x1b]7501;state=working:app=codex\x1b\\\x1b]7501;id=trust:state=blocked\x07\x1b]7501;state=clear:id=trust\x1b\\";
    for split in 0..=bytes.len() {
        let mut decoder = ProgramStatusDecoder::default();
        let mut reports = Vec::new();
        // When
        decoder.feed(&bytes[..split], |report| reports.push(report));
        decoder.feed(&bytes[split..], |report| reports.push(report));
        // Then
        let record = ProgramStatusRecordId::parse("trust").unwrap();
        assert_eq!(
            reports,
            [
                ProgramStatusReport::Set {
                    record: ProgramStatusRecordId::root(),
                    status: ProgramStatus::Working
                },
                ProgramStatusReport::Set {
                    record: record.clone(),
                    status: ProgramStatus::Blocked
                },
                ProgramStatusReport::Clear { record },
            ]
        );
    }
}

#[test]
fn test_端末通知_上限の最後のバイトから始まる次の通知を読み取る() {
    // Given
    let bytes = format!("\x1b]7501;{}\x1b]7501;state=blocked\x07", "x".repeat(4088));
    for split in 0..=bytes.len() {
        let mut decoder = ProgramStatusDecoder::default();
        let mut reports = Vec::new();
        // When
        let (first, second) = bytes.as_bytes().split_at(split);
        decoder.feed(first, |report| reports.push(report));
        decoder.feed(second, |report| reports.push(report));
        // Then
        assert_eq!(
            reports,
            [ProgramStatusReport::Set {
                record: ProgramStatusRecordId::root(),
                status: ProgramStatus::Blocked,
            }],
            "split={split}"
        );
    }
}

#[test]
fn test_端末通知_壊れた通知を捨てて次の状態を読む() {
    // Given
    let mut decoder = ProgramStatusDecoder::default();
    let mut reports = Vec::new();
    // When
    for payload in [
        "?",
        "id=a",
        "state=unknown",
        "state=idle:id=",
        "state=blocked:id=x//y",
        "state=error:title=Cg==",
        "state=working:msg=A",
        &format!("state=blocked:x={}", "a".repeat(4096)),
    ] {
        decoder.feed(format!("\x1b]7501;{payload}\x07").as_bytes(), |report| {
            reports.push(report)
        });
    }
    decoder.feed(
        b"\x1b]7501;state=done\x1b]7501;state=idle:state=error:msg=YQ\x1b\\",
        |report| reports.push(report),
    );
    // Then
    assert_eq!(
        reports,
        [ProgramStatusReport::Set {
            record: ProgramStatusRecordId::root(),
            status: ProgramStatus::Error
        }]
    );
}

#[test]
fn test_端末通知_完了と中断を読み不正な後続の値を読み飛ばす() {
    // Given
    for (payload, status) in [
        ("state=done", ProgramStatus::Done),
        ("state=idle", ProgramStatus::Idle),
        ("state=blocked:state=bad value", ProgramStatus::Blocked),
    ] {
        // When
        let report = parse_report(payload.as_bytes());
        // Then
        assert_eq!(
            report,
            Some(ProgramStatusReport::Set {
                record: ProgramStatusRecordId::root(),
                status
            })
        );
    }
}

#[test]
fn test_端末通知_完全リセットで全記録を消し問い合わせごとに応答する() {
    // Given
    let input = b"\x1b]7501;?\x07\x1bc\x1b]7501;?\x07";
    for split in 0..=input.len() {
        let mut decoder = ProgramStatusDecoder::default();
        let mut reports = Vec::new();
        // When
        let count = decoder.feed(&input[..split], |r| reports.push(r))
            + decoder.feed(&input[split..], |r| reports.push(r));
        // Then
        assert_eq!(count, 2);
        assert_eq!(
            reports,
            [ProgramStatusReport::Clear {
                record: ProgramStatusRecordId::root()
            }]
        );
    }
}

#[test]
fn test_端末通知_不正なバイトを含むmsgだけを読み飛ばす() {
    // Given
    for input in [
        b"\x1b]7501;state=blocked:msg=!\x07".as_slice(),
        b"\x1b]7501;msg=\xff:state=blocked\x07",
        b"\x1b]7501;state=blocked:msg=\xfe\x1b\\",
    ] {
        let mut decoder = ProgramStatusDecoder::default();
        let mut reports = Vec::new();
        // When
        decoder.feed(input, |report| reports.push(report));
        // Then
        assert_eq!(
            reports,
            [ProgramStatusReport::Set {
                record: ProgramStatusRecordId::root(),
                status: ProgramStatus::Blocked,
            }]
        );
    }
    assert_eq!(parse_report(b"state=blocked:id=\xff"), None);
}

#[test]
fn test_端末通知_許容外の文字でも符号化した値の上限を超えた報告を捨てる() {
    // Given
    for (key, limit) in [("msg", 2732), ("title", 256), ("app", 32)] {
        let mut report = format!("state=blocked:{key}={}", "!".repeat(limit));
        // When
        let boundary = parse_report(report.as_bytes());
        report.push('!');
        let over = parse_report(report.as_bytes());
        // Then
        assert!(matches!(
            boundary,
            Some(ProgramStatusReport::Set {
                status: ProgramStatus::Blocked,
                ..
            })
        ));
        assert_eq!(over, None);
    }
}
