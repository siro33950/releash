use super::LocalApiServerError;
use std::error::Error;
use std::io;

#[test]
fn test_local_api_server_error_全variantが原因errorを保持する() {
    // Given
    let address: std::net::SocketAddr = "192.0.2.1:43123".parse().unwrap();
    let errors = [
        LocalApiServerError::ListenerBind(io::Error::other("bind")),
        LocalApiServerError::AddressResolution(io::Error::other("address")),
        LocalApiServerError::NonLoopback {
            address,
            source: io::Error::other("non-loopback"),
        },
        LocalApiServerError::Nonblocking(io::Error::other("nonblocking")),
        LocalApiServerError::Discovery(io::Error::other("discovery")),
    ];

    // When / Then
    for error in errors {
        assert!(error.source().is_some(), "missing source for {error}");
    }
}
