use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::provider_lifecycle::{ActivitySource, ProviderKind};
use crate::domain::terminal_surface::entities::TerminalProgramStatuses;
use crate::domain::terminal_surface::TerminalProgramStatusesVersion;
use crate::domain::workflow::ReceivedProviderStop;

/// 1 つの AgentSession で、provider が Terminal に知らせている状態の記録のうち、活動に反映し終えた版。
///
/// 記録の 1 つの版を活動に反映するのは、1 回だけである。反映するか（[`Self::reflect`]）は、覚えた版と、
/// 読んだ記録の版から、この型だけが決める。
/// 反映しないと決めた版も、反映し終えた版に数える。活動を Terminal の記録で決めない provider の
/// Session では、どの版も反映しないと決まる。その版を覚えるので、同じ版を読み直しても、AgentSession を
/// 読まずに済む。
/// 1 回だけにするのは、活動を決めるものが、Terminal の記録のほかにもあるからである。Stop の受領は、
/// 活動を指示待ちにする（`SessionActivity::after_fact`）。Stop の後、provider が次に状態を知らせるまで、
/// Terminal の記録は Stop の前のままである。反映し終えた版をもう一度反映すると、Stop が指示待ちにした
/// 活動を、Stop より前に知らせた状態の活動に戻してしまう。
/// Stop を受領したら、Stop を記録する前に読んだ記録の版も、反映し終えた版にする（[`Self::stop_received`]）。
/// その版までに知らせた状態に代わって、Stop が活動を決めるからである。
/// 覚えた版は保存しない。サーバが再起動すると無くなる。Terminal のプロセスと記録も、サーバの再起動で
/// 無くなる。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReflectedProgramStatuses {
    version: Option<TerminalProgramStatusesVersion>,
}

impl ReflectedProgramStatuses {
    /// Terminal の記録の版 `version` が、まだ反映し終えていない版か。
    ///
    /// 次のどちらかなら false を返す。
    /// - プロセスがまだ 1 件も知らせていない記録の版である（`TerminalProgramStatusesVersion::has_changed` が
    ///   false）。起こしたばかりのプロセスの Session は、プロセスが状態を知らせるまで、前の活動を保つ。
    /// - `version` が、反映し終えた版と同じである。
    ///
    /// false の版の記録は、[`Self::reflect`] に渡しても反映されない。呼び出し側は、false なら、記録の
    /// 本体も AgentSession も読まずに済ませられる。
    pub fn awaits(&self, version: TerminalProgramStatusesVersion) -> bool {
        version.has_changed() && self.version != Some(version)
    }

    /// provider が `provider` の AgentSession の Terminal の記録 `statuses` を、活動に反映する。
    ///
    /// 次の順に決める。
    /// 1. `statuses` の版が、まだ反映し終えていない版（[`Self::awaits`]）でなければ、何も変えずに None を
    ///    返す。
    /// 2. 反映し終えた版を、`statuses` の版に替える。
    /// 3. `provider` の活動の決め方（`ProviderKind::activity_source`）が `HookNotification` なら、None を
    ///    返す。その provider の Session の活動は、Terminal に知らせた状態では変えない。記録する活動は
    ///    無いが、その版は反映し終えた版になる。
    /// 4. それ以外は、記録する活動（`AgentSessionActivity::reported_by`）を返す。
    ///
    /// 決めることと、版を替えることは、この 1 つの操作で行う。活動を返したのに版が替わっていない値は、
    /// 作れない。
    /// 呼び出し側は、この操作を値の複製に対して行う。活動が返ったら、その活動を記録し終えてから、元の値を
    /// 複製に替える。活動の記録に失敗したら、複製を捨てる。元の値は変わらず、同じ記録をもう一度反映できる。
    /// None が返ったら、記録する活動は無いので、そのまま元の値を複製に替える。
    pub fn reflect(
        &mut self,
        provider: ProviderKind,
        statuses: &TerminalProgramStatuses,
    ) -> Option<AgentSessionActivity> {
        if !self.awaits(statuses.version()) {
            return None;
        }
        self.version = Some(statuses.version());
        match provider.activity_source() {
            ActivitySource::HookNotification => None,
            ActivitySource::ProgramStatus => Some(AgentSessionActivity::reported_by(statuses)),
        }
    }

    /// AgentSession が Stop `stop` を受領した。Stop を記録する前に読んだ Terminal の記録
    /// `statuses_before_stop` の版を、反映し終えた版にする。
    ///
    /// その版を Stop の後で読み直しても、[`Self::reflect`] は反映しない。Stop が指示待ちにした活動は、
    /// provider が次に状態を知らせるまで変わらない。Stop を記録した後に変わった記録は、版が違うので、
    /// 反映する。
    /// `stop` は、実行木が Stop を受け付けたときにだけ在る値である。実行木が Stop を受け付けなかった
    /// ときは、この操作を行えない。まだ活動に反映していない状態は、後で反映される。
    pub fn stop_received(
        &mut self,
        _stop: &ReceivedProviderStop,
        statuses_before_stop: &TerminalProgramStatuses,
    ) {
        self.version = Some(statuses_before_stop.version());
    }
}

#[cfg(test)]
#[path = "reflected_program_statuses_test.rs"]
mod reflected_program_statuses_tests;
