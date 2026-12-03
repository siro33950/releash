use super::*;

impl WorkflowRuntimeHost {
    pub(crate) async fn stop_execution_tree_processes(
        &self,
        app: &WorkflowRuntimeDependencies,
        execution_id: &str,
    ) -> Result<(), WorkflowRuntimeError> {
        let store = app.store.clone().ok_or_else(|| {
            WorkflowRuntimeError::SessionStore("fact store unavailable".to_string())
        })?;
        let gate = self.runtime_activation_gate(execution_id).await;
        gate.request_cancel();
        let guard = tokio::select! {
            biased;
            _ = gate.cancellation_acknowledged() => None,
            guard = gate.lock.lock() => Some(guard),
        };
        let folded = workflow_fact_log::fold_tree_from(
            &workflow_fact_log::FactLogReadBackend::Live(store),
            execution_id,
        )
        .await
        .map_err(|error| {
            let message = error.to_string();
            WorkflowRuntimeError::storage(error, message)
        })
        .and_then(|tree| {
            tree.ok_or_else(|| WorkflowRuntimeError::ExecutionNotFound(execution_id.to_string()))
        });
        let folded = match folded {
            Ok(tree) => tree,
            Err(error) => {
                if guard.is_none() {
                    gate.rollback_cancel();
                } else {
                    gate.reset_cancel();
                }
                return Err(error);
            }
        };
        let _guard = match guard {
            Some(guard) => guard,
            None => {
                gate.commit_cancel();
                gate.lock.lock().await
            }
        };
        gate.reset_cancel();
        self.cancel_startup_retries(execution_id).await;
        self.shutdown_active_commands_for_execution(execution_id)
            .await;
        for node in &folded.aggregate.node_executions {
            if let Some(session_id) = &node.session_id {
                self.workflow_agent_sessions
                    .stop_agent_session_for_terminal_node_preserving_checkpoint(
                        session_id, &node.id,
                    )
                    .await?;
            }
        }
        Ok(())
    }
}
