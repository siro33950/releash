pub(crate) mod tests {
    use super::super::*;

    #[test]
    fn test_起動資源の識別子_同じ要求なら一致し異なる要求なら分かれる() {
        // Given — 同じ要求と異なる要求
        // When
        let first = launch_resource_id("session", "request-1").unwrap();
        // Then
        assert_eq!(launch_resource_id("session", "request-1"), Some(first));
        assert_ne!(
            launch_resource_id("session", "request-1"),
            launch_resource_id("session", "request-2")
        );
    }

    #[test]
    fn test_起動資源の識別子_名前空間か要求が空白なら作らない() {
        // Given — 空白だけの名前空間または要求
        // When / Then
        assert_eq!(launch_resource_id("   ", "request-1"), None);
        assert_eq!(launch_resource_id("session", "   "), None);
    }
}
