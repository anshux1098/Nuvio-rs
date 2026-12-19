//! Shared hardened `reqwest` HTTP client builder and size-bounded body reader.

use std::time::Duration;

use reqwest::redirect::Policy;
use reqwest::{Client, Response};

use crate::error::{CoreError, CoreResult};

pub const ADDON_MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
pub const METADATA_API_MAX_RESPONSE_BYTES: usize = 1024 * 1024;
pub const MAX_HTTP_REDIRECTS: usize = 5;
pub const DEFAULT_HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Builds a `reqwest::Client` capped at 5 redirects with a connect timeout to protect against hangs.
pub(crate) fn build_hardened_client() -> Client {
    Client::builder()
        .connect_timeout(DEFAULT_HTTP_CONNECT_TIMEOUT)
        .redirect(Policy::limited(MAX_HTTP_REDIRECTS))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// Reads an HTTP response body up to `max_bytes`, failing fast if `Content-Length` or streamed
/// chunks exceed the budget.
pub(crate) async fn read_limited_bytes(
    mut resp: Response,
    max_bytes: usize,
    url: &str,
) -> CoreResult<Vec<u8>> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(CoreError::Protocol(format!(
                "response body from {url} ({len} bytes) exceeded {max_bytes} byte limit"
            )));
        }
    }

    let initial_cap = resp
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map(|n| n.min(max_bytes))
        .unwrap_or(0);
    let mut buf = Vec::with_capacity(initial_cap);

    while let Some(chunk) = resp.chunk().await? {
        let next_len = buf.len().saturating_add(chunk.len());
        if next_len > max_bytes {
            return Err(CoreError::Protocol(format!(
                "response body from {url} exceeded {max_bytes} byte limit"
            )));
        }
        buf.extend_from_slice(&chunk);
    }

    Ok(buf)
}

#[cfg(test)]
mod tests {
    use axum::routing::get;
    use axum::Router;
    use tokio::net::TcpListener;

    use super::{build_hardened_client, read_limited_bytes};

    #[tokio::test]
    async fn rejects_response_exceeding_byte_cap() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = Router::new().route("/big", get(|| async { "x".repeat(2048) }));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let url = format!("http://{addr}/big");
        let resp = build_hardened_client().get(&url).send().await.unwrap();
        let err = read_limited_bytes(resp, 512, &url).await.unwrap_err();
        assert!(err.to_string().contains("exceeded 512 byte limit"));
    }
}
