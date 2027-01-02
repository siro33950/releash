use crate::usecase_workflow_execution_progress_test_helpers::Fixture;
use releashd::test_support::integration::platform::AttemptProgress;
use releashd::test_support::integration::workflow::FailedNodeStart;
use releashd::test_support::integration::workflow::NodeStart;

#[tokio::test]
async fn test_一時失敗の再起動_保存済み実行を読み直しleafと合成子を再構築する() {
    for nodes in [
        "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
        "  main: {sequence: {children: [{stage: {isolated: true, next: exit}}]}}\n  stage: {sequence: {children: [{work: {next: exit}}]}}\n  work: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
        "  main: {sequence: {children: [{stage: {isolated: true, next: exit}}]}}\n  stage: {fanout: {children: [work]}}\n  work: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
    ] {
        // Given
        let fixture = Fixture::new(0);
        let started = fixture.persist_started(nodes, "/repo").await;
        let id = &started.node_executions.last().unwrap().id;
        // When
        let start = fixture.host.progress.test_restart_for_startup_retry(&started.id, "/repo", id, AttemptProgress::Continue).await.unwrap().unwrap();
        // Then
        assert_eq!(start.node_execution_id(), id);
        match start {
            NodeStart::Leaf(leaf) => {
                assert_eq!(leaf.node_name(), "main");
                assert!(matches!(started.leaf_launch(&leaf).unwrap(),Some(releashd::test_support::integration::workflow::LeafLaunch::Session(_))));
                assert!(!nodes.contains("children"));
            }
            NodeStart::PrepareComposite(_) => assert!(nodes.contains("children")),
        }
        fixture.archive_tree(&started.id).await.unwrap();
        assert!(fixture.host.progress.test_restart_for_startup_retry(&started.id, "/repo", id, AttemptProgress::Continue).await.unwrap().is_none());
        assert!(fixture.sessions.prepared.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn test_起動再試行登録_読込の一時失敗をやり直し停止分類は終了する() {
    use releashd::test_support::integration::persistence::ReadFailure;
    use releashd::test_support::integration::platform::LocalEventQueryError;

    for (kind, read_failure, should_start) in [
        (
            releashd::test_support::integration::platform::Failure::Technical(
                releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
            ),
            ReadFailure::Query(LocalEventQueryError::QueryBusy),
            true,
        ),
        (
            releashd::test_support::integration::platform::Failure::Business(
                releashd::test_support::integration::platform::BusinessFailure::VersionConflict,
            ),
            ReadFailure::Query(LocalEventQueryError::QueryBusy),
            true,
        ),
        (
            releashd::test_support::integration::platform::Failure::Technical(
                releashd::test_support::integration::platform::TechnicalFailureNature::Transient,
            ),
            ReadFailure::Sqlite(rusqlite::ffi::SQLITE_IOERR),
            false,
        ),
    ] {
        let fixture = Fixture::new(0);
        let started = fixture
            .persist_started(
                "  main: {session: {provider: codex, prompts: {user: [prompts/instructions/policy-confirmation.md]}}}",
                "/repo",
            )
            .await;
        let id = &started.node_executions[0].id;
        fixture.store.fail_next_read(read_failure);
        fixture
            .host
            .progress
            .test_schedule_startup_retries(
                &started.id,
                "/repo",
                vec![FailedNodeStart {
                    id: id.clone(),
                    kind,
                }],
            )
            .await;
        fixture.wait_startup_retries().await;
        let activated = fixture.sessions.activated.lock().unwrap().clone();
        assert_eq!(activated.len(), usize::from(should_start));
        if should_start {
            assert_eq!(
                activated[0] == id.as_str(),
                kind == releashd::test_support::integration::platform::Failure::Technical(
                    releashd::test_support::integration::platform::TechnicalFailureNature::Transient
                )
            );
        }
        let observations = fixture.host.failures.records(id.as_str());
        assert!(observations
            .iter()
            .all(|observation| observation.record.operation != "workflow_node_start"));
        let facts = releashd::test_support::integration::workflow::read_tree_records(
            &fixture.store,
            &started.id,
        )
        .await
        .unwrap();
        assert_eq!(
            facts.iter().any(|record| matches!(
                record.fact,
                releashd::test_support::integration::workflow::NodeFact::RuntimeFailureObserved(_)
            )),
            !should_start
        );
    }
}
