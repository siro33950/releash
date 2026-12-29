use futures_util::StreamExt;
use std::sync::Arc;
pub(crate) async fn observe_subagents(
    ingress: Arc<crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecase>,
    mut ticks: impl futures_util::Stream<Item = ()> + Unpin,
) {
    while ticks.next().await.is_some() {
        let request = format!("subagent-turn-{}", uuid::Uuid::new_v4());
        for error in ingress.observe_awaited_subagents(&request).await {
            log::warn!("failed to observe subagent turn: {error:?}");
        }
    }
}

#[cfg(test)]
#[path = "subagent_observer_test.rs"]
mod subagent_observer_tests;
