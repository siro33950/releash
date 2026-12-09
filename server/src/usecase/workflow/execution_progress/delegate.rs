//! delegate の child の結果を親の Session に渡す手順。

use super::activation::run_runtime_activation;
use super::ExecutionProgressUsecase;
use crate::domain::workflow::entities::workflow_execution::{
    DelegateContinuation, DelegateInjection, TransitionOutcome,
};
use crate::domain::workflow::WorkflowError;
use crate::usecase::workflow::control_plane::WorkflowControlPlaneCommit;

/// delegate の結果を渡すきっかけ。
#[derive(Clone, Copy)]
pub enum DelegateInjectionOrigin {
    /// 実行木の前進が渡す。渡せなければ親の Node の失敗として記録する。
    Automatic,
    /// 利用者の Resume が渡す。渡せなければ失敗を返す。
    Resume,
}

impl ExecutionProgressUsecase {
    pub(super) async fn inject_delegate(
        &self,
        execution_id: &str,
        injection: &DelegateInjection,
        origin: DelegateInjectionOrigin,
    ) -> Result<(), WorkflowError> {
        let gate = self.activation_gate(execution_id).await;
        let guard = gate.lock.lock().await;
        let result = run_runtime_activation(&gate, execution_id, "delegate", async {
            Ok(self.continue_delegate(execution_id, injection).await)
        })
        .await;

        drop(guard);
        let worktree_path = match result {
            Err(_) => return Ok(()),
            Ok(Ok(worktree_path)) => worktree_path,
            Ok(Err(error)) => {
                if matches!(origin, DelegateInjectionOrigin::Resume) {
                    return Err(error);
                }
                return Box::pin(self.settle_runtime_failure_for_node(
                    execution_id,
                    &injection.node_execution_id,
                    &error,
                ))
                .await;
            }
        };
        if let Some(worktree_path) = worktree_path {
            self.broadcast_state(&worktree_path);
        }
        Ok(())
    }

    async fn continue_delegate(
        &self,
        execution_id: &str,
        injection: &DelegateInjection,
    ) -> Result<Option<String>, WorkflowError> {
        let Some(DelegateContinuation {
            session_id,
            instruction,
        }) = self
            .load_execution(execution_id)
            .await?
            .delegate_continuation(injection)?
        else {
            return Ok(None);
        };
        self.sessions
            .resume(&session_id, &injection.node_execution_id)
            .await?;
        self.sessions
            .dispatch_continuation(&session_id, &injection.child_execution_id, &instruction)
            .await?;
        self.retrying
            .restart(
                crate::usecase::failure::FailureKey::new(
                    "workflow_delegate_injection",
                    injection.node_execution_id.as_str(),
                ),
                crate::common::retry::RetryBackoff::CONFLICT,
                |_| self.record_delegate_injected(execution_id, injection),
            )
            .await
    }

    async fn record_delegate_injected(
        &self,
        execution_id: &str,
        injection: &DelegateInjection,
    ) -> Result<Option<String>, WorkflowError> {
        let (current, revision) = self.load_execution_at(execution_id).await?;
        let timestamp = self.clock.now();
        let mut candidate = current.clone();
        let Some(fact) = candidate.record_delegate_injected(injection, timestamp)? else {
            return Ok(None);
        };
        self.commit(&WorkflowControlPlaneCommit {
            execution_id: execution_id.into(),
            revision,
            before: current,
            after: candidate,
            transition_outcome: TransitionOutcome::Applied,
            facts: vec![fact],
        })
        .await
        .map(Some)
    }
}

#[cfg(test)]
#[path = "delegate_test.rs"]
mod delegate_tests;
