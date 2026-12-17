use super::*;
use crate::domain::workflow::services::test_helpers::execution_id as test_execution_id;
use serde_json::json;

#[test]
fn test_親参照_永続化済みの2形式を排他的な型へ復元する() {
    // Given
    for (wire, expected) in [
        (
            json!({"parentId": "p"}),
            ExecutionParentRef::sequence_child(test_execution_id("p")),
        ),
        (
            json!({"parentId": "p", "fanoutSlot": {"itemIndex": 1, "childIndex": 2}}),
            ExecutionParentRef::fanout_child(test_execution_id("p"), Some(1), 2),
        ),
    ] {
        // When
        let parent: ExecutionParentRef = serde_json::from_value(wire.clone()).unwrap();
        // Then
        assert_eq!(parent, expected);
        assert_eq!(serde_json::to_value(parent).unwrap(), wire);
    }
}
