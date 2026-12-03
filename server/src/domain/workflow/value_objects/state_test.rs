pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn runtime_execution_state_active_is_derived() {
        // Given / When / Then
        assert!(RuntimeExecutionState::Running.is_active());
        assert!(!RuntimeExecutionState::Unreadable(
            crate::domain::workflow::UnreadableReason::StateUnderivable
        )
        .is_active());
        assert!(!RuntimeExecutionState::Completed.is_active());
    }
}
