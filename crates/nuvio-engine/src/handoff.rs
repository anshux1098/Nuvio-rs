//! Cross-device LAN Playback Handoff ("Continue on TV" <-> "Continue on Desktop").
//!
//! Runs a lightweight ephemeral Axum HTTP server on the local network so another
//! Nuvio device on the same Wi-Fi can beam an active stream + timestamp + track prefs.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::{mpsc, watch, Mutex};

use crate::error::{EngineError, EngineResult};

const TOKEN_HEADER: &str = "x-nuvio-token";

#[derive(Debug, Default, Deserialize)]
struct HandoffQuery {
    token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffPayload {
    pub url: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub imdb_id: Option<String>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    pub position_ms: i64,
    pub audio_lang: Option<String>,
    pub sub_lang: Option<String>,
    #[serde(default)]
    pub sent_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffReceiverInfo {
    pub receive_url: String,
    pub port: u16,
}

#[derive(Clone)]
struct HandoffServerState {
    tx: mpsc::UnboundedSender<HandoffPayload>,
    latest: Arc<Mutex<Option<HandoffPayload>>>,
    token: String,
}

struct RunningReceiver {
    shutdown_tx: watch::Sender<bool>,
    info: HandoffReceiverInfo,
}

/// Manages the local LAN handoff HTTP receiver lifecycle.
#[derive(Clone, Default)]
pub struct HandoffManager {
    running: Arc<Mutex<Option<RunningReceiver>>>,
}

impl HandoffManager {
    pub async fn start_receiver(
        &self,
        event_tx: mpsc::UnboundedSender<HandoffPayload>,
    ) -> EngineResult<HandoffReceiverInfo> {
        {
            let guard = self.running.lock().await;
            if let Some(existing) = guard.as_ref() {
                return Ok(existing.info.clone());
            }
        }

        let listener = TcpListener::bind(("0.0.0.0", 0)).await?;
        let addr: SocketAddr = listener.local_addr()?;
        let lan_ip = discover_lan_ip()
            .await
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let token = crate::p2p::generate_session_id();
        let info = HandoffReceiverInfo {
            receive_url: format!("http://{lan_ip}:{}/handoff?token={token}", addr.port()),
            port: addr.port(),
        };

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let state = HandoffServerState {
            tx: event_tx,
            latest: Arc::new(Mutex::new(None)),
            token,
        };

        let router = Router::new()
            .route("/handoff", post(handle_handoff_post))
            .route("/handoff/latest", get(handle_handoff_latest))
            .with_state(state);

        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    if !*shutdown_rx.borrow() {
                        let _ = shutdown_rx.wait_for(|v| *v).await;
                    }
                })
                .await;
        });

        *self.running.lock().await = Some(RunningReceiver {
            shutdown_tx,
            info: info.clone(),
        });

        Ok(info)
    }

    pub async fn stop_receiver(&self) {
        if let Some(prev) = self.running.lock().await.take() {
            let _ = prev.shutdown_tx.send(true);
        }
    }

    pub async fn status(&self) -> Option<HandoffReceiverInfo> {
        self.running
            .lock()
            .await
            .as_ref()
            .map(|r| r.info.clone())
    }
}

fn shared_handoff_client() -> EngineResult<&'static reqwest_013::Client> {
    static CLIENT: OnceLock<Result<reqwest_013::Client, String>> = OnceLock::new();
    match CLIENT.get_or_init(|| {
        reqwest_013::Client::builder()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| e.to_string())
    }) {
        Ok(client) => Ok(client),
        Err(err) => {
            tracing::warn!(error = %err, "Failed to initialize shared handoff HTTP client");
            Err(EngineError::Resolution(
                "failed to create handoff HTTP client".to_string(),
            ))
        }
    }
}

fn is_disallowed_handoff_media_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return true;
    };
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return true;
    }
    let Some(host) = parsed.host_str() else {
        return true;
    };
    let lower_host = host.trim().to_ascii_lowercase();
    if lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host == "metadata.google.internal"
    {
        return true;
    }
    let ip_str = lower_host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&lower_host);
    if let Ok(ip) = ip_str.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unicast_link_local()
                    || v6.is_unspecified()
                    || v6.to_ipv4_mapped()
                        .is_some_and(|v4| v4.is_loopback() || v4.is_link_local() || v4.is_unspecified())
            }
        };
    }
    false
}

/// Sends a playback handoff payload to another Nuvio device's `/handoff` endpoint on the LAN.
pub async fn send_handoff_payload(
    target_url: &str,
    mut payload: HandoffPayload,
) -> EngineResult<()> {
    let trimmed = target_url.trim();
    if trimmed.is_empty() {
        return Err(EngineError::Resolution(
            "Handoff target URL is empty".to_string(),
        ));
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut parsed = url::Url::parse(&with_scheme)
        .map_err(|e| EngineError::Resolution(format!("invalid handoff target URL: {e}")))?;
    let trimmed_path = parsed.path().trim_end_matches('/').to_string();
    if trimmed_path.is_empty() {
        parsed.set_path("/handoff");
    } else if !trimmed_path.ends_with("/handoff") {
        parsed.set_path(&format!("{trimmed_path}/handoff"));
    } else {
        parsed.set_path(&trimmed_path);
    }
    let normalized = parsed.to_string();

    if payload.sent_at_ms == 0 {
        payload.sent_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
    }

    let client = shared_handoff_client()?;

    let resp = client
        .post(&normalized)
        .json(&payload)
        .send()
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "Handoff POST request failed");
            EngineError::Resolution("handoff request failed".to_string())
        })?;

    if !resp.status().is_success() {
        return Err(EngineError::Resolution(format!(
            "target device rejected handoff (HTTP {})",
            resp.status()
        )));
    }
    Ok(())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn is_authorized(query: &HandoffQuery, headers: &HeaderMap, expected: &str) -> bool {
    let candidate = query
        .token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            headers
                .get(TOKEN_HEADER)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("");
    constant_time_eq(candidate, expected)
}

async fn handle_handoff_post(
    State(state): State<HandoffServerState>,
    Query(query): Query<HandoffQuery>,
    headers: HeaderMap,
    Json(mut payload): Json<HandoffPayload>,
) -> StatusCode {
    if !is_authorized(&query, &headers, &state.token) {
        tracing::warn!("Rejected unauthorized incoming handoff POST");
        return StatusCode::UNAUTHORIZED;
    }
    if payload.url.trim().is_empty() || is_disallowed_handoff_media_url(&payload.url) {
        tracing::warn!("Rejected incoming handoff payload with disallowed or invalid URL");
        return StatusCode::BAD_REQUEST;
    }
    if payload.sent_at_ms == 0 {
        payload.sent_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
    }
    *state.latest.lock().await = Some(payload.clone());
    let _ = state.tx.send(payload);
    StatusCode::OK
}

async fn handle_handoff_latest(
    State(state): State<HandoffServerState>,
    Query(query): Query<HandoffQuery>,
    headers: HeaderMap,
) -> Result<Json<Option<HandoffPayload>>, StatusCode> {
    if !is_authorized(&query, &headers, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(Json(state.latest.lock().await.clone()))
}

async fn discover_lan_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect("8.8.8.8:80").await.ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handoff_receiver_and_sender_roundtrip_over_loopback() {
        let manager = HandoffManager::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let info = manager
            .start_receiver(tx)
            .await
            .expect("receiver should bind");

        let payload = HandoffPayload {
            url: "https://cdn.example.com/movie.mkv".to_string(),
            headers: HashMap::new(),
            title: "Dune: Part Two".to_string(),
            subtitle: Some("4K HDR".to_string()),
            content_id: "tt15239678".to_string(),
            content_type: "movie".to_string(),
            video_id: "tt15239678".to_string(),
            imdb_id: Some("tt15239678".to_string()),
            poster: None,
            backdrop: None,
            season_number: None,
            episode_number: None,
            episode_title: None,
            position_ms: 420_000,
            audio_lang: Some("eng".to_string()),
            sub_lang: Some("eng".to_string()),
            sent_at_ms: 0,
        };

        let parsed = url::Url::parse(&info.receive_url).expect("valid receive_url");
        let token = parsed
            .query_pairs()
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned())
            .expect("receive_url should include ?token=");

        let unauth_loopback = format!("http://127.0.0.1:{}/handoff", info.port);
        assert!(
            send_handoff_payload(&unauth_loopback, payload.clone())
                .await
                .is_err(),
            "handoff POST without token should be rejected"
        );

        let client = reqwest_013::Client::new();
        let unauth_latest = client
            .get(format!("http://127.0.0.1:{}/handoff/latest", info.port))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth_latest.status(), reqwest_013::StatusCode::UNAUTHORIZED);

        let loopback = format!("http://127.0.0.1:{}/handoff?token={token}", info.port);
        send_handoff_payload(&loopback, payload.clone())
            .await
            .expect("handoff POST should succeed");

        let ok_latest = client
            .get(format!("http://127.0.0.1:{}/handoff/latest", info.port))
            .header("X-Nuvio-Token", &token)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_latest.status(), reqwest_013::StatusCode::OK);

        let received = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("should receive handoff")
            .expect("channel open");
        assert_eq!(received.title, payload.title);
        assert_eq!(received.position_ms, 420_000);
        manager.stop_receiver().await;
    }
}
