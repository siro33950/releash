use crate::domain::agent_session::AgentSessionActivity;
use crate::domain::provider_lifecycle::{
    ProviderKind, ProviderLifecycleScope, ProviderLifecycleSignal, ProviderPayloadError,
    ProviderPayloadInterpretation, ProviderPayloadInterpreter,
};
use serde::Deserialize;
pub struct LocalProviderPayloadInterpreter;
impl ProviderPayloadInterpreter for LocalProviderPayloadInterpreter {
    fn interpret(
        &self,
        provider: ProviderKind,
        binding_id: &str,
        scope: ProviderLifecycleScope,
        payload: &[u8],
    ) -> Result<ProviderPayloadInterpretation, ProviderPayloadError> {
        parse_provider_payload(provider, binding_id, scope, payload)
    }
}

pub(crate) fn parse_provider_payload(
    provider: ProviderKind,
    binding_id: &str,
    scope: ProviderLifecycleScope,
    payload: &[u8],
) -> Result<ProviderPayloadInterpretation, ProviderPayloadError> {
    let payload = serde_json::from_slice::<ProviderPayload>(payload)
        .map_err(|_| ProviderPayloadError::InvalidPayload)?;
    if provider == ProviderKind::Claude && payload.agent_id.is_some() {
        return Ok(ProviderPayloadInterpretation::Subagent);
    }
    let transcript_ref = payload.transcript_path.as_deref();

    let signal = match (provider, payload.hook_event_name.as_str()) {
        (ProviderKind::Claude | ProviderKind::Codex, "SessionStart") => {
            return ProviderPayloadInterpretation::session_start(
                binding_id,
                provider,
                scope,
                payload.session_id,
                transcript_ref,
            )
            .map_err(Into::into)
        }
        (ProviderKind::Claude | ProviderKind::Codex, "Stop") => {
            ProviderLifecycleSignal::stop_observed(
                binding_id,
                provider,
                scope,
                payload.session_id,
                transcript_ref,
            )
            .map_err(Into::into)
        }
        (ProviderKind::Claude, "StopFailure") => {
            let error = payload
                .error
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .ok_or(ProviderPayloadError::InvalidPayload)?;
            let reason = match payload
                .error_details
                .as_deref()
                .filter(|value| !value.trim().is_empty())
            {
                Some(details) => format!("{error}: {details}"),
                None => error.to_string(),
            };
            ProviderLifecycleSignal::stop_failed(
                binding_id,
                provider,
                scope,
                payload.session_id,
                transcript_ref,
                reason,
            )
            .map_err(Into::into)
        }
        (
            ProviderKind::Claude | ProviderKind::Codex,
            event @ ("UserPromptSubmit" | "PreToolUse" | "PostToolUse" | "PermissionRequest"),
        ) => {
            return ProviderPayloadInterpretation::activity(
                binding_id,
                provider,
                scope,
                payload.session_id,
                transcript_ref,
                activity_for_event(event, payload.tool_name.as_deref()),
            )
            .map_err(Into::into)
        }
        (_, event) => Err(ProviderPayloadError::UnsupportedEvent(event.to_string())),
    }?;
    Ok(ProviderPayloadInterpretation::Signal(signal))
}

fn activity_for_event(event: &str, tool_name: Option<&str>) -> AgentSessionActivity {
    match event {
        "PermissionRequest" => AgentSessionActivity::AwaitingAnswer,
        "PreToolUse" if tool_name.is_some_and(is_question_tool) => {
            AgentSessionActivity::AwaitingAnswer
        }
        "UserPromptSubmit" | "PreToolUse" | "PostToolUse" => AgentSessionActivity::Working,
        _ => unreachable!("activity event is selected before mapping"),
    }
}

fn is_question_tool(tool_name: &str) -> bool {
    let normalized = tool_name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect::<String>();
    matches!(normalized.as_str(), "askuserquestion" | "requestuserinput")
}

#[derive(Debug, Deserialize)]
struct ProviderPayload {
    session_id: String,
    #[serde(default)]
    transcript_path: Option<String>,
    hook_event_name: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_details: Option<String>,
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
}

#[cfg(test)]
#[path = "payload_test.rs"]
mod payload_tests;
