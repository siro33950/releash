use super::dispose_in_background;

#[test]
fn test_dispose_はdropを別スレッドで実行する() {
    // Given
    struct Probe {
        tx: std::sync::mpsc::Sender<std::thread::ThreadId>,
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            let _ = self.tx.send(std::thread::current().id());
        }
    }

    let (tx, rx) = std::sync::mpsc::channel();

    // When
    dispose_in_background("test-dispose", Probe { tx });

    // Then
    let drop_thread = rx.recv().expect("drop が実行されること");
    assert_ne!(drop_thread, std::thread::current().id());
}
