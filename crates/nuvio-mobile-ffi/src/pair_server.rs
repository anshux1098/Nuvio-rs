//! Temporary LAN QR Companion HTTP server so phones can push Addon / WebDAV / Watch Party URLs to Android TV.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, Mutex};

const TOKEN_HEADER: &str = "x-nuvio-token";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairInputPayload {
    pub kind: String,
    pub value: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairSubmitBody {
    kind: String,
    value: String,
    username: Option<String>,
    password: Option<String>,
    token: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PairQuery {
    t: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairServerInfo {
    pub pair_url: String,
    pub port: u16,
}

#[derive(Clone)]
struct PairState {
    tx: mpsc::UnboundedSender<PairInputPayload>,
    token: String,
}

struct RunningPair {
    shutdown_tx: watch::Sender<bool>,
}

#[derive(Clone, Default)]
pub struct PairServerController {
    running: Arc<Mutex<Option<RunningPair>>>,
}

impl PairServerController {
    pub async fn start(
        &self,
        event_tx: mpsc::UnboundedSender<PairInputPayload>,
    ) -> Result<PairServerInfo, String> {
        self.stop().await;

        let listener = TcpListener::bind(("0.0.0.0", 0))
            .await
            .map_err(|e| format!("failed to bind LAN pairing server: {e}"))?;
        let addr: SocketAddr = listener
            .local_addr()
            .map_err(|e| format!("failed to resolve pairing addr: {e}"))?;
        let lan_ip = discover_lan_ip().await.unwrap_or_else(|| "127.0.0.1".to_string());
        let token = generate_pair_token();
        let info = PairServerInfo {
            pair_url: format!("http://{lan_ip}:{}/pair?t={token}", addr.port()),
            port: addr.port(),
        };

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let router = Router::new()
            .route("/pair", get(handle_pair_page).post(handle_pair_submit))
            .with_state(PairState { tx: event_tx, token });

        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    if !*shutdown_rx.borrow() {
                        let _ = shutdown_rx.wait_for(|v| *v).await;
                    }
                })
                .await;
        });

        *self.running.lock().await = Some(RunningPair { shutdown_tx });

        Ok(info)
    }

    pub async fn stop(&self) {
        if let Some(prev) = self.running.lock().await.take() {
            let _ = prev.shutdown_tx.send(true);
        }
    }
}

fn generate_pair_token() -> String {
    let full = nuvio_engine::p2p::generate_session_id();
    full.chars().take(16).collect()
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

fn extract_header_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(TOKEN_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn is_cross_origin(headers: &HeaderMap) -> bool {
    let Some(origin_raw) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let origin = origin_raw.trim();
    if origin.is_empty() || origin.eq_ignore_ascii_case("null") {
        return true;
    }
    let Some(host_raw) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let Ok(parsed) = url::Url::parse(origin) else {
        return true;
    };
    let Some(origin_host) = parsed.host_str() else {
        return true;
    };
    let origin_authority = match parsed.port() {
        Some(port) => format!("{origin_host}:{port}"),
        None => origin_host.to_string(),
    };
    !origin_authority.eq_ignore_ascii_case(host_raw.trim())
}

async fn handle_pair_page(
    State(state): State<PairState>,
    Query(query): Query<PairQuery>,
) -> impl IntoResponse {
    let provided = query.t.as_deref().map(str::trim).unwrap_or("");
    if !constant_time_eq(provided, &state.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Html(
                "<!doctype html><html><body style=\"background:#08090C;color:#F5F5F7;font-family:sans-serif;padding:24px\"><h1>Unauthorized</h1><p>Scan the QR code shown on your TV to open an authorized pairing link.</p></body></html>"
                    .to_string(),
            ),
        )
            .into_response();
    }
    let rendered = PAIR_PAGE_HTML.replace("__NUVIO_PAIR_TOKEN__", &state.token);
    (StatusCode::OK, Html(rendered)).into_response()
}

async fn handle_pair_submit(
    State(state): State<PairState>,
    Query(query): Query<PairQuery>,
    headers: HeaderMap,
    Json(payload): Json<PairSubmitBody>,
) -> impl IntoResponse {
    if is_cross_origin(&headers) {
        return (StatusCode::FORBIDDEN, "Cross-origin request rejected").into_response();
    }
    let candidate = query
        .t
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| extract_header_token(&headers))
        .or_else(|| payload.token.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("");
    if !constant_time_eq(candidate, &state.token) {
        return (StatusCode::UNAUTHORIZED, "Invalid or missing pairing token").into_response();
    }
    if payload.value.trim().is_empty() {
        return (StatusCode::BAD_REQUEST, "Empty input value").into_response();
    }
    let clean = PairInputPayload {
        kind: payload.kind.trim().to_string(),
        value: payload.value.trim().to_string(),
        username: payload.username.map(|u| u.trim().to_string()).filter(|u| !u.is_empty()),
        password: payload.password.filter(|p| !p.is_empty()),
    };
    let _ = state.tx.send(clean);
    (StatusCode::OK, "Sent to Nuvio TV").into_response()
}

async fn discover_lan_ip() -> Option<String> {
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect("8.8.8.8:80").await.ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

const PAIR_PAGE_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Nuvio TV Companion Input</title>
<style>
  body { margin:0; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif; background:#08090C; color:#F5F5F7; padding:24px; }
  .card { max-width:460px; margin:20px auto; background:#141720; border:1px solid rgba(255,255,255,.12); border-radius:20px; padding:24px; }
  h1 { margin:0 0 6px; font-size:20px; }
  p { margin:0 0 18px; color:rgba(255,255,255,.65); font-size:13px; }
  .warn { margin:0 0 14px; padding:10px 12px; border-radius:10px; background:rgba(245,158,11,.14); border:1px solid rgba(245,158,11,.35); color:#FCD34D; font-size:12px; line-height:1.4; }
  label { display:block; font-size:12px; color:rgba(255,255,255,.75); margin:12px 0 6px; }
  select,input { width:100%; box-sizing:border-box; padding:11px 12px; border-radius:12px; border:1px solid rgba(255,255,255,.14); background:#0B0D12; color:#fff; font-size:14px; }
  button { margin-top:16px; width:100%; padding:12px; border-radius:999px; border:0; background:#0A84FF; color:#fff; font-weight:600; font-size:15px; cursor:pointer; }
  .msg { margin-top:14px; font-size:13px; min-height:20px; color:#6EE7B7; }
</style>
</head>
<body>
  <div class="card">
    <h1>Send URL to Nuvio TV</h1>
    <p>Paste a Stremio addon manifest URL, WebDAV stream URL, or Watch Party relay address.</p>
    <div class="warn">Local Wi-Fi only: credentials entered here are sent unencrypted over your local network. Only use on a trusted private Wi-Fi network.</div>
    <input id="pairToken" type="hidden" value="__NUVIO_PAIR_TOKEN__" />
    <label>Type</label>
    <select id="kind" onchange="toggleAuth()">
      <option value="addon">Stremio Addon Manifest URL</option>
      <option value="webdav">HTTP / WebDAV Stream URL</option>
      <option value="watch_party">Watch Party WebSocket URL</option>
    </select>
    <label>URL</label>
    <input id="val" type="url" placeholder="https://example.com/manifest.json" />
    <div id="authFields" style="display:none">
      <label>Username (Optional)</label>
      <input id="user" type="text" />
      <label>Password (Optional)</label>
      <input id="pass" type="password" />
    </div>
    <button onclick="send()">Send to TV</button>
    <div id="msg" class="msg"></div>
  </div>
  <script>
    function toggleAuth(){
      var k=document.getElementById('kind').value;
      document.getElementById('authFields').style.display=(k==='webdav')?'block':'none';
    }
    async function send(){
      var msg=document.getElementById('msg');
      var tok=document.getElementById('pairToken').value||'';
      msg.textContent='Sending...';
      try{
        var r=await fetch('/pair?t='+encodeURIComponent(tok),{method:'POST',headers:{'Content-Type':'application/json','X-Nuvio-Token':tok},body:JSON.stringify({
          kind:document.getElementById('kind').value,
          value:document.getElementById('val').value,
          username:document.getElementById('user').value||null,
          password:document.getElementById('pass').value||null,
          token:tok
        })});
        msg.textContent=r.ok?'Sent! Check your TV screen.':await r.text();
      }catch(e){msg.textContent='Network error: '+e;}
    }
  </script>
</body>
</html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pair_server_requires_token_and_rejects_cross_origin() {
        let controller = PairServerController::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let info = controller.start(tx).await.expect("start pair server");

        let parsed = url::Url::parse(&info.pair_url).expect("valid pair url");
        let token = parsed
            .query_pairs()
            .find(|(k, _)| k == "t")
            .map(|(_, v)| v.into_owned())
            .expect("pair_url must include ?t= token");
        assert_eq!(token.len(), 16);
        assert!(token.chars().all(|c| c.is_ascii_hexdigit()));

        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{}/pair", info.port);

        // GET without token -> 401
        let unauth_page = client.get(&base).send().await.unwrap();
        assert_eq!(unauth_page.status(), reqwest::StatusCode::UNAUTHORIZED);

        // GET with token -> 200 with warning and hidden token field
        let ok_page = client
            .get(format!("{base}?t={token}"))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_page.status(), reqwest::StatusCode::OK);
        let body = ok_page.text().await.unwrap();
        assert!(body.contains("Local Wi-Fi only"));
        assert!(body.contains(&token));

        let payload = serde_json::json!({
            "kind": "addon",
            "value": "https://example.com/manifest.json",
            "username": null,
            "password": null
        });

        // POST without token -> 401
        let unauth_post = client.post(&base).json(&payload).send().await.unwrap();
        assert_eq!(unauth_post.status(), reqwest::StatusCode::UNAUTHORIZED);

        // POST with mismatched Origin -> 403
        let cross_origin = client
            .post(format!("{base}?t={token}"))
            .header("Origin", "https://evil.example")
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(cross_origin.status(), reqwest::StatusCode::FORBIDDEN);

        // POST with valid X-Nuvio-Token header -> 200
        let ok_header = client
            .post(&base)
            .header("X-Nuvio-Token", &token)
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_header.status(), reqwest::StatusCode::OK);
        let received = rx.recv().await.expect("payload received");
        assert_eq!(received.kind, "addon");
        assert_eq!(received.value, "https://example.com/manifest.json");

        // POST with hidden form field `token` in body -> 200
        let mut body_with_token = payload.clone();
        body_with_token["token"] = serde_json::Value::String(token.clone());
        let ok_body = client
            .post(&base)
            .header("Origin", format!("http://127.0.0.1:{}", info.port))
            .json(&body_with_token)
            .send()
            .await
            .unwrap();
        assert_eq!(ok_body.status(), reqwest::StatusCode::OK);
        assert!(rx.recv().await.is_some());

        controller.stop().await;
    }
}
