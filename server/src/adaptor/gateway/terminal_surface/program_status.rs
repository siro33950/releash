use crate::domain::terminal_surface::{
    InvalidProgramStatusRecordId, ProgramStatus, ProgramStatusRecordId, ProgramStatusReport,
};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;

#[derive(Default)]
pub(super) struct ProgramStatusDecoder {
    pending: Vec<u8>,
}

impl ProgramStatusDecoder {
    pub(super) fn feed(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(ProgramStatusReport),
    ) -> usize {
        let mut queried = 0;
        const PREFIX: &[u8] = b"\x1b]7501;";
        for &byte in bytes {
            if byte == b'c' && self.pending.last() == Some(&0x1b) {
                self.pending.clear();
                emit(ProgramStatusReport::Clear {
                    record: ProgramStatusRecordId::root(),
                });
                continue;
            }
            if self.pending.len() == 4096 {
                let starts_escape = self.pending.last() == Some(&0x1b);
                self.pending.clear();
                if starts_escape {
                    self.pending.push(0x1b);
                }
            }
            if self.pending.len() >= PREFIX.len() {
                let escaped = self.pending.last() == Some(&0x1b);
                if (escaped && byte == b'\\') || (!escaped && byte == 7) {
                    let end = self.pending.len() - usize::from(escaped);
                    let payload = &self.pending[PREFIX.len()..end];
                    if payload == b"?" {
                        queried += 1;
                    } else if let Some(report) = parse_report(payload) {
                        emit(report);
                    }
                    self.pending.clear();
                    continue;
                }
                if !escaped && (byte == 0x1b || byte == b'\t' || !byte.is_ascii_control()) {
                    self.pending.push(byte);
                    continue;
                }
                self.pending.clear();
                if escaped && byte == b']' {
                    self.pending.extend_from_slice(b"\x1b]");
                    continue;
                }
            }
            if PREFIX[self.pending.len()] == byte {
                self.pending.push(byte);
            } else {
                self.pending.clear();
                if byte == 0x1b {
                    self.pending.push(byte);
                }
            }
        }
        queried
    }
}

fn parse_report(bytes: &[u8]) -> Option<ProgramStatusReport> {
    let mut state = None;
    let mut id = None;
    for pair in bytes.split(|byte| *byte == b':') {
        let Some(separator) = pair.iter().position(|byte| *byte == b'=') else {
            continue;
        };
        let Ok(key) = std::str::from_utf8(pair[..separator].trim_ascii()) else {
            continue;
        };
        let value = pair[separator + 1..].trim_ascii();
        if key == "id" {
            id = Some(
                match ProgramStatusRecordId::parse(std::str::from_utf8(value).ok()?) {
                    Ok(id) => id,
                    Err(InvalidProgramStatusRecordId) => return None,
                },
            );
            continue;
        }
        if key.len() > 16 {
            return None;
        }
        let limits = match key {
            "msg" => Some((2732, 2048)),
            "title" => Some((256, 192)),
            "app" if value.len() > 32 => return None,
            _ => None,
        };
        if limits.is_some_and(|(encoded, _)| value.len() > encoded) {
            return None;
        }
        if !valid_characters(value) {
            continue;
        }
        if limits.is_some_and(|(_, decoded)| !valid_text(value, decoded)) {
            return None;
        }
        if key == "state" && !value.is_empty() {
            state = Some(std::str::from_utf8(value).ok()?);
        }
    }
    let record = id.unwrap_or_else(ProgramStatusRecordId::root);
    let status = match state? {
        "idle" => ProgramStatus::Idle,
        "working" => ProgramStatus::Working,
        "blocked" => ProgramStatus::Blocked,
        "done" => ProgramStatus::Done,
        "error" => ProgramStatus::Error,
        "clear" => return Some(ProgramStatusReport::Clear { record }),
        _ => return None,
    };
    Some(ProgramStatusReport::Set { record, status })
}

fn valid_characters(value: &[u8]) -> bool {
    value
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || b"_.,+/=-".contains(byte))
}

fn valid_text(value: &[u8], decoded_limit: usize) -> bool {
    let engine = if value.ends_with(b"=") {
        STANDARD
    } else {
        STANDARD_NO_PAD
    };
    engine.decode(value).is_ok_and(|bytes| {
        bytes.len() <= decoded_limit
            && std::str::from_utf8(&bytes).is_ok_and(|text| !text.chars().any(char::is_control))
    })
}

#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
