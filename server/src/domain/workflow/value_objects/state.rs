use super::runtime_projection::{NODE_STATUS_COMPLETED, NODE_STATUS_RUNNING};

/// Private runtime transition state. Public lifecycle state is `ExecutionStatus`.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeExecutionState {
    Running,
    Completed,
    /// 保存された内容が原因で、今の版が読み込めない。事実としては記録しない。
    /// 保存された事実を読む側が、読み込みに失敗したときにこの状態の実行木を作る。
    Unreadable(super::UnreadableReason),
}

impl RuntimeExecutionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Running => NODE_STATUS_RUNNING,
            Self::Completed => NODE_STATUS_COMPLETED,
            Self::Unreadable(_) => "unreadable",
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Running)
    }
}

#[cfg(test)]
#[path = "state_test.rs"]
pub(crate) mod state_tests;
