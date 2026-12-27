pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_実行失敗の種類_モデルの拒否を保存形式で往復する() {
        // Given
        let json = serde_json::to_string(&NodeExecutionFailureKind::ModelRefusal).unwrap();
        // When / Then
        assert_eq!(json, "\"model_refusal\"");
        let back: NodeExecutionFailureKind = serde_json::from_str(&json).unwrap();
        assert_eq!(back, NodeExecutionFailureKind::ModelRefusal);
    }

    #[test]
    fn test_失敗の扱い_再試行可能を保存形式で往復する() {
        // Given
        let json = serde_json::to_string(&FailureDisposition::Retryable).unwrap();
        // When / Then
        assert_eq!(json, "\"retryable\"");
        let back: FailureDisposition = serde_json::from_str(&json).unwrap();
        assert_eq!(back, FailureDisposition::Retryable);
    }
}
