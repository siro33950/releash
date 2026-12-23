use crate::domain::provider_lifecycle::ProviderKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderSessionOwnershipEvent {
    Claimed {
        provider: ProviderKind,
        provider_session_id: String,
        agent_session_id: String,
    },
    Released {
        provider: ProviderKind,
        provider_session_id: String,
        agent_session_id: String,
    },
}

/// [`ProviderSessionOwnership::claim`] が、会話 ID の所有をどう決めたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProviderSessionOwnershipClaimOutcome {
    /// 所有者が居なかったので、求めた AgentSession を所有者にした。`Claimed` の事実が 1 つ出る。
    Claimed,
    /// 求めた AgentSession が既に所有者だった。所有は変わらず、事実は出ない。
    AlreadyClaimed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProviderSessionOwnershipError {
    EmptyProviderSessionId,
    InvalidEventSequence,
}

/// provider の会話 ID を、どの AgentSession が所有しているか。
/// 1 つの会話 ID を所有できる AgentSession は 1 つである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderSessionOwnership {
    provider: ProviderKind,
    provider_session_id: String,
    agent_session_id: Option<String>,
    uncommitted_events: Vec<ProviderSessionOwnershipEvent>,
}

impl ProviderSessionOwnership {
    pub(crate) fn new(
        provider: ProviderKind,
        provider_session_id: impl Into<String>,
    ) -> Result<Self, ProviderSessionOwnershipError> {
        let provider_session_id = provider_session_id.into();
        if provider_session_id.trim().is_empty() {
            return Err(ProviderSessionOwnershipError::EmptyProviderSessionId);
        }
        Ok(Self {
            provider,
            provider_session_id,
            agent_session_id: None,
            uncommitted_events: Vec::new(),
        })
    }

    pub(crate) fn restore(
        provider: ProviderKind,
        provider_session_id: impl Into<String>,
        agent_session_id: Option<&str>,
    ) -> Result<Self, ProviderSessionOwnershipError> {
        if agent_session_id.is_some_and(|id| id.trim().is_empty()) {
            return Err(ProviderSessionOwnershipError::InvalidEventSequence);
        }
        let mut ownership = Self::new(provider, provider_session_id)?;
        ownership.agent_session_id = agent_session_id.map(str::to_string);
        Ok(ownership)
    }

    /// 会話 ID の所有を、`agent_session_id` の AgentSession に求める。
    ///
    /// 所有者が居なければ、その AgentSession を所有者にして `Claimed` を返す。
    /// その AgentSession が既に所有者なら、何も変えず、事実を出さずに `AlreadyClaimed` を返す。
    /// 関連付いた会話 ID に、会話ファイルのパスが後から付くとき（`AgentSession::associate_provider_session`）が
    /// これに当たる。別の AgentSession が所有者なら、その所有者を持つ失敗を返す。
    ///
    /// 同じ AgentSession が所有を求め直すことを受け付けるかは、ここだけが決める。
    /// `AlreadyClaimed` のときは保存する所有の事実が無いので、保存する側は、所有の記録を足さずに
    /// 関連付けの保存を続ける。
    pub(crate) fn claim(
        &mut self,
        agent_session_id: impl Into<String>,
    ) -> Result<ProviderSessionOwnershipClaimOutcome, ProviderSessionAlreadyOwned> {
        let agent_session_id = agent_session_id.into();
        if self.agent_session_id.as_deref() == Some(agent_session_id.as_str()) {
            return Ok(ProviderSessionOwnershipClaimOutcome::AlreadyClaimed);
        }
        if let Some(owner) = &self.agent_session_id {
            return Err(ProviderSessionAlreadyOwned {
                agent_session_id: owner.clone(),
            });
        }
        self.agent_session_id = Some(agent_session_id.clone());
        self.uncommitted_events
            .push(ProviderSessionOwnershipEvent::Claimed {
                provider: self.provider,
                provider_session_id: self.provider_session_id.clone(),
                agent_session_id,
            });
        Ok(ProviderSessionOwnershipClaimOutcome::Claimed)
    }

    pub(crate) fn take_uncommitted_events(&mut self) -> Vec<ProviderSessionOwnershipEvent> {
        std::mem::take(&mut self.uncommitted_events)
    }

    pub(crate) fn agent_session_id(&self) -> Option<&str> {
        self.agent_session_id.as_deref()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderSessionAlreadyOwned {
    pub(crate) agent_session_id: String,
}

#[cfg(test)]
#[path = "provider_session_ownership_test.rs"]
mod provider_session_ownership_tests;
