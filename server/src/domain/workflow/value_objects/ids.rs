use crate::domain::workflow::WorkflowError;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExecutionTreeId(String);

impl ExecutionTreeId {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if is_uuid_like(&value)
            || value.strip_prefix("agent-session-").is_some_and(|suffix| {
                suffix.len() == 32 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            Ok(Self(value))
        } else {
            Err(WorkflowError::validation(format!(
                "invalid execution_id: {value}"
            )))
        }
    }

    /// 文字列 `value` が実行木の ID になりうるときだけ、その ID を返す。
    ///
    /// 実行木の ID の形でない文字列は、どの実行木の ID でもない。
    pub fn parse(value: &str) -> Option<Self> {
        Self::new(value).ok()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// 検証済みの NodeExecution の ID。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeExecutionId(String);

impl NodeExecutionId {
    /// 文字列 `value` を NodeExecution の ID にする。
    ///
    /// 空か空白だけの文字列は NodeExecution の ID にならず、`WorkflowError::Validation`
    /// （`node_execution_id must not be empty`）で失敗する。
    pub fn new(value: String) -> Result<Self, WorkflowError> {
        if value.trim().is_empty() {
            return Err(WorkflowError::validation(
                "node_execution_id must not be empty",
            ));
        }
        Ok(Self(value))
    }

    /// 128 bit の値 `value` を、UUID の文字列表現（小文字の 16 進を `8-4-4-4-12` で区切った形）の
    /// ID にする。失敗しない。
    pub fn from_uuid_bits(value: u128) -> Self {
        Self(format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            value >> 96,
            (value >> 80) & 0xffff,
            (value >> 64) & 0xffff,
            (value >> 48) & 0xffff,
            value & 0xffff_ffff_ffff
        ))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for NodeExecutionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::borrow::Borrow<str> for NodeExecutionId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for NodeExecutionId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&NodeExecutionId> for NodeExecutionId {
    fn eq(&self, other: &&NodeExecutionId) -> bool {
        self == *other
    }
}

impl PartialEq<&str> for NodeExecutionId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl std::fmt::Display for ExecutionTreeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// 実行木の版。事実を追記するたびに進む。
///
/// 読んだときの版を指定して追記し、その間にほかの追記があれば競合にする。
/// 事実がまだ無い実行木の版は 0 である。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExecutionTreeRevision(i64);

impl ExecutionTreeRevision {
    pub fn new(value: i64) -> Self {
        Self(value)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkflowDefinitionName(String);

impl WorkflowDefinitionName {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if value.is_empty() {
            return Err(WorkflowError::validation("ワークフロー名が空です"));
        }
        let mut chars = value.chars();
        let first = chars.next().expect("non-empty workflow name");
        if !first.is_ascii_alphanumeric()
            || !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(WorkflowError::validation(format!(
                "ワークフロー名 '{value}' は先頭を英数字にし、2文字目以降は英数字・ハイフン・アンダースコアのみ使用できます"
            )));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for WorkflowDefinitionName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeDefinitionName(String);

impl NodeDefinitionName {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(WorkflowError::validation("node name must not be empty"));
        }
        Ok(Self(value))
    }
}

impl std::fmt::Display for NodeDefinitionName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Node の定義 1 つを識別する値。
///
/// workflow 定義を読み込むときと、`items` のある Fanout が item ごとの定義を作るときに振る。
/// 実行木の id と NodeExecution の id は、別の値である。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeDefinitionId(String);

impl NodeDefinitionId {
    /// 値が UUID の形であることを確かめて、ID にする。
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if is_uuid_like(&value) {
            Ok(Self(value))
        } else {
            Err(WorkflowError::validation(format!(
                "invalid node definition id: {value}"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for NodeDefinitionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkspaceWorktreePath(String);

impl WorkspaceWorktreePath {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkflowError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(WorkflowError::validation("worktree path must not be empty"));
        }
        Ok(Self(value.trim_end_matches('/').to_string()))
    }
}

impl std::fmt::Display for WorkspaceWorktreePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_uuid_like(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (idx, byte) in bytes.iter().enumerate() {
        if matches!(idx, 8 | 13 | 18 | 23) {
            if *byte != b'-' {
                return false;
            }
        } else if !byte.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "ids_test.rs"]
mod ids_tests;
