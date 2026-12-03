//! Local HTTP bridge exposing range-capable stream endpoints to the media player.

use std::net::SocketAddr;

use axum::{routing::get, Router};
use tokio::net::TcpListener;

use crate::error::EngineResult;

/// Running local HTTP bridge server handle.
#[derive(Debug)]
pub struct LocalHttpBridge {
    addr: SocketAddr,
}

impl LocalHttpBridge {
    /// Binds a local loopback HTTP bridge on an ephemeral port.
    pub async fn bind_loopback() -> EngineResult<(Self, TcpListener)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        Ok((Self { addr }, listener))
    }

    /// Builds the Axum router for health checks and stream endpoints.
    pub fn router() -> Router {
        Router::new().route("/health", get(|| async { "ok" }))
    }

    /// Returns the bound local socket address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

#[cfg(test)]
mod tests {
    use super::LocalHttpBridge;

    #[tokio::test]
    async fn binds_loopback_ephemeral_port() {
        let (bridge, _listener) = LocalHttpBridge::bind_loopback()
            .await
            .expect("bind loopback");
        assert!(bridge.addr().ip().is_loopback());
        assert_ne!(bridge.addr().port(), 0);
    }
}
