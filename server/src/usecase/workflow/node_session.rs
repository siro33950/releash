use crate::domain::workflow::entities::workflow_execution::SessionContinuation;
use crate::domain::workflow::{
    NodeExecutionId, NodeSessionLaunch, PreparedNodeSession, WorkflowError,
};

/// 実行木の usecase が、Node の Session を用意して起動し、続きを渡し、止めるために呼ぶ口。
///
/// AgentSession の Usecase（`WorkflowNodeSessions`）を抽象化した trait である。外部世界への口ではなく、
/// adaptor は実装しない。trait にしているのは、実行木の usecase のテストが、AgentSession を起こさない
/// 実装に差し替えるためである。
///
/// AgentSession が受け付けなかったときは `WorkflowError::AgentSessionRejected` で失敗する。中身は、操作と
/// Session を示す文言である。記録先や接続の障害は、技術的な失敗で失敗する。技術的な失敗と保存の失敗は、
/// 種類と中身を保ったまま返す。
#[async_trait::async_trait]
pub trait NodeSessionService: Send + Sync {
    /// `launch` の Session を用意し、用意した AgentSession が自分と宛先を結び付けた値
    /// （`AgentSession::prepared_node_session`）を返す。用意した Session はまだ起動しない。
    ///
    /// AgentSession が用意を受け付けなかったときは `WorkflowError::AgentSessionRejected` で、
    /// 記録先や接続の障害は技術的な失敗で失敗する。
    async fn prepare(
        &self,
        launch: &NodeSessionLaunch,
    ) -> Result<PreparedNodeSession, WorkflowError>;

    /// 用意した Session `prepared` を、その宛先の NodeExecution の Session として起動する。
    ///
    /// 宛先が、AgentSession が用意されたときの NodeExecution でなければ、プロセスを起こさずに
    /// `WorkflowError::AgentSessionRejected` で失敗する。確かめるのは AgentSession である
    /// （`AgentSession::authorize_workflow_activation`）。
    /// 結果は、プロセスを起こせたかどうかである。プロセスを起こした後の後始末は、結果に含めない。
    /// 成功を返したときは、プロセスが起きている。
    /// AgentSession が起動を受け付けなかったときは `WorkflowError::AgentSessionRejected` で、
    /// 記録先や接続の障害は技術的な失敗で失敗する。
    async fn activate(&self, prepared: &PreparedNodeSession) -> Result<(), WorkflowError>;

    /// 用意したが NodeExecution に接続しなかった Session `prepared` の用意を取り消す。
    ///
    /// AgentSession が取り消しを受け付けなかったときは `WorkflowError::AgentSessionRejected` で、
    /// 記録先や接続の障害は技術的な失敗で失敗する。
    async fn rollback(&self, prepared: &PreparedNodeSession) -> Result<(), WorkflowError>;

    /// NodeExecution `node_execution_id` の Session `session_id` のプロセスを、同じ会話で起こす。
    ///
    /// プロセスが居るときは何もしない。provider は、Session の定義の model と権限で動く。
    /// 起こすプロセスは、Session をいま使っている NodeExecution の作業場所で動く。会話を引き継いだ
    /// NodeExecution では、前の呼び出しの作業場所ではなく、今回の呼び出しの作業場所である。
    /// Session をいま使っている NodeExecution が `node_execution_id` でないときは、プロセスを起こさずに
    /// `WorkflowError::AgentSessionRejected` で失敗する。確かめるのは AgentSession である
    /// （`AgentSession::workflow_process_action`）。
    /// AgentSession が再開を受け付けなかったとき、provider が会話を再開しなかったときは
    /// `WorkflowError::AgentSessionRejected` で、記録先や接続の障害は技術的な失敗で失敗する。
    /// プロセスが居るかどうかを確かめられないと観測したときは、AgentSession が受け付けないので、
    /// `WorkflowError::AgentSessionRejected` で失敗する。プロセスが居るかを読むこと自体の失敗は、技術的な失敗である。
    async fn resume(
        &self,
        session_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError>;

    /// 続きの指示 `continuation` の宛先の Session のプロセスを同じ会話で起こしてから、指示を渡す。
    ///
    /// Session が同じ続きの指示をすでに受け付けているとき（`AgentSession::has_admitted_continuation`）は、
    /// プロセスを起こさず、指示も書き込まずに成功を返す。受け付けを記録した後、実行木がそれを記録する前に
    /// サーバが止まったときが、これに当たる。渡す入力が無いのに、プロセスを起こさないためである。
    /// それ以外は、指示の対象の NodeExecution を名指しして、プロセスを起こす（[`Self::resume`] と同じ手順と
    /// 失敗）。プロセスが居れば、起こさない。
    /// 宛先の Session、指示の対象、指示の本文は、実行木が 1 つの値にして作る（`SessionContinuation`）。
    /// 指示の対象の NodeExecution は `continuation.node_execution_id()` である。Session をいま使っている
    /// NodeExecution が対象でないときは、受け付けを記録せず、指示も書き込まずに
    /// `WorkflowError::AgentSessionRejected` で失敗する。
    /// 確かめるのは、受け付けを記録する AgentSession の操作（`AgentSession::admit_continuation`）で、
    /// 対象と受け付けの識別子を、同じ値から導く。Session は、続きの指示ごとに受け付けを
    /// 記録してから指示を書き込む。受け付けの識別子は `SessionContinuation::request_id` が作る。
    /// 書き込んだ指示は、provider の画面が入力を受け付けていればすぐに、まだなら受け付けた時点で、
    /// 会話に入力される。プロセスを起こした直後でも、利用者が起こした直後のプロセスでも同じである。
    /// 同じ続きの指示の再送では、指示をもう一度は書き込まずに成功を返す。
    /// 指示の書き込みに失敗して届いたかどうか分からないときも、成功を返す。
    /// 指示が空のとき、Session が見つからないとき、Session が workflow の指示を受け付けない
    /// 状態のときは `WorkflowError::AgentSessionRejected` で、受け付けを記録できないときは
    /// 技術的な失敗で失敗する。
    async fn dispatch_continuation(
        &self,
        continuation: &SessionContinuation,
    ) -> Result<(), WorkflowError>;

    /// Session `session_id` に、再開できる会話が残っているか。
    ///
    /// 答えるのは、Session が見つかったときだけである。Session が見つからないときは
    /// `WorkflowError::AgentSessionRejected` で失敗する。会話が残っていないこととは区別する。
    /// AgentSession が読み取りを受け付けなかったときは `WorkflowError::AgentSessionRejected` で、
    /// 記録先や接続の障害は技術的な失敗で失敗する。
    async fn has_recoverable_conversation(&self, session_id: &str) -> Result<bool, WorkflowError>;

    /// Session `session_id` を、会話を残して止める。
    ///
    /// `node_execution_id` は、その Session をいま使っている NodeExecution である。
    /// 完了した NodeExecution の Session を止めるときに使う。会話を引き継ぐ呼び出しの作業場所が相手と違い、
    /// 相手の作業場所でプロセスが居るかもしれないとき（`InheritedSessionStart::Displaced`）も、相手の
    /// NodeExecution を名指しして、同じ操作で止める。プロセスが居なければ、何も止めずに成功を返す。
    /// 成功は、止める操作を受け付けたことを表す。プロセスが居ないことは、呼び出し元が、止めた後に
    /// プロセスが居るかを読み直して確かめる。
    ///
    /// AgentSession が停止を受け付けなかったときは `WorkflowError::AgentSessionRejected` で、
    /// 記録先や接続の障害は技術的な失敗で失敗する。
    async fn stop(
        &self,
        session_id: &str,
        node_execution_id: &NodeExecutionId,
    ) -> Result<(), WorkflowError>;
}
