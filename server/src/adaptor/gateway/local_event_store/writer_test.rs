use super::*;
fn request(critical: bool, bytes: usize) -> WriteJob {
    WriteJob {
        run: Box::new(|_| {}),
        critical,
        bytes,
    }
}

#[test]
fn test_書込待ち_優先要求を通常要求より先に取り出す() {
    // Given
    let queue = WriteQueue::new();
    // When
    assert!(queue.admit(request(false, 1)).is_ok());
    assert!(queue.admit(request(true, 1)).is_ok());
    // Then
    assert!(
        matches!(queue.pop_with_timeout(Duration::ZERO), QueuePop::Request(job) if job.critical)
    );
    assert!(
        matches!(queue.pop_with_timeout(Duration::ZERO), QueuePop::Request(job) if !job.critical)
    );
}

#[test]
fn test_書込待ち_優先枠の件数上限でも通常要求を受け付ける() {
    // Given
    let queue = WriteQueue::new();
    for _ in 0..CRITICAL_LANE_MAX_REQUESTS {
        assert!(queue.admit(request(true, 1)).is_ok());
    }
    // When / Then
    assert!(matches!(
        queue.admit(request(true, 1)),
        Err(AdmitRejection::Capacity)
    ));
    // The normal lane still admits.
    assert!(queue.admit(request(false, 1)).is_ok());
}

#[test]
fn test_書込待ち_通常枠の残り容量まで受け付ける() {
    // Given
    let queue = WriteQueue::new();
    assert!(queue
        .admit(request(false, NORMAL_LANE_MAX_BYTES - 1))
        .is_ok());
    // When / Then
    assert!(matches!(
        queue.admit(request(false, 2)),
        Err(AdmitRejection::Capacity)
    ));
    assert!(queue.admit(request(false, 1)).is_ok());
}

#[test]
fn test_書込待ち_受付終了後も受付済みの要求を取り出せる() {
    // Given
    let queue = WriteQueue::new();
    assert!(queue.admit(request(false, 1)).is_ok());
    assert!(queue.admit(request(true, 1)).is_ok());

    // When
    queue.close_after_drain();

    // Then
    assert!(
        matches!(queue.pop_with_timeout(Duration::ZERO), QueuePop::Request(job) if job.critical)
    );
    assert!(
        matches!(queue.pop_with_timeout(Duration::ZERO), QueuePop::Request(job) if !job.critical)
    );
    assert!(matches!(
        queue.pop_with_timeout(Duration::ZERO),
        QueuePop::Closed
    ));
    assert!(matches!(
        queue.admit(request(false, 1)),
        Err(AdmitRejection::Closed)
    ));
}
