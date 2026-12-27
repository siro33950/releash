use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use super::entities::{
    TerminalProgramStatuses, TerminalSurface, TerminalSurfaceSpawnReservation,
    TerminalSurfaceSpawnReservationError, TerminalSurfaceSummary,
};
use super::{TerminalProcessLaunch, TerminalSurfaceCheckpoint, TerminalSurfaceOwner};

/// terminal のプロセスを起動する要求。
pub struct TerminalRuntimeSpawnRequest {
    pub runtime_generation: u64,
    /// 起動する terminal の持ち主。terminal を見分ける鍵は、持ち主から決まる
    /// （`TerminalSurfaceOwner::stable_key`）。
    pub owner: TerminalSurfaceOwner,
    pub rows: u16,
    pub cols: u16,
    pub cwd: Option<String>,
    pub process: Option<TerminalProcessLaunch>,
    pub initial_terminal_surface: Option<TerminalSurfaceCheckpoint>,
}

/// resize で Terminal Surface の寸法が変わったかどうか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalResizeOutcome {
    Resized,
    Unchanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceGatewayError {
    NotFound(String),
    InvalidOperation(String),
    InputUnavailable(TerminalSurfaceInputUnavailableCause),
    Technical(crate::domain::failure::TechnicalFailure),
}

impl TerminalSurfaceGatewayError {
    pub fn message(&self) -> &str {
        match self {
            Self::NotFound(message) | Self::InvalidOperation(message) => message,
            Self::InputUnavailable(cause) => cause.internal_cause(),
            Self::Technical(failure) => &failure.message,
        }
    }
}
impl fmt::Display for TerminalSurfaceGatewayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for TerminalSurfaceGatewayError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceInputUnavailableCause {
    StaleAttachment,
    PendingCapacityExceeded,
    /// プロセスが貼り付けを受け付けるまで預かる貼り付けの量が、上限を超える。
    HeldPasteCapacityExceeded,
}

impl TerminalSurfaceInputUnavailableCause {
    pub fn internal_cause(&self) -> &str {
        match self {
            Self::StaleAttachment => "Terminal input attachment is no longer active",
            Self::PendingCapacityExceeded => "Terminal input reorder buffer is full",
            Self::HeldPasteCapacityExceeded => "Terminal paste hold buffer is full",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceEvent {
    Exit {
        state: crate::domain::terminal_surface::TerminalShellState,
        session_key: String,
        runtime_generation: u64,
        exit_code: Option<i32>,
        sequence: u64,
    },
    /// `session_key` の Terminal で、世代 `runtime_generation` のプロセスが知らせている状態の記録
    /// （`TerminalProgramStatuses`）が変わった。
    ///
    /// 変わった後の記録は持たない。受け取った側は、いまの記録を
    /// [`TerminalSurfaceGateway::program_statuses`] で読む。
    /// 記録から決まることは、いまの記録だけで決まる。続けて何度変わっても、途中の記録を読む必要はない。
    ProgramStatusChanged {
        session_key: String,
        runtime_generation: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalSurfaceEventReceiveError {
    Lagged(u64),
    Closed,
}

pub trait TerminalSurfaceEventSubscription: Send {
    fn recv(
        &mut self,
    ) -> Pin<
        Box<
            dyn Future<Output = Result<TerminalSurfaceEvent, TerminalSurfaceEventReceiveError>>
                + Send
                + '_,
        >,
    >;
}

pub trait TerminalSurfaceEventCancellation: Send + Sync {
    fn cancel(&self);
}

pub struct TerminalSurfaceEventStream {
    pub subscription: Box<dyn TerminalSurfaceEventSubscription>,
    pub cancellation: Arc<dyn TerminalSurfaceEventCancellation>,
}

pub trait TerminalSurfaceEventSource: Send + Sync {
    fn subscribe(&self) -> TerminalSurfaceEventStream;
}

pub trait TerminalSurfaceRepository {
    fn find_summary_by_session_key(&self, session_key: &str) -> Option<TerminalSurfaceSummary>;
    fn list_summaries(&self) -> Vec<TerminalSurfaceSummary>;
}

pub trait TerminalSurfaceGateway: TerminalSurfaceRepository {
    fn next_runtime_generation(&self) -> u64;
    fn shell_state(&self, _runtime_generation: u64) -> Option<super::TerminalShellState> {
        None
    }
    /// 世代 `runtime_generation` のプロセスが、いま Terminal に知らせている状態の記録を返す。
    ///
    /// 読んでも、記録は変わらない。記録が変わらない間は、何度読んでも同じ版の記録を返す。
    /// プロセスが 1 件も知らせていないときは、空の記録を返す。
    /// 実装は、プロセスの出力を読んだ順に、出力の中の Program Status Protocol（OSC 7501）の知らせを
    /// `ProgramStatusReport` に変え、プロセスごとに持つ `TerminalProgramStatuses::apply` に渡す。
    /// プロセスごとの記録は、そのプロセスの世代で作る（`TerminalProgramStatuses::new`）。
    /// 記録を変えるかは、その型が決める。`apply` が true を返したら、[`TerminalSurfaceEventSource`] の
    /// 購読へ [`TerminalSurfaceEvent::ProgramStatusChanged`] が流れるようにする。
    /// 知らせに変えるのは、`state` が `idle`、`working`、`blocked`、`done`、`error`、`clear` のどれかで、
    /// `id` が無いか、`ProgramStatusRecordId::parse` が受け付けるものだけである。ほかの知らせは捨てる。
    /// 知らせは、client が Terminal の出力を購読していなくても読む。client へ配る出力は変えない。
    /// 知らせを読むのは、プロセスの出力を読むときである。購読している client の処理が滞り、出力の
    /// 読み取りを待たせている間は、知らせも読まない。
    /// プロセスが終わっても、その世代の Terminal Surface が在る間は、プロセスが最後に知らせた記録を返す。
    /// その世代の Terminal Surface が無いときは None を返す。
    fn program_statuses(&self, _runtime_generation: u64) -> Option<TerminalProgramStatuses> {
        None
    }
    /// 世代 `runtime_generation` のプロセスが、いま知らせている状態の記録の版を返す。
    ///
    /// [`Self::program_statuses`] が同じ時点で返す記録の版（`TerminalProgramStatuses::version`）と
    /// 同じ値を返す。None を返す条件も同じである。
    /// 既定の実装は、[`Self::program_statuses`] が返す記録から版を取る。記録を返す実装が、版を返し忘れない
    /// ためである。
    /// プロセスの記録を持つ実装は、この操作を上書きし、記録の本体を複製せずに版を返す。版だけを確かめる
    /// 呼び出しが、記録が変わった知らせのたびに届くからである。
    fn program_statuses_version(
        &self,
        runtime_generation: u64,
    ) -> Option<crate::domain::terminal_surface::TerminalProgramStatusesVersion> {
        self.program_statuses(runtime_generation)
            .map(|statuses| statuses.version())
    }
    fn load_terminal_checkpoint(
        &self,
        _session_key: &str,
    ) -> Result<Option<TerminalSurfaceCheckpoint>, TerminalSurfaceGatewayError> {
        Ok(None)
    }
    fn delete_terminal_checkpoint(
        &self,
        _session_key: &str,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        Ok(())
    }
    /// `request` の terminal のプロセスを起動する。
    ///
    /// `request.process` が無いときは、Terminal パネルの shell を起動し、
    /// `ChildProcessEnvironment::for_terminal_shell` が決めた環境変数を渡す。`for_terminal_shell` に渡す
    /// `CliSearchPath` は、その型の説明のとおりに作る。CLI の wrapper を用意できなかったときは、
    /// `TerminalSurfaceGatewayError::Technical` で失敗する。
    /// `for_terminal_shell` に渡す worktree のパスは、`request.owner` の Workspace の worktree のパス
    /// （`TerminalSurfaceOwner::workspace_identity`）である。Terminal パネルは Workspace に属し、利用者は
    /// その Workspace の worktree で shell を開く。`request.cwd` は shell の作業ディレクトリであり、
    /// 無いことがあるので、worktree のパスには使わない。
    /// `request.process` があるときは、その内容のプロセスを起動し、
    /// `ChildProcessEnvironment::for_terminal_process` が決めた環境変数を渡す。`for_terminal_process` には、
    /// `request.process` が持つ環境変数を渡す。
    /// どちらの関数にも、terminal の世代として `request.runtime_generation` を渡す。
    /// サーバが、自分と実行の文脈をプロセスに伝える変数を、この実装は決めない。この実装が持つのは、
    /// terminal の表示と shell の初期化の仕組みが使う変数（`TERM` など）である。
    fn spawn_runtime(
        &self,
        request: TerminalRuntimeSpawnRequest,
    ) -> Result<(), TerminalSurfaceGatewayError>;
    fn insert_surface(&self, surface: TerminalSurface);
    fn start_output_reader(
        &self,
        runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError>;
    fn snapshot(&self, runtime_generation: u64) -> Option<TerminalSurface>;
    fn with_output_order(&self, _runtime_generation: u64, visit: &mut dyn FnMut()) -> bool {
        visit();
        true
    }

    fn visit_snapshot(
        &self,
        runtime_generation: u64,
        visit: &mut dyn FnMut(TerminalSurface),
    ) -> bool {
        let mut found = false;
        self.with_output_order(runtime_generation, &mut || {
            if let Some(surface) = self.snapshot(runtime_generation) {
                visit(surface);
                found = true;
            }
        });
        found
    }

    fn select_kill_targets_by_worktree(&self, worktree_path: &str) -> Vec<u64>;
    fn remove_surface(&self, runtime_generation: u64) -> Option<TerminalSurface>;
    fn reserve_spawn_slot(
        &self,
        session_key: &str,
    ) -> Result<TerminalSurfaceSpawnReservation, TerminalSurfaceSpawnReservationError>;
    fn wait_for_spawn_resolution(&self, session_key: &str) -> Option<TerminalSurfaceSummary> {
        self.find_summary_by_session_key(session_key)
    }
    fn complete_spawn_slot(&self, reservation: &TerminalSurfaceSpawnReservation);
    fn rollback_spawn_slot(&self, reservation: &TerminalSurfaceSpawnReservation);
    fn activate_input_attachment(&self, session_key: &str, attachment_id: &str);
    fn deactivate_input_attachment(&self, session_key: &str, attachment_id: &str);
    fn write_attached(
        &self,
        session_key: &str,
        attachment_id: &str,
        sequence: u64,
        data: &str,
    ) -> Result<(), TerminalSurfaceGatewayError>;
    fn write(&self, session_key: &str, data: &str) -> Result<(), TerminalSurfaceGatewayError>;
    /// `text` を、Terminal の中のプログラムへ一つの貼り付けとして書き、Enter で確定する。
    ///
    /// 今のプロセスが貼り付けを受け付けていれば、すぐに書く。まだなら `text` を預かり、
    /// プロセスが貼り付けを受け付けた時点で書く。どちらも成功を返す。呼び出しは、書くまで待たない。
    /// 貼り付けを受け付けているかは、今のプロセスが、起動してから Terminal に知らせた内容で決まる。
    /// 前のプロセスが知らせた内容は使わない。
    /// 知らせた内容として使うのは、`TerminalSurfaceRegistry` が `text` を受け取った時点で、実装が
    /// `TerminalSurfaceRegistry` に反映し終えている出力までである。プロセスが出したが、まだ反映して
    /// いない出力は使わない。一度に読んだ出力の中で受け付けが切り替わったときは、その出力の末尾の
    /// 状態を反映する。
    /// 預かった `text` が複数あれば、預かった順に書く。書くのは、それぞれ 1 回である。
    /// 書く前にプロセスが終わったら、預かった `text` は捨てる。
    /// 預かった `text` を書くときに書き込みが失敗したら、その `text` は捨てる。書き直さない。
    /// 預かるか、いつ書くか、いつ捨てるかは、`TerminalSurfaceRegistry` が決める
    /// （`submit_paste`、`observe_paste_acceptance`、`mark_exited`、`remove`）。実装は、
    /// その型を持って、判断を委ねる。書く先は、その型が返した世代のプロセスだけである。
    /// Terminal Surface が無いときは `NotFound`、プロセスが終わっていて書き込めないときは
    /// `InvalidOperation` で失敗する。[`Self::write`] と同じである。どちらも、書き込み先のプロセスを
    /// `TerminalSurfaceRegistry::write_target` で決める。その Terminal Surface のプロセスへ
    /// すでに預かっている `text` があり、預かると本文の合計が上限を超えるときは、
    /// `InputUnavailable(HeldPasteCapacityExceeded)` で失敗する。上限は、プロセスごとに掛かる。
    /// 空の `text` は、書かず、預からず、成功を返す。Terminal Surface が無いときと、プロセスが
    /// 終わっているときの失敗は、空の `text` でも同じである。
    fn submit_paste(
        &self,
        session_key: &str,
        text: &str,
    ) -> Result<(), TerminalSurfaceGatewayError>;
    /// 寸法が変わらない resize は何もせず `Unchanged` を返す。
    fn resize(
        &self,
        session_key: &str,
        rows: u16,
        cols: u16,
    ) -> Result<TerminalResizeOutcome, TerminalSurfaceGatewayError>;
    fn request_runtime_stop(
        &self,
        runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError>;
    /// 出力を読み終えるのを待つ。プロセスが終わらなければ強制終了し、それでも終わらなければ失敗する。
    fn wait_runtime_output_drain(
        &self,
        _runtime_generation: u64,
    ) -> Result<(), TerminalSurfaceGatewayError> {
        Ok(())
    }
    fn remove_runtime(&self, runtime_generation: u64);
    fn flush_checkpoints(&self) -> Result<(), TerminalSurfaceGatewayError> {
        Ok(())
    }
    fn flush_checkpoint(
        &self,
        _session_key: &str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), crate::domain::failure::TechnicalFailure>>
                + Send
                + '_,
        >,
    > {
        Box::pin(async { Ok(()) })
    }
}
