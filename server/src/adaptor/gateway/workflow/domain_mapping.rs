#[cfg(test)]
use std::collections::HashMap;

#[cfg(test)]
use crate::adaptor::gateway::workflow::state as runtime_state;
#[cfg(test)]
use crate::domain::workflow as domain;

#[cfg(test)]
pub(crate) fn runtime_execution_state_to_domain(
    state: &runtime_state::RuntimeExecutionState,
) -> domain::RuntimeExecutionState {
    state.clone()
}

#[cfg(test)]
pub(crate) fn artifacts_to_domain(
    artifacts: &HashMap<String, runtime_state::RuntimeArtifact>,
) -> HashMap<String, domain::RuntimeArtifact> {
    artifacts
        .iter()
        .map(|(key, artifact)| (key.clone(), runtime_artifact_to_domain(artifact)))
        .collect()
}

#[cfg(test)]
pub(crate) fn runtime_artifact_to_domain(
    output: &runtime_state::RuntimeArtifact,
) -> domain::RuntimeArtifact {
    domain::RuntimeArtifact {
        node_name: output.node_name.clone(),
        attempt: output.attempt,
        session_id: output.session_id.clone(),
        result: output.result.clone(),
        artifact: output.artifact.clone(),
        contract: output.contract.clone(),
        token_usage: output.token_usage.as_ref().map(token_usage_to_domain),
        completed_at: output.completed_at,
    }
}

#[cfg(test)]
pub(crate) fn node_history_entries_to_domain(
    entries: &[runtime_state::NodeHistoryEntry],
) -> Vec<domain::NodeHistoryEntry> {
    entries.iter().map(node_history_entry_to_domain).collect()
}

#[cfg(test)]
fn node_history_entry_to_domain(
    entry: &runtime_state::NodeHistoryEntry,
) -> domain::NodeHistoryEntry {
    domain::NodeHistoryEntry {
        node_name: entry.node_name.clone(),
        completed_at: entry.completed_at,
        result: entry.result.clone(),
        session_id: entry.session_id.clone(),
        token_usage: entry.token_usage.as_ref().map(token_usage_to_domain),
        artifact: entry.artifact.clone(),
        attempt: entry.attempt,
        fanout_children: entry
            .fanout_children
            .as_ref()
            .map(|children| children.iter().map(child_output_to_domain).collect()),
        state: entry.state.clone(),
    }
}

#[cfg(test)]
fn child_output_to_domain(
    output: &runtime_state::FanoutChildSnapshot,
) -> domain::value_objects::FanoutChildSnapshot {
    domain::value_objects::FanoutChildSnapshot {
        node_name: output.node_name.clone(),
        session_id: output.session_id.clone(),
        result: output.result.clone(),
        attempt: output.attempt,
        completed_at: output.completed_at,
        artifact: output.artifact.clone(),
        contract: output.contract.clone(),
        state: output.state.clone(),
        failure_kind: output.failure_kind,
        failure_disposition: output.failure_disposition,
    }
}

#[cfg(test)]
pub(crate) fn token_usage_to_domain(usage: &runtime_state::TokenUsage) -> domain::TokenUsage {
    domain::TokenUsage {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
    }
}
