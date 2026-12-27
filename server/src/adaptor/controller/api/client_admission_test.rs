use super::*;
#[tokio::test]
async fn test_connect受付_停止後は情報と停止以外を同じ分類で拒否する() {
    // Given
    let daemon =
        crate::usecase::daemon::DaemonUsecase::new(crate::adaptor::gateway::daemon::serving());
    let admission = DaemonAdmission(daemon.clone());
    let paths = [
        "GetServerInfo",
        "StopDaemon",
        "OpenStateStream",
        "StartStateSubscription",
        "StopStateSubscription",
        "ReportTerminalProcessed",
        "GetLanguageFromPath",
    ];
    for method in paths {
        admission
            .admit(&format!("/releash.client.v1.ClientService/{method}"))
            .await
            .unwrap();
    }
    // When
    daemon
        .stop(crate::domain::daemon::StopRequest::Exit { code: 0 })
        .await;
    // Then
    for method in paths {
        let result = admission
            .admit(&format!("/releash.client.v1.ClientService/{method}"))
            .await;
        if matches!(method, "GetServerInfo" | "StopDaemon") {
            result.unwrap();
        } else {
            assert_eq!(
                result.unwrap_err().code,
                connectrpc::ErrorCode::FailedPrecondition
            );
        }
    }
}

use crate::adaptor::controller::client::ClientCommandDispatch;
use crate::adaptor::presenter::client as wire;
use prost::Message;
use serde_json::Value;
use std::sync::Arc;

#[tokio::test]
async fn test_クライアントrpc_停止中は単発と購読を実行前に拒否する() {
    for method in ["UpdateExternalEditor", "StartStateSubscription"] {
        use tower::ServiceExt;
        // Given
        let daemon = crate::usecase::daemon::DaemonUsecase::test_with_repository(
            crate::adaptor::gateway::daemon::serving(),
        );
        let dispatch = Arc::new(ClientCommandDispatch::new(daemon.clone()));
        let router = crate::adaptor::controller::api::client::router(
            Some(crate::test_support::client_api_deps(dispatch)),
            crate::adaptor::controller::daemon::default_timeout(),
        );
        daemon
            .stop(crate::domain::daemon::StopRequest::Exit { code: 0 })
            .await;
        // When
        let request =
            axum::http::Request::post(format!("/releash.client.v1.ClientService/{method}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from("{}"))
                .unwrap();
        let response = router.oneshot(request).await.unwrap();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        // Then
        let error: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(error["code"], "failed_precondition");
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(error["details"][0]["value"].as_str().unwrap())
            .unwrap();
        let detail =
            wire::from_value(wire::CommandError::decode(bytes.as_slice()).unwrap()).unwrap();
        assert_eq!(detail["code"], "APPLICATION_UNAVAILABLE");
    }
}
