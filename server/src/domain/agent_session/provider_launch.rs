use crate::domain::workflow::SessionPermission;

/// provider の起動に渡す、Session の定義から決まる値。
///
/// model、権限、provider の system prompt に足す文言である。単独の AgentSession は、どれも持たない。
/// system prompt に足す文言は、Session の定義が `prompts` の `system` に書いたファイルの本文から決まる
/// （`PromptContents::system_prompt`）。新しい会話で始める起動も、会話を再開する起動も、同じ文言を渡す。
/// Claude は、この文言を system prompt の末尾に足す。Codex は、system prompt に文言を足す手段を持たないので、
/// developer の役割の独立したメッセージにする。どちらも、最初の指示の本文には入れない。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderLaunchOptions {
    pub(crate) model: Option<String>,
    pub(crate) permission: Option<SessionPermission>,
    pub(crate) system_prompt: Option<String>,
}

impl ProviderLaunchOptions {
    pub fn new(
        model: Option<String>,
        permission: Option<SessionPermission>,
        system_prompt: Option<String>,
    ) -> Self {
        Self {
            model,
            permission,
            system_prompt,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProviderSessionLaunchMode {
    New,
    NewWithInitialInstruction(String),
    Resume(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSessionLaunch {
    mode: ProviderSessionLaunchMode,
    options: ProviderLaunchOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderSessionLaunchError {
    InitialInstructionMissing,
    ProviderSessionIdMissing,
}

/// 新しい会話で始める起動の内容。provider の会話の ID も、model と権限も持たない。
///
/// model と権限は、AgentSession が自分の値を持たせる（`AgentSession::initial_launch`）。
/// 会話を再開する起動の内容は、この型では表せない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialSessionLaunch {
    initial_instruction: Option<String>,
}

impl InitialSessionLaunch {
    #[allow(non_upper_case_globals)]
    pub const New: Self = Self {
        initial_instruction: None,
    };

    pub fn new_with_initial_instruction(
        initial_instruction: impl Into<String>,
    ) -> Result<Self, ProviderSessionLaunchError> {
        let initial_instruction = initial_instruction.into();
        if initial_instruction.trim().is_empty() {
            return Err(ProviderSessionLaunchError::InitialInstructionMissing);
        }
        Ok(Self {
            initial_instruction: Some(initial_instruction),
        })
    }

    pub(crate) fn initial_instruction(&self) -> Option<&str> {
        self.initial_instruction.as_deref()
    }
}

impl ProviderSessionLaunch {
    /// 新しい会話で始める起動の内容。`AgentSession::initial_launch` だけが作る。
    pub(in crate::domain::agent_session) fn initial(launch: InitialSessionLaunch) -> Self {
        Self {
            mode: match launch.initial_instruction {
                Some(initial_instruction) => {
                    ProviderSessionLaunchMode::NewWithInitialInstruction(initial_instruction)
                }
                None => ProviderSessionLaunchMode::New,
            },
            options: ProviderLaunchOptions::default(),
        }
    }

    /// 会話を再開する起動の内容。`AgentSession::resume_launch` だけが作る。
    pub(in crate::domain::agent_session) fn resume(
        provider_session_id: impl Into<String>,
    ) -> Result<Self, ProviderSessionLaunchError> {
        let provider_session_id = provider_session_id.into();
        if provider_session_id.trim().is_empty() {
            return Err(ProviderSessionLaunchError::ProviderSessionIdMissing);
        }
        Ok(Self {
            mode: ProviderSessionLaunchMode::Resume(provider_session_id),
            options: ProviderLaunchOptions::default(),
        })
    }

    /// model、権限、system prompt に足す文言を持たせる。AgentSession だけが、自分の値を持たせる。
    pub(in crate::domain::agent_session) fn with_options(
        mut self,
        options: ProviderLaunchOptions,
    ) -> Self {
        self.options = options;
        self
    }

    pub(crate) fn options(&self) -> &ProviderLaunchOptions {
        &self.options
    }

    pub(crate) fn provider_session_id(&self) -> Option<&str> {
        match &self.mode {
            ProviderSessionLaunchMode::New
            | ProviderSessionLaunchMode::NewWithInitialInstruction(_) => None,
            ProviderSessionLaunchMode::Resume(provider_session_id) => Some(provider_session_id),
        }
    }

    pub(crate) fn initial_instruction(&self) -> Option<&str> {
        match &self.mode {
            ProviderSessionLaunchMode::NewWithInitialInstruction(initial_instruction) => {
                Some(initial_instruction)
            }
            ProviderSessionLaunchMode::New | ProviderSessionLaunchMode::Resume(_) => None,
        }
    }
}

#[cfg(test)]
#[path = "provider_launch_test.rs"]
mod provider_launch_tests;
