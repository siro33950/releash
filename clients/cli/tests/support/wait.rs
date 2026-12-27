use std::time::{Duration, Instant};

pub fn wait_until<T: std::fmt::Debug>(
    deadline: Instant,
    condition: &str,
    mut read: impl FnMut() -> T,
    matches: impl Fn(&T) -> bool,
) -> T {
    loop {
        let state = read();
        if matches(&state) {
            return state;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {condition}, last state: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
