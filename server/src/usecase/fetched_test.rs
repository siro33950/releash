use super::*;

#[test]
fn test_取得の状態_取得中と初回失敗と空と取得済みを区別する() {
    // Given
    for (result, empty, expected) in [
        (None, true, FetchState::Loading),
        (Some(Err(failure("boom"))), true, FetchState::InitialFailed),
        (Some(Ok(vec![])), true, FetchState::Empty),
        (Some(Ok(vec![1])), false, FetchState::Ready),
    ] {
        let mut fetched = Fetched::<Vec<u8>>::default();
        // When
        if let Some(result) = result {
            fetched.record(result);
        }
        // Then
        assert_eq!(fetched.state(empty), expected);
        assert_eq!(
            fetched.error,
            (expected == FetchState::InitialFailed).then(|| failure("boom"))
        );
    }
}

#[test]
fn test_取得の状態_再取得失敗では前の値を残し成功で失敗を消して更新する() {
    // Given
    let mut fetched = Fetched::ready(vec![1]);
    // When
    fetched.record(Err(failure("boom")));
    // Then
    assert_eq!(fetched.value, Some(vec![1]));
    assert_eq!(fetched.state(false), FetchState::RefreshFailed);
    assert_eq!(fetched.error, Some(failure("boom")));

    fetched.record(Ok(vec![2]));
    assert_eq!(fetched, Fetched::ready(vec![2]));
}

fn failure(message: &str) -> crate::domain::failure::WorkFailure {
    crate::domain::failure::WorkFailure {
        kind: crate::domain::failure::Failure::Technical(
            crate::domain::failure::TechnicalFailureNature::Other,
        ),
        message: message.into(),
    }
}

#[tokio::test]
async fn test_購読結果_解放後に同じ対象を持ち直しても古い応答を捨てる() {
    // Given
    let results = FetchedResults::<_, _, ()>::default();
    results.acquire(1);
    // When
    results
        .refresh(&1, async {
            results.release(&1);
            results.acquire(1);
            results.refresh(&1, async { Ok(2) }).await;
            Ok(1)
        })
        .await;
    results
        .refresh(&2, async { panic!("not subscribed") })
        .await;
    // Then
    assert_eq!(results.get(&1), Some(Fetched::ready(2)));
    assert_eq!(results.get(&2), None);
}
