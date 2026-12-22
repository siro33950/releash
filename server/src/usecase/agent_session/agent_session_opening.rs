use std::sync::Arc;

use crate::domain::agent_session::aggregates::{
    AgentSessionAccess, AgentSessionAvailability, AgentSessionOpeningTrial,
};
use crate::usecase::state_subscription::{StateChangeSource, StateSubscriptionUsecase};

use super::{AgentSessionLifecycleUsecase, AgentSessionLifecycleUsecaseError, AgentSessionUsecase};

/// Session の配信の購読を受けて、AgentSession を使える状態にする。
///
/// client は、使える状態にすることを求めない。購読が始まると、サーバが自分で試みを始める。
/// 試みを始めるか、結末が何か、利用者が使えるかは、試みの記録（`AgentSessionOpenings`）が決める。
/// 記録は `AgentSessionUsecase` が持ち、`AgentSessionUsecase` だけが変える。Session に起きた事実と、
/// 後を継ぐ Session の起動も、記録に反映するためである。
/// 試みは、購読の開始を待たせずに、裏で走らせる。試みが終わると、その Session の配信を読み直させる。
#[derive(Clone)]
pub struct AgentSessionOpeningUsecase {
    identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
    sessions: Arc<AgentSessionUsecase>,
    lifecycle: Arc<AgentSessionLifecycleUsecase>,
    subscriptions: StateSubscriptionUsecase,
}

impl AgentSessionOpeningUsecase {
    pub fn new(
        identities: Arc<dyn crate::domain::identity::IdentityIssuer>,
        sessions: Arc<AgentSessionUsecase>,
        lifecycle: Arc<AgentSessionLifecycleUsecase>,
        subscriptions: StateSubscriptionUsecase,
    ) -> Self {
        Self {
            identities,
            sessions,
            lifecycle,
            subscriptions,
        }
    }

    /// AgentSession `agent_session_id` の配信の購読が始まるときに、使える状態にする試みを始めるかを決める。
    ///
    /// 始めるかは、試みの記録が決める（`AgentSessionUsecase::begin_opening`）。始めると決まったら、始めた試みを
    /// 返す。試みは、まだ走らせない。呼び出し元は、購読を登録できたら、そのことを知らせる
    /// （[`BegunAgentSessionOpening::registered`]）。知らせずに手放すと、試みは取り消される。
    /// 呼ぶのは、購読の最初の読み取りより前である（`StateSubscriptionUsecase::start_subscription`）。
    /// 最初に配信する値が、できずに終わった前回の試みではなく、始めた試みを表すようにするためである。
    /// 始めた試みを表す値を読んで配信するのは、呼び出し元である。ここでは、配信を読み直させない。
    /// できずに終わった AgentSession でも、購読が始まるたびに、試みを始め直す。「開き直す」と、client の
    /// つなぎ直しと、タブの表示のし直しは、購読の始め直しである。
    #[must_use]
    pub fn begin(&self, agent_session_id: &str) -> Option<BegunAgentSessionOpening> {
        let trial = self.sessions.begin_opening(agent_session_id)?;
        Some(BegunAgentSessionOpening {
            opening: self.clone(),
            trial: Some(trial),
        })
    }

    /// 始めた試み `trial` を、走らせずに取り消し（`AgentSessionUsecase::abandon_opening`）、その Session の
    /// 配信を読み直させる。
    fn abandon(&self, trial: &AgentSessionOpeningTrial) {
        self.sessions.abandon_opening(trial);
        self.subscriptions.notify(StateChangeSource::SessionOpening(
            trial.agent_session_id().into(),
        ));
    }

    /// AgentSession `agent_session_id` を、利用者が使えるかを返す（`AgentSessionUsecase::opening_access`）。
    pub fn access(
        &self,
        agent_session_id: &str,
        availability: AgentSessionAvailability,
    ) -> AgentSessionAccess<AgentSessionLifecycleUsecaseError> {
        self.sessions.opening_access(agent_session_id, availability)
    }

    /// 走っている試み `running` の手順を走らせ、結末を記録させる
    /// （`AgentSessionUsecase::conclude_opening`）。
    ///
    /// 手順は `AgentSessionLifecycleUsecase::open` である。新しい attempt ができたときは、新しい attempt の
    /// 起動が、自動の再試行を含めて終わるまで、手順は戻らない。そのあいだ、記録は、試みが走っているままで
    /// ある。手順に、期限は掛けない。
    async fn open(&self, running: RunningAgentSessionOpening) {
        let caller_request_id = format!("agent-session-opening-{}", self.identities.issue());
        let session_id = running.trial.agent_session_id();
        let result = crate::common::telemetry::warn_on_failure(
            self.lifecycle.open(session_id, &caller_request_id),
            "Opening AgentSession",
            session_id,
            |failure| failure.procedure_failure().is_some(),
        )
        .await;
        self.sessions.conclude_opening(&running.trial, result).await;
    }
}

/// 走っている試み。作るのは、試みを走らせると記録した [`BegunAgentSessionOpening::run`] である。
///
/// 手放すときに、試みの手順が失敗で終わったと記録し（`AgentSessionUsecase::fail_opening`）、その Session の
/// 配信を読み直させる。結末を記録し終えた試みでは、記録は変わらない。
/// 手順が、結末を記録せずに終わったとき（panic と、走り始める前を含む、タスクの打ち切り）に、走っている
/// 試みの記録を残さないためである。記録する失敗は、panic を手順の失敗にする
/// `AgentSessionLaunchUsecase::launch_standalone_idempotent` と同じく、`Corrupt` である。
struct RunningAgentSessionOpening {
    opening: AgentSessionOpeningUsecase,
    trial: AgentSessionOpeningTrial,
}

impl Drop for RunningAgentSessionOpening {
    fn drop(&mut self) {
        self.opening
            .sessions
            .fail_opening(&self.trial, AgentSessionLifecycleUsecaseError::Corrupt);
        self.opening
            .subscriptions
            .notify(StateChangeSource::SessionOpening(
                self.trial.agent_session_id().into(),
            ));
    }
}

/// 始めると決めて、まだ走らせていない試み。作るのは [`AgentSessionOpeningUsecase::begin`] である。
///
/// 購読を登録できたことを知らせずに手放すと、試みを取り消す（`AgentSessionOpenings::abandon`）。購読を
/// 登録する前に、購読の開始が失敗したときと、打ち切られたときに、走らない試みの記録を残さないためである。
/// 走らせるまで、記録は、AgentSession の停止の事実を預からない（`AgentSessionOpenings::observe`）。
/// 取り消しで、タブ配置に渡らなくなる事実は無い。
#[must_use]
pub struct BegunAgentSessionOpening {
    opening: AgentSessionOpeningUsecase,
    trial: Option<AgentSessionOpeningTrial>,
}

impl BegunAgentSessionOpening {
    /// 購読を登録できたことを受け取り、走らせると決まった試みを返す。
    pub fn registered(self) -> RegisteredAgentSessionOpening {
        RegisteredAgentSessionOpening(Some(self))
    }

    /// 試みを、裏で走らせて、待たずに戻る。プロセスが居るかの観測も、試みの中で行う。
    /// 走らせるのは、試みの記録が、走らせてよいと答えたときだけである
    /// （`AgentSessionUsecase::start_opening`）。試みが既に終わっていれば、手順を走らせない。
    /// 走っている試み（[`RunningAgentSessionOpening`]）は、タスクを起こす前に作って、タスクに渡す。タスクが
    /// 走り始める前に打ち切られても、走っている試みの記録が残らないようにするためである。
    fn run(mut self) {
        let Some(trial) = self.trial.take() else {
            return;
        };
        if self.opening.sessions.start_opening(&trial) {
            let opening = self.opening.clone();
            let running = RunningAgentSessionOpening {
                opening: opening.clone(),
                trial,
            };
            tokio::spawn(async move { opening.open(running).await });
        }
    }
}

impl Drop for BegunAgentSessionOpening {
    fn drop(&mut self) {
        if let Some(trial) = self.trial.take() {
            self.opening.abandon(&trial);
        }
    }
}

/// 購読を登録できて、走らせると決まった試み。作るのは [`BegunAgentSessionOpening::registered`] である。
///
/// 手放すと、試みを走らせる（[`BegunAgentSessionOpening::run`]）。呼び出し元は、最初の値を配信して、配信を
/// 始めた後に手放す。試みが走っていることを表す値を、結末より先に配信するためである。
/// 購読の開始が、登録の後で失敗したときと、打ち切られたときも、手放されて、試みは走る。同じ Session の別の
/// 購読の開始が、この試みが在るために試みを始めなかったとき（`AgentSessionOpenings::begin`）に、その購読を、
/// 走らない試みと残さないためである。
#[must_use]
pub struct RegisteredAgentSessionOpening(Option<BegunAgentSessionOpening>);

impl Drop for RegisteredAgentSessionOpening {
    fn drop(&mut self) {
        if let Some(begun) = self.0.take() {
            begun.run();
        }
    }
}

#[cfg(test)]
#[path = "agent_session_opening_test.rs"]
mod agent_session_opening_tests;
