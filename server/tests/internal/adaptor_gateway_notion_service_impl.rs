use releashd::test_support::integration::platform::send;
use releashd::test_support::integration::platform::send_with_retry;
use releashd::test_support::integration::platform::Deadline;
use releashd::test_support::integration::platform::NotionError;
use releashd::test_support::integration::platform::OperationContext;
use releashd::test_support::integration::transport::build_client;
use std::io::Read;
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

#[tokio::test]
pub async fn test_notion再試行_429は二回で打ち切らず相手の指定で再送する() {
    // Given
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for attempt in 0..5 {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set Notion request read timeout");
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).expect("read Notion request") > 0);
            if attempt < 4 {
                socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 0\r\nConnection: close\r\n\r\n").unwrap();
            } else {
                socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .unwrap();
            }
        }
    });
    // When
    let response = send_with_retry(
        &build_client("token").unwrap(),
        &url,
        &serde_json::json!({}),
        &releashd::test_support::integration::platform::RetryLimiter::deterministic(),
    )
    .await
    .unwrap();
    // Then
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    server.join().unwrap();
}

async fn assert_body_interrupted(parent: Option<Duration>, expire_after: Option<Duration>) {
    use releashd::test_support::integration::platform::TechnicalFailureNature;
    // Given
    tokio::time::pause();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (headers_sent, mut ready) = tokio::sync::oneshot::channel();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = [0; 4096];
        assert!(
            socket
                .read(&mut request)
                .expect("waiting for GET, no request received")
                > 0
        );
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n")
            .unwrap();
        headers_sent.send(()).unwrap();
        socket
            .read(&mut request)
            .expect("waiting for disconnect after headers, socket still open")
    });
    let token = tokio_util::sync::CancellationToken::new();
    let context = OperationContext::new(
        parent.map(|duration| Deadline::new((tokio::time::Instant::now() + duration).into_std())),
        Arc::new(token.clone()),
    );
    let request = releashd::test_support::integration::platform::scope(context, async {
        send(
            build_client("token")
                .unwrap()
                .get(url)
                .timeout(Duration::from_secs(30)),
        )
        .await
    });
    tokio::pin!(request);
    let start = Instant::now();
    loop {
        tokio::select! {
            _ = &mut request => panic!("GET ended before response body"),
            sent = &mut ready => { sent.unwrap(); break; }
            _ = tokio::task::yield_now() => assert!(start.elapsed() < Duration::from_secs(3), "waiting for response headers, GET pending"),
        }
    }
    assert!(futures_util::poll!(&mut request).is_pending());
    // When
    let expected = if let Some(duration) = expire_after {
        tokio::time::advance(duration - Duration::from_millis(1)).await;
        assert!(futures_util::poll!(&mut request).is_pending());
        tokio::time::advance(Duration::from_millis(1)).await;
        TechnicalFailureNature::TimedOut
    } else {
        token.cancel();
        tokio::time::advance(Duration::from_millis(10)).await;
        TechnicalFailureNature::Cancelled
    };
    // Then
    let result = tokio::time::timeout(Duration::from_millis(2), request)
        .await
        .expect("waiting for interrupted GET after headers, body still pending");
    tokio::time::resume();
    let Err(NotionError::Technical(error)) = result else {
        panic!("expected a technical failure while waiting for response body")
    };
    assert_eq!(error.nature, expected);
    assert_eq!(
        releashd::test_support::integration::platform::spawn_blocking(move || server
            .join()
            .unwrap())
        .await
        .unwrap(),
        0
    );
}

#[tokio::test]
pub async fn test_notion通信_応答body待ちを取り消せる() {
    // Given — 親の期限を指定しない
    // When / Then
    assert_body_interrupted(None, None).await;
}

async fn wait_for_retry(
    limiter: &releashd::test_support::integration::platform::RetryLimiter,
    mut request: impl std::future::Future + Unpin,
) {
    let start = Instant::now();
    while !limiter.test_retry_started() {
        tokio::select! {
            _ = &mut request => panic!("request ended before retry"),
            _ = tokio::task::yield_now() => assert!(start.elapsed() < Duration::from_secs(2),"expected retry after HTTP 429, no retry started"),
        }
    }
}

#[tokio::test]
pub async fn test_notion再試行_retry_afterの待ちを取り消せる() {
    // Given
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let token = tokio_util::sync::CancellationToken::new();
    let limiter = releashd::test_support::integration::platform::RetryLimiter::deterministic();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).expect("read Notion request") > 0);
        socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 60\r\nConnection: close\r\n\r\n").unwrap();
    });
    let context = OperationContext::new(None, Arc::new(token.clone()));
    // When
    let request = releashd::test_support::integration::platform::scope(context, async {
        send_with_retry(
            &build_client("token").unwrap(),
            &url,
            &serde_json::json!({}),
            &limiter,
        )
        .await
    });
    tokio::pin!(request);
    wait_for_retry(&limiter, &mut request).await;
    token.cancel();
    let result = tokio::time::timeout(Duration::from_secs(2), request)
        .await
        .expect("retry still pending after cancellation");
    // Then
    assert!(matches!(
        result,
        Err(NotionError::Technical(
            releashd::test_support::integration::platform::TechnicalFailure {
                nature:
                    releashd::test_support::integration::platform::TechnicalFailureNature::Cancelled,
                ..
            }
        ))
    ));
    server.join().unwrap();
}

#[tokio::test]
pub async fn test_notion通信_応答body待ちが引き継いだ期限で終わる() {
    // Given
    let deadline = Duration::from_millis(500);
    // When / Then
    assert_body_interrupted(Some(deadline), Some(deadline)).await;
}

#[tokio::test]
pub async fn test_notion再試行_retry_after待ちが引き継いだ期限で終わる() {
    // Given
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set Notion request read timeout");
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).expect("read Notion request") > 0);
        socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 60\r\nConnection: close\r\n\r\n").unwrap();
        listener
    });
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let context = OperationContext::default().with_deadline(Deadline::new(
        (start + Duration::from_millis(500)).into_std(),
    ));
    let limiter = releashd::test_support::integration::platform::RetryLimiter::deterministic();
    // When
    let request = releashd::test_support::integration::platform::scope(context, async {
        send_with_retry(
            &build_client("token").unwrap(),
            &url,
            &serde_json::json!({}),
            &limiter,
        )
        .await
    });
    tokio::pin!(request);
    let guard = Instant::now();
    let result = loop {
        tokio::select! {
            result = &mut request => break result,
            _ = tokio::task::yield_now() => assert!(guard.elapsed() < Duration::from_secs(3), "expected immediate 429, request pending with Retry-After: 60"),
        }
    };
    // Then
    assert!(matches!(result, Err(NotionError::ApiError(message)) if message.contains("HTTP 429")));
    assert_eq!(start.elapsed(), Duration::ZERO);
    assert!(!limiter.test_retry_started());
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
pub async fn test_notion資源期限_親が無期限でも長い期限でも十秒で終了する() {
    // Given
    for parent in [None, Some(Duration::from_secs(30))] {
        // When / Then
        assert_body_interrupted(parent, Some(Duration::from_secs(10))).await;
    }
}

#[tokio::test]
pub async fn test_notion通信_429以外のhttp失敗はstatusと本文を保持する() {
    for status in [401, 403, 500] {
        // Given
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let body = format!("{{\"object\":\"error\",\"message\":\"cause-{status}\"}}");
        let expected = body.clone();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .expect("set Notion request read timeout");
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).expect("read Notion request") > 0);
            write!(
                socket,
                "HTTP/1.1 {status} Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        // When
        let result = send_with_retry(
            &build_client("token").unwrap(),
            &url,
            &serde_json::json!({}),
            &releashd::test_support::integration::platform::RetryLimiter::deterministic(),
        )
        .await;
        // Then
        let Err(NotionError::ApiError(message)) = result else {
            panic!("HTTP failure must remain an API error")
        };
        assert!(message.contains(&format!("HTTP {status}")), "{message}");
        assert!(message.contains(&expected), "{message}");
        use releashd::test_support::integration::transport::ConnectFailure;
        assert_eq!(
            NotionError::ApiError(message).connect_code(),
            connectrpc::ErrorCode::FailedPrecondition
        );
        server.join().unwrap();
    }
}

#[tokio::test(start_paused = true)]
pub async fn test_notion再試行_予算が尽きた429は待たずに返す() {
    // Given
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let limiter =
        Arc::new(releashd::test_support::integration::platform::RetryLimiter::deterministic());
    let budget = limiter.clone();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        assert!(socket.read(&mut request).expect("read Notion request") > 0);
        while budget.try_acquire() {}
        socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nRetry-After: 60\r\nConnection: close\r\n\r\n").unwrap();
        listener
    });
    let start = Instant::now();
    let client = build_client("token").unwrap();
    let body = serde_json::json!({});
    let request = send_with_retry(&client, &url, &body, &limiter);
    tokio::pin!(request);
    let before = tokio::time::Instant::now();
    // When
    let result = loop {
        tokio::select! {
            result = &mut request => break result,
            _ = tokio::task::yield_now() => assert!(start.elapsed() < Duration::from_secs(2), "expected 429 after budget exhaustion, request pending"),
        }
    };
    // Then
    assert!(matches!(result, Err(NotionError::ApiError(message)) if message.contains("HTTP 429")));
    assert_eq!(tokio::time::Instant::now(), before);
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test(start_paused = true)]
pub async fn test_notion再試行_retry_afterが無ければ一秒待つ() {
    // Given
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for attempt in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).expect("read Notion request") > 0);
            if attempt == 0 {
                socket.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            } else {
                socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .unwrap();
            }
        }
    });
    let limiter = releashd::test_support::integration::platform::RetryLimiter::deterministic();
    let client = build_client("token").unwrap();
    let body = serde_json::json!({});
    let request = send_with_retry(&client, &url, &body, &limiter);
    tokio::pin!(request);
    let start = Instant::now();
    // When
    wait_for_retry(&limiter, &mut request).await;
    tokio::time::advance(Duration::from_millis(999)).await;
    // Then
    assert!(futures_util::poll!(&mut request).is_pending());
    tokio::time::advance(Duration::from_millis(1)).await;
    loop {
        tokio::select! {
            result = &mut request => {result.unwrap();break;},
            _ = tokio::task::yield_now() => assert!(start.elapsed() < Duration::from_secs(3),"expected second HTTP response after one second, request pending"),
        }
    }
    server.join().unwrap();
}
