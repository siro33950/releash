use super::OutputPause;

#[test]
#[should_panic(expected = "output resumed while waiting for 1 workers, waiting=0")]
fn test_出力停止_待機数に達する前の再開を報告する() {
    // Given
    let pause = OutputPause {
        wait_started: Some(std::sync::Barrier::new(2)),
        ..OutputPause::default()
    };
    pause.set(true);
    // When
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| pause.wait_for_workers(1));
        pause.wait_started.as_ref().unwrap().wait();
        pause.set(false);
        // Then
        if let Err(error) = waiter.join() {
            std::panic::resume_unwind(error);
        }
    });
}
