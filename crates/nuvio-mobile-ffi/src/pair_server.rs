//! Temporary LAN QR Companion HTTP server so phones can push Addon / WebDAV / Watch Party URLs to Android TV.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Json};
use axum::routing::get;
use axum::Router;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairInputPayload {
    pub kind: String,
    pub value: String,
    pub username: Option<String>,
    pub password: Option<String>,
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
        let info = PairServerInfo {
            pair_url: format!("http://{lan_ip}:{}/pair", addr.port()),
            port: addr.port(),
        };

        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let router = Router::new()
            .route("/pair", get(handle_pair_page).post(handle_pair_submit))
            .with_state(PairState { tx: event_tx });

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

async fn handle_pair_page() -> Html<&'static str> {
    Html(PAIR_PAGE_HTML)
}

async fn handle_pair_submit(
    State(state): State<PairState>,
    Json(payload): Json<PairInputPayload>,
) -> impl IntoResponse {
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
      msg.textContent='Sending...';
      try{
        var r=await fetch('/pair',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({
          kind:document.getElementById('kind').value,
          value:document.getElementById('val').value,
          username:document.getElementById('user').value||null,
          password:document.getElementById('pass').value||null
        })});
        msg.textContent=r.ok?'Sent! Check your TV screen.':await r.text();
      }catch(e){msg.textContent='Network error: '+e;}
    }
  </script>
</body>
</html>"#;
