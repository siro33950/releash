use super::*;
use crate::domain::agent_session::{
    AgentSessionActivity, ProviderSubagentTranscriptReader, SubagentTurn,
};
use crate::usecase::provider_lifecycle::ProviderLifecycleIngressUsecase;
struct Reader(std::sync::atomic::AtomicUsize);
#[async_trait::async_trait]
impl ProviderSubagentTranscriptReader for Reader {
    async fn current_turn(
        &self,
        _: crate::domain::provider_lifecycle::ProviderKind,
        _: &str,
    ) -> Result<Option<SubagentTurn>, crate::domain::failure::TechnicalFailure> {
        Ok(Some(
            if self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                SubagentTurn::Running
            } else {
                SubagentTurn::Ended
            },
        ))
    }
}

#[tokio::test]
async fn test_子の定期観測_次の通知で最後の子の終了を反映する() {
    // Given
    let (ingress, repo, stop) =
        ProviderLifecycleIngressUsecase::stopped_with_child(Arc::new(Reader(0.into()))).await;
    stop.unwrap();
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::Working)
    );
    // When
    observe_subagents(ingress, futures_util::stream::iter([(), ()])).await;
    // Then
    assert_eq!(
        *repo.activity.lock().unwrap(),
        Some(AgentSessionActivity::AwaitingInstruction)
    );
}
