use std::collections::{BTreeMap, VecDeque};

use crate::domain::terminal_surface::{
    ProgramStatus, ProgramStatusRecordId, ProgramStatusReport, TerminalProgramStatusesVersion,
    TerminalRuntimeGeneration,
};

/// Terminal の 1 つのプロセスが、いま知らせている状態の記録。
///
/// どのプロセスの記録かは、プロセスの世代（`runtime_generation`）で識別する。
/// 記録は、そのプロセスが送った知らせ（[`ProgramStatusReport`]）だけで変わる。プロセスが終わっても、
/// 記録は変わらない。プロセスが最後に知らせた記録が、そのまま残る。Terminal が次のプロセスを起こしたら、
/// 次のプロセスの記録は、次の世代で、空から始める。前のプロセスの記録は引き継がない。
/// Program Status Protocol は、プロセスが終わったら `working` と `blocked` の記録を取り除くよう、端末に
/// 求めている。ここでは取り除かない。プロセスが居ないことは、記録ではなく、行の分類
/// （`WorkspaceNodeClassification::classify`）が、活動とプロセスの有無から色に出す。
/// 記録は保存しない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalProgramStatuses {
    runtime_generation: TerminalRuntimeGeneration,
    /// 記録が変わった回数。
    revision: u64,
    update_order: VecDeque<ProgramStatusRecordId>,
    records: BTreeMap<ProgramStatusRecordId, ProgramStatus>,
}

impl TerminalProgramStatuses {
    /// 持てる記録の数の上限。
    pub const MAX_RECORDS: usize = 256;

    /// 世代 `runtime_generation` のプロセスの、空の記録を作る。
    pub fn new(runtime_generation: TerminalRuntimeGeneration) -> Self {
        Self {
            runtime_generation,
            revision: 0,
            records: BTreeMap::new(),
            update_order: VecDeque::new(),
        }
    }

    /// 記録を持つプロセスの世代。
    pub fn runtime_generation(&self) -> TerminalRuntimeGeneration {
        self.runtime_generation
    }

    /// いまの記録の版。プロセスの世代と、記録が変わった回数からなる。
    pub fn version(&self) -> TerminalProgramStatusesVersion {
        TerminalProgramStatusesVersion::new(self.runtime_generation, self.revision)
    }

    /// 知らせ `report` を記録に反映し、記録が変わったかを返す。記録が変わったときは、版
    /// （[`Self::version`]）も変わる。変わらなかったときは、版も変わらない。
    ///
    /// `Set` は、その名前の記録の状態を替える。記録が無ければ作る。状態が同じなら、記録は変わらず、
    /// false を返す。
    /// 記録ごとに、最後に `Set` を受けた順を覚える。状態が同じ `Set` でも、その記録の順は新しくなる。
    /// 記録の数が `MAX_RECORDS` に達しているときに、無い名前の `Set` を受けたら、最後に `Set` を受けてから
    /// 最も長く経った記録を 1 つ取り除いてから、新しい記録を作る。Program Status Protocol が、上限を
    /// 超えたときの扱いを、そう定めている。取り除く記録は、根の記録でもよい。
    /// `Clear` は、`ProgramStatusRecordId::covers` が true を返す記録を、すべて取り除く。
    /// 取り除く記録が無ければ、false を返す。
    pub fn apply(&mut self, report: ProgramStatusReport) -> bool {
        match report {
            ProgramStatusReport::Set { record, status } => {
                if let Some(previous) = self.records.get_mut(&record) {
                    self.update_order.retain(|id| id != &record);
                    self.update_order.push_back(record);
                    if *previous == status {
                        return false;
                    }
                    *previous = status;
                } else {
                    if self.records.len() == Self::MAX_RECORDS {
                        if let Some(oldest) = self.update_order.pop_front() {
                            self.records.remove(&oldest);
                        }
                    }
                    self.update_order.push_back(record.clone());
                    self.records.insert(record, status);
                }
            }
            ProgramStatusReport::Clear { record } => {
                let before = self.records.len();
                self.records.retain(|id, _| !record.covers(id));
                self.update_order.retain(|id| self.records.contains_key(id));
                if before == self.records.len() {
                    return false;
                }
            }
        }
        self.revision += 1;
        true
    }

    /// 根の記録の状態を返す。根の記録が無ければ None を返す。
    pub fn root(&self) -> Option<ProgramStatus> {
        self.records.get(&ProgramStatusRecordId::root()).copied()
    }

    /// 状態が `Blocked` の記録が、1 つでも在るかを返す。根の記録も、その下の記録も数える。
    pub fn has_blocked(&self) -> bool {
        self.records
            .values()
            .any(|status| *status == ProgramStatus::Blocked)
    }
}

#[cfg(test)]
#[path = "terminal_program_statuses_test.rs"]
mod terminal_program_statuses_tests;
