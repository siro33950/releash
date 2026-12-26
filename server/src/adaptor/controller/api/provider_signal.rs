use crate::adaptor::presenter::client::agent_session_provider_dto::Value as ProviderValue;
use crate::domain::provider_lifecycle::{
    ProviderKind, ProviderLifecycleIngressResult, ProviderLifecycleScope, ProviderLifecycleSlotId,
};

pub(super) fn ingress_context(
    provider: impl Into<ProviderKind>,
    slot_id: &str,
    agent_session_id: &str,
) -> Result<
    (
        ProviderKind,
        ProviderLifecycleSlotId,
        ProviderLifecycleScope,
    ),
    crate::domain::provider_lifecycle::ProviderLifecycleInputError,
> {
    Ok((
        provider.into(),
        ProviderLifecycleSlotId::new(slot_id)?,
        ProviderLifecycleScope::new(agent_session_id)?,
    ))
}
impl From<ProviderValue> for ProviderKind {
    fn from(value: ProviderValue) -> Self {
        match value {
            ProviderValue::Unspecified => {
                unreachable!(
                    "ReceiveProviderSignal rejects unspecified providers before conversion"
                )
            }
            ProviderValue::Claude => Self::Claude,
            ProviderValue::Codex => Self::Codex,
        }
    }
}
pub(super) fn record_ingress<E>(
    result: &Result<(ProviderLifecycleIngressResult, bool), E>,
    elapsed: std::time::Duration,
) {
    if matches!(result, Ok((ProviderLifecycleIngressResult::Applied, true))) {
        crate::infrastructure::telemetry::metrics::record_terminal_launch(
            crate::infrastructure::telemetry::metrics::TerminalLaunch::HookIngress,
            elapsed,
        );
    }
}

const PROVIDER_PAYLOAD_LIMIT: usize = 65_536;
pub(super) fn validate_payload(payload: &[u8]) -> Result<(), connectrpc::ConnectError> {
    if payload.len() > PROVIDER_PAYLOAD_LIMIT {
        return Err(crate::adaptor::presenter::connect::invalid_request(
            format!("Provider payload exceeds {PROVIDER_PAYLOAD_LIMIT} bytes"),
        ));
    }
    Ok(())
}
