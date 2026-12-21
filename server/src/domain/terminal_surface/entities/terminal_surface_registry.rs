use std::collections::{HashMap, HashSet, VecDeque};

use crate::domain::terminal_surface::entities::{TerminalSurface, TerminalSurfaceSummary};
use crate::domain::terminal_surface::TerminalSurfaceCheckpoint;

/// 一つのプロセスへ預かっている貼り付けの本文の合計の上限。単位はバイトである。
const HELD_PASTE_BYTES_CAPACITY: usize = 1024 * 1024;

/// いま、Terminal の中のプロセスへ書く貼り付け。
///
/// 書く先の世代と本文の組は、`TerminalSurfaceRegistry` だけが作る。
/// 一つの貼り付けを書くのは 1 回である。そのため、複製できず、本文は `into_text` で値ごと
/// 取り出す。取り出した後、同じ貼り付けは残らない。
#[derive(Debug, PartialEq, Eq)]
pub struct TerminalSurfacePaste {
    runtime_generation: u64,
    text: String,
}

impl TerminalSurfacePaste {
    /// 書く先のプロセスの世代。呼び出し元は、この世代のプロセスにだけ書く。
    pub fn runtime_generation(&self) -> u64 {
        self.runtime_generation
    }

    /// 書く本文を取り出す。貼り付けは、この呼び出しで無くなる。書く先の世代は、先に
    /// `runtime_generation` で読む。
    pub fn into_text(self) -> String {
        self.text
    }
}

/// 書き込み先のプロセスを決められない理由。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceWriteTargetError {
    /// Terminal Surface が無い。
    NotFound,
    /// Terminal Surface のプロセスが終わっている。
    NotWritable,
}

/// 貼り付けを受け付けない理由。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfacePasteError {
    /// 書き込み先のプロセスを決められない。
    WriteTarget(TerminalSurfaceWriteTargetError),
    /// そのプロセスへ預かっている貼り付けの本文の合計が、上限を超える。
    HeldCapacityExceeded,
}

/// 一つのプロセスへの貼り付けの預かり。
///
/// プロセスが貼り付けを受け付けると知らせるまで、貼り付けを預かる。預かりを持たないプロセスは、
/// 貼り付けを受け付けると知らせておらず、何も預かっていない。
#[derive(Default)]
struct TerminalSurfacePasteIngress {
    /// プロセスが、貼り付けを受け付けると知らせたか。
    accepting: bool,
    /// 預かっている貼り付け。預かった順に並ぶ。
    held: VecDeque<String>,
    held_bytes: usize,
}

/// Terminal Surface と、そのプロセスへの貼り付けの預かりを持つ。
///
/// プロセスの世代と、プロセスが動いているかは、`TerminalSurface` だけが持つ。貼り付けの預かりは、
/// 世代ごとに持ち、受け付けるかは `TerminalSurface` の世代と状態で決める。
pub struct TerminalSurfaceRegistry {
    sessions: HashMap<u64, TerminalSurface>,
    paste_ingresses: HashMap<u64, TerminalSurfacePasteIngress>,
    reserved_spawn_session_keys: HashSet<String>,
    next_runtime_generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSurfaceSpawnReservation {
    pub session_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceSpawnReservationError {
    OwnerOccupied(String),
}

impl Default for TerminalSurfaceRegistry {
    fn default() -> Self {
        Self {
            sessions: HashMap::new(),
            paste_ingresses: HashMap::new(),
            reserved_spawn_session_keys: HashSet::new(),
            next_runtime_generation: 1,
        }
    }
}

impl TerminalSurfaceRegistry {
    pub fn next_runtime_generation(&mut self) -> u64 {
        let runtime_generation = self.next_runtime_generation;
        self.next_runtime_generation += 1;
        runtime_generation
    }

    pub fn insert(&mut self, session: TerminalSurface) -> Option<TerminalSurface> {
        self.sessions
            .insert(session.runtime_generation.value(), session)
    }

    /// 世代 `runtime_generation` の Terminal Surface を取り除いて返す。
    ///
    /// その世代のプロセスへの貼り付けの預かりも取り除く。預かっていた貼り付けは捨てる。
    pub fn remove(&mut self, runtime_generation: u64) -> Option<TerminalSurface> {
        self.paste_ingresses.remove(&runtime_generation);
        self.sessions.remove(&runtime_generation)
    }

    pub fn get(&self, runtime_generation: u64) -> Option<&TerminalSurface> {
        self.sessions.get(&runtime_generation)
    }

    pub fn find_by_session_key(&self, session_key: &str) -> Option<&TerminalSurface> {
        self.sessions
            .values()
            .find(|session| session.session_key == session_key)
    }

    pub fn list_summaries(&self) -> Vec<TerminalSurfaceSummary> {
        self.sessions
            .values()
            .map(TerminalSurface::summary)
            .collect()
    }

    pub fn select_kill_targets_by_worktree(&self, worktree_path: &str) -> Vec<u64> {
        self.sessions
            .values()
            .filter(|session| session.worktree_path.as_deref() == Some(worktree_path))
            .map(|session| session.runtime_generation.value())
            .collect()
    }

    pub fn record_output(
        &mut self,
        runtime_generation: u64,
        now: std::time::Instant,
    ) -> Option<u64> {
        let surface = self.sessions.get_mut(&runtime_generation)?;
        surface.record_output(surface.runtime_generation, now)
    }

    pub fn record_resize(&mut self, runtime_generation: u64) -> Option<u64> {
        let surface = self.sessions.get_mut(&runtime_generation)?;
        surface.record_resize(surface.runtime_generation)
    }

    /// 世代 `runtime_generation` のプロセスが終わったことを、`TerminalSurface` に記録する。
    ///
    /// 記録できたとき（その世代の Terminal Surface があり、まだ終わっていなかったとき）は、
    /// その世代のプロセスへの貼り付けの預かりを取り除き、最後の連番を返す。預かっていた貼り付けは
    /// 捨てる。記録できなかったときは、何も変えず、None を返す。
    pub fn mark_exited(&mut self, runtime_generation: u64, exit_code: Option<i32>) -> Option<u64> {
        let session = self.sessions.get_mut(&runtime_generation)?;
        let sequence = session.mark_exited(session.runtime_generation, exit_code)?;
        self.paste_ingresses.remove(&runtime_generation);
        Some(sequence)
    }

    /// `session_key` の Terminal Surface の、書き込み先のプロセスの世代を返す。
    ///
    /// Terminal Surface が無いときは `NotFound`、プロセスが終わっているとき
    /// （`TerminalSurface::ensure_writable` が拒むとき）は `NotWritable` で拒む。
    /// Terminal の中のプロセスへ書く操作（`TerminalSurfaceGateway` の `write` と `submit_paste`）は、
    /// 書き込み先をここで決める。
    pub fn write_target(&self, session_key: &str) -> Result<u64, TerminalSurfaceWriteTargetError> {
        let surface = self
            .find_by_session_key(session_key)
            .ok_or(TerminalSurfaceWriteTargetError::NotFound)?;
        surface
            .ensure_writable()
            .map_err(|_| TerminalSurfaceWriteTargetError::NotWritable)?;
        Ok(surface.runtime_generation.value())
    }

    /// `session_key` の Terminal Surface のプロセスへ書いて確定する貼り付け `text` を受け付けて、
    /// いま書く貼り付けを返す。
    ///
    /// 書き込み先のプロセスは `write_target` で決める。`write_target` が拒んだときは、その理由を
    /// `WriteTarget` に入れて拒む。`text` が空でも、先に書き込み先を決めて拒む。
    /// プロセスが貼り付けを受け付けると知らせていれば、`text` を、その世代のプロセスへ書く
    /// 貼り付けとして返す。預からない。
    /// まだ知らせていなければ、`text` を預かり、None を返す。
    /// 預かりの上限は、プロセスごと（世代ごと）に掛かる。ほかのプロセスへの預かりは数えない。
    /// そのプロセスへすでに預かっている貼り付けがあり、`text` を預かると本文の合計が
    /// `HELD_PASTE_BYTES_CAPACITY` を超えるときは、`HeldCapacityExceeded` で拒む。
    /// 拒んだ `text` は預からない。何も預かっていないときは、`text` の大きさを問わず預かる。
    /// 一つの指示が、大きさを理由に渡らなくなることを避けるためである。
    /// 空の `text` は、宛先を確かめた後、預からず、返さない。貼り付けを受け付けているかを問わず、
    /// None を返す。
    /// 返した貼り付けは、呼び出し元が 1 回だけ書く。書き込みが失敗しても、預かりには戻さない。
    /// 同じ貼り付けが 2 度書かれないことを、書き直しより優先するためである。
    pub fn submit_paste(
        &mut self,
        session_key: &str,
        text: String,
    ) -> Result<Option<TerminalSurfacePaste>, TerminalSurfacePasteError> {
        let runtime_generation = self
            .write_target(session_key)
            .map_err(TerminalSurfacePasteError::WriteTarget)?;
        if text.is_empty() {
            return Ok(None);
        }
        let ingress = self.paste_ingresses.entry(runtime_generation).or_default();
        if ingress.accepting {
            return Ok(Some(TerminalSurfacePaste {
                runtime_generation,
                text,
            }));
        }
        let held_bytes = ingress.held_bytes + text.len();
        if !ingress.held.is_empty() && held_bytes > HELD_PASTE_BYTES_CAPACITY {
            return Err(TerminalSurfacePasteError::HeldCapacityExceeded);
        }
        ingress.held.push_back(text);
        ingress.held_bytes = held_bytes;
        Ok(None)
    }

    /// 世代 `runtime_generation` のプロセスが、貼り付けを受け付けるか（`accepting`）を知らせた。
    /// いま書く貼り付けを返す。
    ///
    /// その世代の Terminal Surface が無いとき、プロセスが終わっているときは、知らせを使わず、
    /// 何も返さない。
    /// 受け付けると知らせたときは、預かっていた貼り付けを、預かった順に、その世代のプロセスへ書く
    /// 貼り付けとして全部返し、預かりを空にする。預かっていなければ、何も返さない。
    /// 受け付けないと知らせたときは、何も返さず、以後の貼り付けを預かる。
    /// 返した貼り付けは、呼び出し元が、返した順に 1 回ずつ書く。同じ貼り付けを 2 度は返さない。
    /// 書き込みが失敗しても、預かりには戻さない。
    pub fn observe_paste_acceptance(
        &mut self,
        runtime_generation: u64,
        accepting: bool,
    ) -> Vec<TerminalSurfacePaste> {
        if !self
            .get(runtime_generation)
            .is_some_and(|surface| surface.ensure_writable().is_ok())
        {
            return Vec::new();
        }
        let ingress = self.paste_ingresses.entry(runtime_generation).or_default();
        ingress.accepting = accepting;
        if !accepting {
            return Vec::new();
        }
        ingress.held_bytes = 0;
        std::mem::take(&mut ingress.held)
            .into_iter()
            .map(|text| TerminalSurfacePaste {
                runtime_generation,
                text,
            })
            .collect()
    }

    pub fn apply_checkpoint(
        &mut self,
        runtime_generation: u64,
        checkpoint: TerminalSurfaceCheckpoint,
    ) -> bool {
        let Some(surface) = self.sessions.get_mut(&runtime_generation) else {
            return false;
        };
        surface.apply_checkpoint(surface.runtime_generation, checkpoint)
    }

    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn reserve_spawn_slot(
        &mut self,
        session_key: &str,
    ) -> Result<TerminalSurfaceSpawnReservation, TerminalSurfaceSpawnReservationError> {
        if self.find_by_session_key(session_key).is_some()
            || self.reserved_spawn_session_keys.contains(session_key)
        {
            return Err(TerminalSurfaceSpawnReservationError::OwnerOccupied(
                session_key.to_string(),
            ));
        }
        self.reserved_spawn_session_keys
            .insert(session_key.to_string());

        Ok(TerminalSurfaceSpawnReservation {
            session_key: session_key.to_string(),
        })
    }

    pub fn is_spawn_reserved(&self, session_key: &str) -> bool {
        self.reserved_spawn_session_keys.contains(session_key)
    }

    pub fn complete_spawn_slot(&mut self, reservation: &TerminalSurfaceSpawnReservation) {
        self.release_spawn_slot(reservation);
    }

    pub fn rollback_spawn_slot(&mut self, reservation: &TerminalSurfaceSpawnReservation) {
        self.release_spawn_slot(reservation);
    }

    fn release_spawn_slot(&mut self, reservation: &TerminalSurfaceSpawnReservation) {
        self.reserved_spawn_session_keys
            .remove(&reservation.session_key);
    }
}

#[cfg(test)]
#[path = "terminal_surface_registry_test.rs"]
mod terminal_surface_registry_tests;
