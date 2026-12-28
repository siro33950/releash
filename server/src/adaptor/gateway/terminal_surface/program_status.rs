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
    pub(super) fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(ProgramStatusReport)) {
        const PREFIX: &[u8] = b"\x1b]7501;";
        for &byte in bytes {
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
                    if let Some(report) = parse_report(&self.pending[PREFIX.len()..end]) {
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
    }
}

fn parse_report(bytes: &[u8]) -> Option<ProgramStatusReport> {
    let mut state = None;
    let mut id = None;
    for pair in std::str::from_utf8(bytes).ok()?.split(':') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let value = value.trim_ascii();
        let key = key.trim_ascii();
        if key.len() > 16 {
            return None;
        }
        match key {
            "state"
                if !value.is_empty()
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_.,+/=-".contains(&byte)) =>
            {
                state = Some(value)
            }
            "id" => {
                id = Some(match ProgramStatusRecordId::parse(value) {
                    Ok(id) => id,
                    Err(InvalidProgramStatusRecordId) => return None,
                })
            }
            "msg" if !valid_text(value, 2732, 2048) => return None,
            "title" if !valid_text(value, 256, 192) => return None,
            "app" if value.len() > 32 => return None,
            _ => {}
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

fn valid_text(value: &str, encoded_limit: usize, decoded_limit: usize) -> bool {
    if value.len() > encoded_limit {
        return false;
    }
    let engine = if value.ends_with('=') {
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
