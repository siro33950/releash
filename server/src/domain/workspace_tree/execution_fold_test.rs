use super::ExecutionTreeFold;
use crate::domain::workspace_tree::test_helpers::{singleton_session_records, EXECUTION_ID};

#[test]
fn test_会話の投影_引き継ぎの事実で活動と名前が新しい行に移る() {
    use crate::domain::agent_session::{AgentSessionActivity, SessionActivity};
    use crate::domain::workspace_tree::WorkspaceNodeSessionProjection as Projection;
    // Given
    let fixture = singleton_session_records();
    // When
    let (mut fold, _) = ExecutionTreeFold::from_records(EXECUTION_ID, &fixture.records[..1])
        .unwrap()
        .unwrap();
    for record in &fixture.records[1..] {
        fold.push(record).unwrap();
    }
    let before = fold.view().unwrap();
    // Then
    let current = Projection::Current {
        session_id: "agent".into(),
        activity: SessionActivity::default().observed(AgentSessionActivity::AwaitingAnswer),
        manual_name: Some("計画".into()),
        provider_session_title: None,
    };
    assert_eq!(before.session_projection_of(&fixture.source), current);
    assert_eq!(
        before.session_projection_of(&fixture.target),
        Projection::NotConnected
    );

    // When
    fold.push(&fixture.inherited).unwrap();
    let after = fold.view().unwrap();

    // Then
    assert_eq!(
        after.session_projection_of(&fixture.source),
        Projection::HandedOver
    );
    assert_eq!(after.session_projection_of(&fixture.target), current);
}
