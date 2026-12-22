use std::collections::HashMap;

use super::agent_session::{AgentSessionAvailability, AgentSessionLifecycleEvent};

/// AgentSession を使える状態にする手順が、したこと。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionOpenOutcome {
    /// プロセスが居たので、そのまま使う。
    Attached,
    /// 同じ会話でプロセスを起こした。
    Resumed,
    /// 実行木が、AgentSession をいま使っている NodeExecution を、新しい attempt に置き換えて、
    /// 新しい attempt の起動を終えた。実行木は、起動の失敗を記録していない。
    /// 開いた AgentSession のプロセスは起こしていない。
    Restarted,
    /// アーカイブから戻した。プロセスは起こしていない。
    Restored,
    /// AgentSession が無いので、何もしなかった。
    Absent,
    /// provider の会話が記録されていない単独の AgentSession を、取り除いた。
    GarbageCollected,
}

/// AgentSession を使える状態にできなかった理由。
///
/// 使える状態にする手順が、失敗として返す。試みの記録は、できずに終わった記録の理由として持つ。
/// `E` は、手順が挙げた失敗である。業務の失敗か、技術的な失敗かは、`E` が区別する。
/// domain は、`E` の中身を判断に使わない。手順が新しい attempt に置き換えたかは、`E` ではなく、
/// この型の値が区別する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionOpenFailure<E> {
    /// アーカイブされているので、何もしなかった。
    Archived,
    /// プロセスが居るかを確かめられないので、何もしなかった。
    Indeterminate,
    /// 新しい attempt に置き換えたが、後を継ぐ Session は起動していない。持つのは、手順が挙げた失敗である。
    /// 手順が、新しい attempt の起動を終えたと答えた（[`AgentSessionOpenOutcome::Restarted`]）のに、後を継ぐ
    /// Session が起動していないときは、失敗を持たない。
    SuccessorNotStarted(Option<E>),
    /// 新しい attempt に置き換えずに、手順が失敗した。
    Procedure(E),
}

impl<E> AgentSessionOpenFailure<E> {
    /// 手順が挙げた失敗を返す。手順が何もしなかったとき（`Archived`、`Indeterminate`）と、失敗を持たない
    /// `SuccessorNotStarted` では、None を返す。
    pub fn procedure_failure(&self) -> Option<&E> {
        match self {
            Self::Archived | Self::Indeterminate | Self::SuccessorNotStarted(None) => None,
            Self::SuccessorNotStarted(Some(failure)) | Self::Procedure(failure) => Some(failure),
        }
    }
}

/// AgentSession を、利用者が使えるか。
///
/// プロセスが居るか（[`AgentSessionAvailability`]）に、サーバが AgentSession を使える状態にする試みの
/// 記録を重ねた値である。決めるのは [`AgentSessionOpenings::access`] だけである。
/// `Opening`、`Unopened`、`Failed` は、プロセスが居ると確かめられていないときの値である。プロセスが
/// 居ないときと、居るかを確かめられないときの、どちらも含む。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentSessionAccess<E> {
    /// プロセスが居て、使える。
    Ready,
    /// プロセスが居ると確かめられておらず、サーバが、使える状態にする試みを始めていて、その試みが
    /// 終わっていない。
    Opening,
    /// プロセスが居ると確かめられておらず、試みが走っておらず、できなかったという記録も無い。
    Unopened,
    /// プロセスが居ると確かめられておらず、サーバが、使える状態にできなかった。
    Failed(AgentSessionOpenFailure<E>),
    /// アーカイブされている。サーバは、使える状態にしない。
    Archived,
}

/// AgentSession を使える状態にする、1 回の試み。
///
/// NodeExecution の attempt とは別のものである。新しい attempt を作るのは、試みが走らせる手順が取り得る
/// 結末の 1 つである（[`AgentSessionOpenOutcome::Restarted`]）。
/// 作るのは、試みを始めると決めた [`AgentSessionOpenings::begin`] だけである。試みを取り消す操作と、
/// 結末を記録する操作は、この値で、どの試みのことかを受け取る。同じ AgentSession の別の試みの結末を、
/// 取り違えて記録しないためである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionOpeningTrial {
    agent_session_id: String,
    serial: u64,
}

impl AgentSessionOpeningTrial {
    /// 使える状態にする AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        &self.agent_session_id
    }
}

/// 試みの結末を記録するときに、記録が呼び出し元に渡した、預かっていた停止の事実。
///
/// 作るのは [`AgentSessionOpenings::conclude`] だけである。呼び出し元は、事実を、預かったために渡さなかった
/// 先へ渡し、渡せたかを、この値とともに記録に返す（[`AgentSessionOpenings::settle_withheld_exit`]）。
/// 返すまで、記録は、試みを、使える状態にして終わったと扱わない。
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionWithheldExit {
    trial: AgentSessionOpeningTrial,
    exit: AgentSessionLifecycleEvent,
}

impl AgentSessionWithheldExit {
    /// 停止した AgentSession の ID。
    pub fn agent_session_id(&self) -> &str {
        self.trial.agent_session_id()
    }

    /// 預かっていた停止の事実。
    pub fn exit(&self) -> &AgentSessionLifecycleEvent {
        &self.exit
    }
}

/// AgentSession を使える状態にする試みの、記録の今。
#[derive(Debug, Clone, PartialEq, Eq)]
enum AgentSessionOpening<E> {
    /// 試みを始めると決めたが、まだ走らせていない。
    Begun {
        /// 始めた試みの通し番号（[`AgentSessionOpeningTrial`]）。
        serial: u64,
        /// 試みを始めたときに在った、できずに終わった記録の理由。試みを取り消すときに、記録を戻す。
        /// 停止の事実が来たら、消す（[`AgentSessionOpenings::observe`]）。
        replaced_failure: Option<AgentSessionOpenFailure<E>>,
    },
    /// 試みが走っている。
    Running {
        /// 走っている試みの通し番号（[`AgentSessionOpeningTrial`]）。
        serial: u64,
        /// 試みが走っているあいだに記録された停止の事実。試みの結末まで預かる。
        withheld_exit: Option<AgentSessionLifecycleEvent>,
    },
    /// 試みの手順は、使える状態にして戻った。預かっていた停止の事実を呼び出し元に渡していて、渡せたかを
    /// 待っている。
    Settling {
        /// 手順が戻った試みの通し番号（[`AgentSessionOpeningTrial`]）。
        serial: u64,
    },
    /// 試みは、使える状態にできずに終わった。
    Failed(AgentSessionOpenFailure<E>),
}

/// サーバが AgentSession を使える状態にする試みの記録。
///
/// AgentSession ごとに、試みを始めたか、試みが走っているか、預かっていた停止の事実を渡せたかを待って
/// いるか、できずに終わったかを持つ。使える状態になった AgentSession と、試みを始めていない AgentSession は、
/// 記録を持たない。
/// 記録は、試みを始めてよいか（[`Self::begin`]）と、利用者が使えるか（[`Self::access`]）を決める。
/// 試みが走っているあいだに AgentSession に起きた事実（[`Self::observe`]）と、後を継ぐ Session の起動
/// （[`Self::successor_started`]）も、記録が受け取り、試みの結末（[`Self::conclude`]）に使う。
/// 試みを走らせる側は、記録を別に持たない。
/// 記録は保存しない。サーバが再起動すると、記録は無くなる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionOpenings<E> {
    openings: HashMap<String, AgentSessionOpening<E>>,
    /// 次に始める試みの通し番号。
    next_serial: u64,
}

impl<E> Default for AgentSessionOpenings<E> {
    fn default() -> Self {
        Self {
            openings: HashMap::new(),
            next_serial: 0,
        }
    }
}

impl<E: Clone> AgentSessionOpenings<E> {
    /// AgentSession `agent_session_id` を使える状態にする試みを、始めるかを決める。
    ///
    /// 始めると決めたら、試みを始めたと記録して、その試みを返す。呼び出し元は、試みを走らせる
    /// （[`Self::start`]）か、走らせずに取り消す（[`Self::abandon`]）。
    /// 始めないのは、始めた試みが終わっていないとき（走らせる前か、走っているか、預かっていた停止の事実を
    /// 渡せたかを待っている）だけである。そのときは None を返す。できずに終わった記録がある AgentSession では、その記録を、始めた試みの記録に替えて、
    /// 始める。替えた記録の理由は、試みを取り消すときのために、始めた試みの記録が持つ。
    /// プロセスが居る AgentSession、アーカイブされた AgentSession、無い AgentSession でも始める。その試みは、
    /// 何もせずに終わる（[`AgentSessionOpenOutcome::Attached`]、[`AgentSessionOpenFailure::Archived`]、
    /// [`AgentSessionOpenOutcome::Absent`]）。
    #[must_use]
    pub fn begin(&mut self, agent_session_id: &str) -> Option<AgentSessionOpeningTrial> {
        let replaced_failure = match self.openings.get(agent_session_id) {
            Some(AgentSessionOpening::Failed(reason)) => Some(reason.clone()),
            Some(_) => return None,
            None => None,
        };
        let serial = self.next_serial;
        self.next_serial += 1;
        self.openings.insert(
            agent_session_id.into(),
            AgentSessionOpening::Begun {
                serial,
                replaced_failure,
            },
        );
        Some(AgentSessionOpeningTrial {
            agent_session_id: agent_session_id.into(),
            serial,
        })
    }

    /// 始めた試み `trial` を、走らせずに取り消す。
    ///
    /// 記録が、`trial` を走らせる前の記録なら、[`Self::begin`] が試みを始める前に戻す。できずに終わった
    /// 記録を替えて始めた試みなら、その記録に戻す。記録が無かったなら、記録を消す。
    /// そうでなければ、何も変えない。走っている試みは、取り消せない。
    /// 走らせる前の試みは、停止の事実を預からない（[`Self::observe`]）ので、取り消しで失う事実は無い。
    pub fn abandon(&mut self, trial: &AgentSessionOpeningTrial) {
        let id = trial.agent_session_id();
        if let Some(AgentSessionOpening::Begun {
            serial,
            replaced_failure,
        }) = self.openings.get_mut(id)
        {
            if *serial != trial.serial {
                return;
            }
            if let Some(reason) = replaced_failure.take() {
                self.openings
                    .insert(id.into(), AgentSessionOpening::Failed(reason));
            } else {
                self.forget(id);
            }
        }
    }

    /// 始めた試み `trial` を、走らせてよいかを決める。
    ///
    /// 記録が、`trial` を走らせる前の記録なら、`trial` が走っている記録に替えて、true を返す。呼び出し元は、
    /// 手順を走らせて、結末を記録する（[`Self::conclude`]）。手順が、結末を記録する前に失敗で終わるときは、
    /// その失敗を記録する（[`Self::fail`]）。
    /// そうでなければ、何も変えずに false を返す。`trial` は、AgentSession が動き出したか
    /// （[`Self::observe`]）、後を継ぐ Session が起動したか（[`Self::successor_started`]）、AgentSession が
    /// 取り除かれた（[`Self::forget`]）ことで、既に終わっている。呼び出し元は、手順を走らせない。
    #[must_use]
    pub fn start(&mut self, trial: &AgentSessionOpeningTrial) -> bool {
        let Some(record) = self.openings.get_mut(trial.agent_session_id()) else {
            return false;
        };
        if !matches!(record, AgentSessionOpening::Begun { serial, .. } if *serial == trial.serial) {
            return false;
        }
        *record = AgentSessionOpening::Running {
            serial: trial.serial,
            withheld_exit: None,
        };
        true
    }

    /// AgentSession `agent_session_id` に起きた事実 `events` を記録に反映し、呼び出し元がほかへ渡す事実を返す。
    ///
    /// - 再開の事実（[`AgentSessionLifecycleEvent::Resumed`]）では、記録を消す。プロセスが動き出したので、
    ///   始めた試みは、使える状態にして終わった。できずに終わった記録は、AgentSession の今を表さない。
    ///   走っている試みが預かっていた停止の事実は、記録とともに捨てる。その試みの結末が後から届いても、
    ///   記録は変わらない（[`Self::conclude`]）。
    /// - 停止の事実（[`AgentSessionLifecycleEvent::ProcessExited`]）は、試みが走っていれば、預かる。試みが
    ///   走らせる手順は、新しい attempt への置き換えで停止を記録するので、AgentSession が止まったままに
    ///   なるかは、試みの結末まで決まらない。預かった事実は、結末を記録するときに返す
    ///   （[`Self::conclude`]）。呼び出し元は、手順が置き換えで始めた停止を、結末を記録する前に、
    ///   ここへ届ける。
    ///   預かるのは、試みが走っているあいだだけである。そのほかの記録では、停止の事実は、預からずに返す。
    ///   できずに終わった記録が在れば、その記録を消す。プロセスが居る AgentSession でも、試みは失敗で
    ///   終わり得るので、できずに終わった記録が、後の停止の事実を止めてはならない。止まった後では、
    ///   その理由は、AgentSession の今を表さない。走らせる前の試みが、できずに終わった記録を替えて
    ///   始めた試みなら、試みを取り消すときに戻す理由（[`Self::abandon`]）を消す。
    ///   預かっていた停止の事実を渡せたかを待つ記録は、変えない。試みの手順は、既に戻っている。
    /// - そのほかの事実と、記録が無い AgentSession では、何も変えない。
    ///
    /// 返すのは、`events` から、預かった事実を除いたものである。順序は変えない。
    #[must_use]
    pub fn observe(
        &mut self,
        agent_session_id: &str,
        events: &[AgentSessionLifecycleEvent],
    ) -> Vec<AgentSessionLifecycleEvent> {
        let mut forwarded = Vec::new();
        for event in events {
            match event {
                AgentSessionLifecycleEvent::Resumed => self.forget(agent_session_id),
                AgentSessionLifecycleEvent::ProcessExited { .. } => {
                    match self.openings.get_mut(agent_session_id) {
                        Some(AgentSessionOpening::Running { withheld_exit, .. }) => {
                            *withheld_exit = Some(event.clone());
                            continue;
                        }
                        Some(AgentSessionOpening::Begun {
                            replaced_failure, ..
                        }) => *replaced_failure = None,
                        Some(AgentSessionOpening::Failed(_)) => self.forget(agent_session_id),
                        _ => {}
                    }
                }
                _ => {}
            }
            forwarded.push(event.clone());
        }
        forwarded
    }

    /// AgentSession `candidates` のうち、記録が在るものを返す。順序は変えない。
    ///
    /// `candidates` は、起動する Session が後を継いだ attempt の Session である。
    #[must_use]
    pub fn predecessors(&self, candidates: &[String]) -> Vec<String> {
        candidates
            .iter()
            .filter(|id| self.openings.contains_key(*id))
            .cloned()
            .collect()
    }

    /// AgentSession `predecessors` の後を継ぐ Session が起動したことを、記録に反映する。
    ///
    /// `predecessors` の記録を消す。始めた試みは、走らせる前でも、走っていても、預かっていた停止の事実を
    /// 渡せたかを待っていても、使える状態にして終わった。預かっていた停止の事実は、捨てる。その試みの結末が
    /// 後から届いても、記録は変わらない（[`Self::conclude`]）。できずに終わった記録も消す。後を継ぐ Session が
    /// 起動したので、その理由は、今を表さない。
    /// `predecessors` に挙げた AgentSession の記録は、挙げるものを選んだ（[`Self::predecessors`]）後に
    /// 始め直された試みの記録でも消す。後を継ぐ Session が起動した AgentSession は、新しい attempt に
    /// 置き換えられていて、使える状態にする対象ではない。
    /// 選んだときに記録が無かった AgentSession は、`predecessors` に入らない。その AgentSession で、選んだ後に
    /// 始まった試みは、後を継ぐ Session が起動した後に始まった試みと同じに扱う。記録は変えず、試みは、
    /// 手順の結末で終わる。
    pub fn successor_started(&mut self, predecessors: &[String]) {
        for id in predecessors {
            self.forget(id);
        }
    }

    /// 試み `trial` の手順の結末 `result` を記録する。
    ///
    /// 記録が、`trial` が走っている記録でなければ、何も変えずに None を返す。`trial` は、AgentSession が
    /// 動き出したか（[`Self::observe`]）、後を継ぐ Session が起動したか（[`Self::successor_started`]）、
    /// AgentSession が取り除かれた（[`Self::forget`]）ことで、既に終わっている。その後に始まった別の試みの
    /// 記録は、変えない。
    ///
    /// - 手順が新しい attempt に置き換えたのに、後を継ぐ Session が起動していないときは、理由
    ///   [`AgentSessionOpenFailure::SuccessorNotStarted`] で、できなかったと記録する。手順が、その理由の
    ///   失敗を返したときと、[`AgentSessionOpenOutcome::Restarted`] を返したときである。`Restarted` を
    ///   返したときの理由は、失敗を持たない。後を継ぐ Session が起動していれば、`trial` の記録は既に無い。
    ///   預かっていた停止の事実は、捨てて、None を返す。置き換えは、置き換えた AgentSession を止める。
    ///   置き換えるのは、プロセスが居ない AgentSession だけなので、預かっていたのは、その停止である。
    ///   AgentSession のタブは、理由を出すために残す。
    /// - そのほかの結末で、停止の事実を預かっていれば、結末が失敗でも、できなかったと記録しない。手順は
    ///   置き換えていないので、預かっていたのは、手順に伴わない停止である。動いていたプロセスが終わったか、
    ///   workflow が AgentSession を止めた。記録を、その事実を渡せたかを待つ記録に替えて、事実を返す。
    ///   呼び出し元は、事実を渡し、渡せたかを記録に返す（[`Self::settle_withheld_exit`]）。
    /// - そのほかの結末で、停止の事実を預かっていなければ、失敗は、その理由で、できなかったと記録する。
    ///   失敗でなければ、記録を消す。どちらも None を返す。
    #[must_use]
    pub fn conclude(
        &mut self,
        trial: &AgentSessionOpeningTrial,
        result: Result<AgentSessionOpenOutcome, AgentSessionOpenFailure<E>>,
    ) -> Option<AgentSessionWithheldExit> {
        let id = trial.agent_session_id();
        let record = self.openings.get_mut(id)?;
        let AgentSessionOpening::Running {
            serial,
            withheld_exit,
        } = record
        else {
            return None;
        };
        if *serial != trial.serial {
            return None;
        }
        match result {
            Ok(AgentSessionOpenOutcome::Restarted) => {
                *record =
                    AgentSessionOpening::Failed(AgentSessionOpenFailure::SuccessorNotStarted(None))
            }
            Err(reason @ AgentSessionOpenFailure::SuccessorNotStarted(_)) => {
                *record = AgentSessionOpening::Failed(reason)
            }
            other => {
                if let Some(exit) = withheld_exit.take() {
                    *record = AgentSessionOpening::Settling {
                        serial: trial.serial,
                    };
                    return Some(AgentSessionWithheldExit {
                        trial: trial.clone(),
                        exit,
                    });
                }
                match other {
                    Err(reason) => *record = AgentSessionOpening::Failed(reason),
                    Ok(_) => self.forget(id),
                }
            }
        }
        None
    }

    /// [`Self::conclude`] が返した事実 `withheld` を、渡せたか `delivered` を記録する。
    ///
    /// 記録が、`withheld` の試みの、渡せたかを待つ記録でなければ、何も変えない。その試みは、[`Self::conclude`]
    /// が挙げる 3 つのことか、[`Self::fail`] で、既に終わっている。
    /// 渡せたなら、記録を消す。試みは、使える状態にして終わった。
    /// 渡せなかったなら、その失敗を理由 [`AgentSessionOpenFailure::Procedure`] にして、できなかったと記録する。
    pub fn settle_withheld_exit(
        &mut self,
        withheld: AgentSessionWithheldExit,
        delivered: Result<(), E>,
    ) {
        let id = withheld.agent_session_id();
        if matches!(
            self.openings.get(id),
            Some(AgentSessionOpening::Settling { serial }) if *serial == withheld.trial.serial
        ) {
            match delivered {
                Ok(()) => self.forget(id),
                Err(error) => self.fail(&withheld.trial, error),
            }
        }
    }

    /// 試み `trial` の手順が、失敗 `failure` で終わったことを記録する。
    ///
    /// 記録が、`trial` が走っている記録か、`trial` の、預かっていた停止の事実を渡せたかを待つ記録なら、
    /// `failure` を理由 [`AgentSessionOpenFailure::Procedure`] にして、できなかったと記録する。預かっていた
    /// 事実は、捨てる。
    /// そうでなければ、何も変えない。結末を記録し終えた試みで呼んでも、何も変わらない。
    /// 手順の結末を受け取る [`Self::conclude`] と違い、渡せたかを待つ記録も終わらせる。走らせた試みの記録を、
    /// 終わらないまま残さないために、呼び出し元は、手順が結末を記録せずに終わるときに、これを呼ぶ。
    pub fn fail(&mut self, trial: &AgentSessionOpeningTrial, failure: E) {
        let id = trial.agent_session_id();
        if matches!(
            self.openings.get(id),
            Some(AgentSessionOpening::Running { serial, .. } | AgentSessionOpening::Settling { serial })
                if *serial == trial.serial
        ) {
            self.openings.insert(
                id.into(),
                AgentSessionOpening::Failed(AgentSessionOpenFailure::Procedure(failure)),
            );
        }
    }

    /// 取り除かれた AgentSession `agent_session_id` の記録を消す。
    pub fn forget(&mut self, agent_session_id: &str) {
        self.openings.remove(agent_session_id);
    }

    /// AgentSession `agent_session_id` を、利用者が使えるかを決める。
    ///
    /// `availability` が `Archived` なら `Archived`、`Open` なら、記録に関わらず `Ready` である。
    /// `Paused` と `Indeterminate` では、できずに終わった記録があれば、その理由を入れた `Failed`、
    /// 始めた試みが終わっていなければ（走らせる前か、走っているか、預かっていた停止の事実を渡せたかを
    /// 待っている）`Opening`、記録が無ければ `Unopened` である。
    /// 試みが終わるまでに、プロセスが居るかを確かめられない状態を経ても、`Opening` のままである。
    /// アーカイブされていたために、できずに終わった記録（[`AgentSessionOpenFailure::Archived`]）は、
    /// アーカイブされているあいだは `Archived` に隠れる。アーカイブから戻って、プロセスが居なければ、
    /// `Failed` になる。記録が在るあいだは、次の試みが始まるまで、サーバは、使える状態にしないためである。
    pub fn access(
        &self,
        agent_session_id: &str,
        availability: AgentSessionAvailability,
    ) -> AgentSessionAccess<E> {
        match availability {
            AgentSessionAvailability::Archived => AgentSessionAccess::Archived,
            AgentSessionAvailability::Open => AgentSessionAccess::Ready,
            AgentSessionAvailability::Paused | AgentSessionAvailability::Indeterminate => {
                match self.openings.get(agent_session_id) {
                    Some(AgentSessionOpening::Failed(reason)) => {
                        AgentSessionAccess::Failed(reason.clone())
                    }
                    Some(_) => AgentSessionAccess::Opening,
                    None => AgentSessionAccess::Unopened,
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "agent_session_openings_test.rs"]
mod agent_session_openings_tests;
