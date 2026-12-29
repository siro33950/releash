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
/// プロセスの世代と、そのプロセスの記録か、根の記録の作業の進み（[`RootWork`]）が変わった回数からなる。
/// 版が同じ記録は、中身も、根の記録の作業の進みも同じである。どちらかが変わると、版も変わる。
/// 次のプロセスの記録の版は、前のプロセスのどの版とも違う。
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

    /// この版の記録を知らせたプロセスの世代。
    pub fn runtime_generation(&self) -> super::TerminalRuntimeGeneration {
        self.runtime_generation
    }
}

/// プロセスが根の記録について知らせた作業の、いまの様子。
///
/// 作業は、プロセスが根の記録を `Working` と知らせてから、`Done`、`Error`、`Idle` と知らせるか、
/// 根の記録を取り消すまでの間である。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RootWorkState {
    /// いまの世代のプロセスは、作業を 1 回も知らせていない。
    #[default]
    NotStarted,
    /// 作業の途中である。
    InProgress,
    /// 最後の作業を、`Done` を知らせて終えた。
    Done,
    /// 最後の作業を、`Error` を知らせて終えた。
    Error,
    /// 最後の作業を、`Done` も `Error` も知らせずに終えた。作業の途中に、`Idle` を知らせたか、
    /// 根の記録を取り消した。
    Unreported,
}

/// いまの世代のプロセスが、根の記録について知らせた作業の進み。
///
/// プロセスが根の記録について送った知らせ（根の `Set` と、根の `Clear`）だけで進む。Terminal は、
/// その知らせを 1 件ずつ受け取って、この値を進める（`TerminalProgramStatuses::apply`）。
/// Terminal が持つ根の記録とは、別に持つ。Terminal は、記録の数の上限を超えると、プロセスが
/// 取り消していない根の記録を取り除くことがある。そのときも、この値は変わらない。プロセスは、
/// 作業について何も知らせていないからである。
/// 記録を読む側は、知らせのたびに記録を読まない。途中の状態を読まなくても、いまの値から、作業を
/// 始めたか、どう終えたか、前に読んだときと同じ `Working` かを読める。根の記録のいまの状態
/// （`TerminalProgramStatuses::root`）だけでは、起動した直後の `Idle` と、作業を終えた後の `Idle` を
/// 見分けられない。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RootWork {
    /// プロセスが、根の記録について最後に知らせた状態。まだ知らせていないときと、最後の知らせが
    /// 取り消しのときは、None である。
    reported: Option<ProgramStatus>,
    /// プロセスが、根の記録を `Working` と知らせた回数。
    working_count: u64,
    state: RootWorkState,
}

impl RootWork {
    /// プロセスが、根の記録を `Working` と知らせた回数。`Blocked` の後で `Working` と知らせたときも
    /// 数える。`Working` を続けて知らせたときは、数えない。
    ///
    /// 読む側は、前に読んだ `Working` と、いまの `Working` が、同じ知らせのものかを、この回数で見分ける。
    pub fn working_count(self) -> u64 {
        self.working_count
    }

    /// 作業のいまの様子。
    pub fn state(self) -> RootWorkState {
        self.state
    }

    /// プロセスが、根の記録の状態を `root` と知らせた後の値を決める。`root` が None なのは、
    /// プロセスが根の記録を取り消したときである。
    ///
    /// `root` が、最後に知らせた状態と同じなら、何も変えない。違えば、最後に知らせた状態を `root` に
    /// 替えて、次のとおりに進める。
    /// - `Working`: 回数を 1 つ増やし、作業の途中にする。
    /// - `Blocked`: 変えない。作業の途中かは、`Blocked` を知らせる前のままである。
    /// - `Done`: 最後の作業を `Done` で終えたことにする。作業の途中でなくても同じである。
    /// - `Error`: 最後の作業を `Error` で終えたことにする。作業の途中でなくても同じである。
    /// - `Idle` か None: 作業の途中なら、`Unreported` で終えたことにする。作業の途中でなければ、
    ///   変えない。起動した直後の `Idle` は `NotStarted` のままで、`Done` と `Error` の後の `Idle` は、
    ///   終え方を変えない。
    pub fn after(self, root: Option<ProgramStatus>) -> Self {
        if root == self.reported {
            return self;
        }
        let mut next = Self {
            reported: root,
            ..self
        };
        next.state = match root {
            Some(ProgramStatus::Working) => {
                next.working_count += 1;
                RootWorkState::InProgress
            }
            Some(ProgramStatus::Done) => RootWorkState::Done,
            Some(ProgramStatus::Error) => RootWorkState::Error,
            Some(ProgramStatus::Idle) | None if self.state == RootWorkState::InProgress => {
                RootWorkState::Unreported
            }
            _ => self.state,
        };
        next
    }
}

#[cfg(test)]
#[path = "program_status_test.rs"]
mod program_status_tests;
