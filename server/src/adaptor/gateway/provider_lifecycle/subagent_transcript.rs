use crate::domain::agent_session::{ProviderSubagentTranscriptReader, SubagentTurn};
use crate::domain::failure::{TechnicalFailure, TechnicalFailureNature};
use crate::domain::provider_lifecycle::ProviderKind;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) struct LocalSubagentTranscriptReader {
    codex_home: PathBuf,
    cursors: Arc<Mutex<CursorCache>>,
}
#[derive(Clone, Copy)]
struct Cursor {
    identity: (u64, u64),
    length: u64,
    modified: (i64, i64),
    offset: u64,
    turn: Option<SubagentTurn>,
}
#[derive(Default)]
struct CursorCache(BTreeMap<PathBuf, Cursor>);

impl CursorCache {
    const CAPACITY: usize = 1024;

    fn resume(
        &self,
        path: &Path,
        identity: (u64, u64),
        modified: (i64, i64),
        length: u64,
    ) -> Cursor {
        let previous = self.0.get(path).filter(|c| {
            c.identity == identity
                && (length > c.length || (length == c.length && modified == c.modified))
        });
        Cursor {
            identity,
            length: previous.map_or(0, |c| c.length),
            modified,
            offset: previous.map_or(0, |c| c.offset),
            turn: previous.and_then(|c| c.turn),
        }
    }

    fn remember(&mut self, path: &Path, cursor: Cursor) {
        if self.0.len() >= Self::CAPACITY && !self.0.contains_key(path) {
            self.0.pop_first();
        }
        self.0.insert(path.to_owned(), cursor);
    }
}

impl LocalSubagentTranscriptReader {
    pub(crate) fn new(codex_home: PathBuf) -> Self {
        Self {
            codex_home,
            cursors: Default::default(),
        }
    }
}

fn failure(message: &str) -> TechnicalFailure {
    TechnicalFailure {
        nature: TechnicalFailureNature::Other,
        message: message.to_owned(),
    }
}

#[async_trait::async_trait]
impl ProviderSubagentTranscriptReader for LocalSubagentTranscriptReader {
    async fn current_turn(
        &self,
        provider: ProviderKind,
        transcript_ref: &str,
    ) -> Result<Option<SubagentTurn>, TechnicalFailure> {
        if provider.background_work_source()
            != crate::domain::provider_lifecycle::BackgroundWorkSource::SubagentTranscript
        {
            return Ok(None);
        }
        let home = self.codex_home.clone();
        let cursors = self.cursors.clone();
        let path = PathBuf::from(transcript_ref);
        crate::common::operation_context::spawn_blocking(move || read_turn(&home, &path, &cursors))
            .await
            .map_err(|_| failure("subagent transcript reader failed"))?
    }
}

fn io_failure(error: std::io::Error) -> TechnicalFailure {
    match error.kind() {
        std::io::ErrorKind::UnexpectedEof => failure("incomplete subagent transcript read"),
        _ => failure("cannot read subagent transcript"),
    }
}

fn read_turn(
    home: &Path,
    path: &Path,
    cursors: &Mutex<CursorCache>,
) -> Result<Option<SubagentTurn>, TechnicalFailure> {
    let mut file =
        match crate::infrastructure::provider_lifecycle::transcript::open_session(home, path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_failure(e)),
        };
    let meta = file.metadata().map_err(io_failure)?;
    let mut cursor = cursors.lock().resume(
        path,
        (meta.dev(), meta.ino()),
        (meta.mtime(), meta.mtime_nsec()),
        meta.len(),
    );
    cursor
        .read_changes(&mut file, meta.len())
        .map_err(io_failure)?;
    cursors.lock().remember(path, cursor);
    Ok(cursor.turn)
}

impl Cursor {
    fn read_changes(&mut self, file: &mut (impl Read + Seek), length: u64) -> std::io::Result<()> {
        if self.length == length {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::new(file.take(length - self.offset));
        scan_turns(&mut reader, self)?;
        if reader.get_ref().limit() != 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.length = length;
        Ok(())
    }
}

fn scan_turns(reader: &mut impl BufRead, cursor: &mut Cursor) -> std::io::Result<()> {
    const MAX_LINE: u64 = 4 * 1024 * 1024;
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = reader
            .by_ref()
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            return Ok(());
        }
        if line.ends_with(b"\n") {
            if let Some(turn) = turn_event(&line) {
                cursor.turn = Some(turn);
            }
            cursor.offset += count as u64;
        } else {
            let mut skipped = 0;
            loop {
                let bytes = reader.fill_buf()?;
                if bytes.is_empty() {
                    return Ok(());
                }
                let end = bytes.iter().position(|&b| b == b'\n');
                let n = end.map_or(bytes.len(), |pos| pos + 1);
                reader.consume(n);
                skipped += n as u64;
                if end.is_some() {
                    break;
                }
            }
            cursor.offset += count as u64 + skipped;
        }
    }
}

fn turn_event(line: &[u8]) -> Option<SubagentTurn> {
    #[derive(serde::Deserialize)]
    struct Record<'a> {
        r#type: &'a str,
        #[serde(borrow)]
        payload: &'a serde_json::value::RawValue,
    }
    #[derive(serde::Deserialize)]
    struct Event<'a> {
        r#type: &'a str,
    }
    let record: Record = serde_json::from_slice(line).ok()?;
    if record.r#type != "event_msg" {
        return None;
    }
    let event: Event = serde_json::from_str(record.payload.get()).ok()?;
    match event.r#type {
        "task_started" | "turn_started" => Some(SubagentTurn::Running),
        "task_complete" | "turn_complete" | "turn_aborted" | "error" => Some(SubagentTurn::Ended),
        _ => None,
    }
}

#[cfg(test)]
#[path = "subagent_transcript_test.rs"]
mod subagent_transcript_tests;
