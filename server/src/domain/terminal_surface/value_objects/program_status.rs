/// Terminal の中のプログラムが、Terminal に知らせる自分の状態。
///
/// Program Status Protocol（OSC 7501）の `state` のうち、記録に残る 5 つである。
/// 記録を取り消す `clear` は状態ではないので、ここには無い（[`ProgramStatusReport::Clear`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgramStatus {
    /// 利用者の次の指示を待っている。
    Idle,
    /// 作業の途中である。
    Working,
    /// 利用者の操作を待っていて、先へ進めない。
    Blocked,
    /// 作業を終えた。
    Done,
    /// 失敗して止まった。
    Error,
}

/// 状態の記録の名前として使えない `id`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidProgramStatusRecordId;

impl std::fmt::Display for InvalidProgramStatusRecordId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("program status record id is invalid")
    }
}

impl std::error::Error for InvalidProgramStatusRecordId {}

/// 状態の記録の名前。
///
/// プログラムは、名前ごとに別々の状態を知らせる。名前は、`/` で区切った階層である。
/// 名前を付けずに知らせた状態の記録が、根である。ほかの記録は、すべて根の下にある。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProgramStatusRecordId {
    segments: Vec<String>,
}

impl ProgramStatusRecordId {
    /// 名前の全体の長さの上限（バイト数）。階層を区切る `/` も数える。
    pub const MAX_LEN: usize = 128;
    /// 名前の階層の深さの上限。
    pub const MAX_SEGMENTS: usize = 8;
    /// 階層 1 つの長さの上限（バイト数）。
    pub const MAX_SEGMENT_LEN: usize = 32;

    /// 根の記録の名前。
    pub fn root() -> Self {
        Self {
            segments: Vec::new(),
        }
    }

    /// プログラムが知らせた `id` から、名前を作る。
    ///
    /// `id` を `/` で区切り、区切った 1 つずつを階層にする。次のどれかに当たる `id` は、
    /// `InvalidProgramStatusRecordId` で失敗する。
    /// - 空である。空の階層がある。
    /// - `id` の全体が `MAX_LEN` より長い。
    /// - 階層が `MAX_SEGMENTS` より深い。
    /// - `MAX_SEGMENT_LEN` より長い階層がある。
    /// - 階層に、ASCII の英数字と `_` `.` `,` `+` `=` `-` 以外の文字がある。
    ///
    /// 根の名前は、この関数では作れない。[`Self::root`] で作る。
    pub fn parse(id: &str) -> Result<Self, InvalidProgramStatusRecordId> {
        if id.len() > Self::MAX_LEN {
            return Err(InvalidProgramStatusRecordId);
        }
        let mut segments = Vec::new();
        for segment in id.split('/') {
            if segments.len() == Self::MAX_SEGMENTS
                || segment.is_empty()
                || segment.len() > Self::MAX_SEGMENT_LEN
                || !segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.,+=-".contains(&b))
            {
                return Err(InvalidProgramStatusRecordId);
            }
            segments.push(segment.to_owned());
        }
        Ok(Self { segments })
    }

    /// 記録 `other` が、この名前の記録か、その下の記録かを返す。
    ///
    /// `other` の階層が、この名前の階層で始まるときに true を返す。根は、すべての記録を含む。
    pub fn covers(&self, other: &Self) -> bool {
        other.segments.starts_with(&self.segments)
    }
}

/// プログラムが Terminal に送った、状態の 1 回の知らせ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgramStatusReport {
    /// 記録 `record` の状態を、`status` に替える。記録が無ければ、作る。
    Set {
        record: ProgramStatusRecordId,
        status: ProgramStatus,
    },
    /// 記録 `record` と、その下の記録を取り消す。`record` が根のときは、すべての記録を取り消す。
    Clear { record: ProgramStatusRecordId },
}

/// Terminal の 1 つのプロセスが知らせている状態の記録（`TerminalProgramStatuses`）の版。
///
/// プロセスの世代と、そのプロセスの記録が変わった回数からなる。版が同じ記録は、中身も同じである。
/// 記録が変わると、版も変わる。次のプロセスの記録の版は、前のプロセスのどの版とも違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TerminalProgramStatusesVersion {
    runtime_generation: super::TerminalRuntimeGeneration,
    revision: u64,
}

impl TerminalProgramStatusesVersion {
    /// 世代 `runtime_generation` のプロセスの記録が、`revision` 回変わった後の版。
    pub fn new(runtime_generation: super::TerminalRuntimeGeneration, revision: u64) -> Self {
        Self {
            runtime_generation,
            revision,
        }
    }

    /// プロセスの知らせで、記録が 1 回でも変わった後の版かを返す。プロセスがまだ 1 件も知らせて
    /// いない記録の版は、false を返す。知らせた状態をすべて取り消して記録が空になっていても、true を返す。
    pub fn has_changed(&self) -> bool {
        self.revision > 0
    }
}

#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
