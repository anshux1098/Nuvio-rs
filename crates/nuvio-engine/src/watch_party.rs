//! Clean-room Watch Party synchronized playback coordinator (built-in Axum WS host + relay client).

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::ws::{Message as AxumWsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch, Mutex, RwLock};
use tokio_tungstenite::tungstenite::Message as ClientWsMessage;

use crate::error::{EngineError, EngineResult};

const MAX_CHAT_CHARS: usize = 500;
const MAX_PEERS_PER_ROOM: usize = 32;
const MAX_INCOMING_FRAME_BYTES: usize = 8 * 1024;
const WS_HARD_FRAME_LIMIT_BYTES: usize = 64 * 1024;
const WS_PING_INTERVAL: Duration = Duration::from_secs(30);
const WS_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(5);
const RATE_LIMIT_MAX_MSGS: usize = 40;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn generate_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let r: u32 = rand::random();
    format!("{prefix}-{:x}-{:04x}", (nanos & 0xffff_ffff) as u32, r & 0xffff)
}

fn normalize_room_code(raw: Option<String>) -> String {
    let cleaned = raw
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect::<String>();
    if cleaned.is_empty() {
        let code: u16 = rand::random();
        format!("NUVIO-{code:04X}")
    } else {
        cleaned
    }
}

/// Normalizes a user-provided WebSocket server URL (`ws://` or `wss://`).
pub fn normalize_ws_server_url(raw: &str) -> EngineResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::Resolution(
            "Watch Party server URL cannot be empty".to_string(),
        ));
    }
    let with_scheme = if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        trimmed.to_string()
    } else if trimmed.contains('/') {
        format!("ws://{trimmed}")
    } else {
        format!("ws://{trimmed}/ws")
    };

    let parsed = url::Url::parse(&with_scheme)
        .map_err(|e| EngineError::Resolution(format!("invalid Watch Party URL: {e}")))?;
    if parsed.scheme() != "ws" && parsed.scheme() != "wss" {
        return Err(EngineError::Resolution(
            "Watch Party URL must use ws:// or wss://".to_string(),
        ));
    }
    Ok(parsed.to_string())
}

/// Synchronized player timeline payload exchanged between Watch Party peers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchPartySyncPayload {
    pub playing: bool,
    pub position_sec: f64,
    pub speed: f64,
    pub video_id: Option<String>,
    pub title: Option<String>,
    pub sent_at_ms: i64,
}

/// JSON message envelope sent over the Watch Party WebSocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WatchPartyWireMessage {
    Join {
        room_code: String,
        nickname: String,
        client_id: String,
    },
    Welcome {
        room_code: String,
        client_id: String,
        peer_count: usize,
        state: Option<WatchPartySyncPayload>,
    },
    PeerEvent {
        room_code: String,
        nickname: String,
        peer_count: usize,
        kind: String,
    },
    Sync {
        room_code: String,
        sender_id: String,
        sender_name: String,
        state: WatchPartySyncPayload,
    },
    Chat {
        room_code: String,
        sender_id: String,
        sender_name: String,
        text: String,
        ts_ms: i64,
    },
    Error {
        message: String,
    },
}

/// Snapshot of the current Watch Party session state for UI display.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WatchPartyStatus {
    pub connected: bool,
    pub is_host: bool,
    pub room_code: Option<String>,
    pub server_url: Option<String>,
    pub share_url: Option<String>,
    pub nickname: String,
    pub client_id: String,
    pub peer_count: usize,
}

/// Frontend notification events emitted by [`WatchPartyManager`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum WatchPartyUiEvent {
    StatusChanged {
        status: WatchPartyStatus,
    },
    RemoteSync {
        sender_id: String,
        sender_name: String,
        state: WatchPartySyncPayload,
    },
    ChatMessage {
        sender_name: String,
        text: String,
        ts_ms: i64,
    },
    Notice {
        message: String,
    },
}

enum OutgoingFrame {
    Text(String),
    Ping(Vec<u8>),
}

#[derive(Default)]
struct RoomState {
    peers: HashMap<String, (String, mpsc::UnboundedSender<OutgoingFrame>)>,
    last_state: Option<WatchPartySyncPayload>,
}

#[derive(Clone)]
struct HostHub {
    rooms: Arc<RwLock<HashMap<String, RoomState>>>,
    shutdown_rx: watch::Receiver<bool>,
}

struct ActiveHost {
    shutdown_tx: watch::Sender<bool>,
    _local_addr: SocketAddr,
}

struct ActiveClient {
    outgoing_tx: mpsc::UnboundedSender<WatchPartyWireMessage>,
    shutdown_tx: watch::Sender<bool>,
    status: WatchPartyStatus,
}

/// Manages optional local Watch Party hosting and client relay synchronization.
#[derive(Clone)]
pub struct WatchPartyManager {
    host: Arc<Mutex<Option<ActiveHost>>>,
    client: Arc<Mutex<Option<ActiveClient>>>,
    op_lock: Arc<Mutex<()>>,
    ui_tx: mpsc::UnboundedSender<WatchPartyUiEvent>,
}

impl std::fmt::Debug for WatchPartyManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchPartyManager").finish_non_exhaustive()
    }
}

impl WatchPartyManager {
    /// Creates a manager and returns its frontend event receiver.
    pub fn new() -> (Self, mpsc::UnboundedReceiver<WatchPartyUiEvent>) {
        let (ui_tx, ui_rx) = mpsc::unbounded_channel();
        let mgr = Self {
            host: Arc::new(Mutex::new(None)),
            client: Arc::new(Mutex::new(None)),
            op_lock: Arc::new(Mutex::new(())),
            ui_tx,
        };
        (mgr, ui_rx)
    }

    /// Starts a built-in WebSocket room server and connects the host as the first peer.
    pub async fn host_room(
        &self,
        room_code: Option<String>,
        nickname: String,
        port: Option<u16>,
    ) -> EngineResult<WatchPartyStatus> {
        let _op_guard = self.op_lock.lock().await;
        self.leave_unlocked().await;

        let normalized_room = normalize_room_code(room_code);
        let bind_port = port.unwrap_or(0);
        let listener = TcpListener::bind(("0.0.0.0", bind_port)).await?;
        let local_addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let hub = HostHub {
            rooms: Arc::new(RwLock::new(HashMap::new())),
            shutdown_rx: shutdown_rx.clone(),
        };
        let router = Router::new()
            .route("/ws", get(handle_ws_upgrade))
            .with_state(hub);

        let mut server_shutdown = shutdown_rx;
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    wait_shutdown(&mut server_shutdown).await;
                })
                .await;
        });

        *self.host.lock().await = Some(ActiveHost {
            shutdown_tx,
            _local_addr: local_addr,
        });

        let connect_url = format!("ws://127.0.0.1:{}/ws", local_addr.port());
        let lan_ip = discover_lan_ip().await.unwrap_or_else(|| "127.0.0.1".to_string());
        let share_url = format!("ws://{lan_ip}:{}/ws", local_addr.port());

        match self
            .connect_internal(connect_url, Some(share_url), normalized_room, nickname, true)
            .await
        {
            Ok(status) => Ok(status),
            Err(err) => {
                self.stop_host_only().await;
                Err(err)
            }
        }
    }

    /// Connects to an external or LAN Watch Party WebSocket server (`ws://` or `wss://`).
    pub async fn join_room(
        &self,
        server_url: String,
        room_code: String,
        nickname: String,
    ) -> EngineResult<WatchPartyStatus> {
        let _op_guard = self.op_lock.lock().await;
        self.leave_unlocked().await;

        let normalized_url = normalize_ws_server_url(&server_url)?;
        let normalized_room = normalize_room_code(Some(room_code));
        self.connect_internal(normalized_url, None, normalized_room, nickname, false)
            .await
    }

    /// Broadcasts the local player's playback state to peers in the room.
    pub async fn send_sync(&self, state: WatchPartySyncPayload) -> EngineResult<()> {
        let guard = self.client.lock().await;
        let Some(active) = guard.as_ref() else {
            return Err(EngineError::NotFound("not connected to a Watch Party room".to_string()));
        };
        let room_code = active.status.room_code.clone().unwrap_or_default();
        let msg = WatchPartyWireMessage::Sync {
            room_code,
            sender_id: active.status.client_id.clone(),
            sender_name: active.status.nickname.clone(),
            state,
        };
        active
            .outgoing_tx
            .send(msg)
            .map_err(|_| EngineError::Resolution("Watch Party connection closed".to_string()))
    }

    /// Sends a chat message to the active Watch Party room.
    pub async fn send_chat(&self, text: String) -> EngineResult<()> {
        let trimmed: String = text.trim().chars().take(MAX_CHAT_CHARS).collect();
        if trimmed.is_empty() {
            return Ok(());
        }
        let guard = self.client.lock().await;
        let Some(active) = guard.as_ref() else {
            return Err(EngineError::NotFound("not connected to a Watch Party room".to_string()));
        };
        let room_code = active.status.room_code.clone().unwrap_or_default();
        let msg = WatchPartyWireMessage::Chat {
            room_code,
            sender_id: active.status.client_id.clone(),
            sender_name: active.status.nickname.clone(),
            text: trimmed,
            ts_ms: now_ms(),
        };
        active
            .outgoing_tx
            .send(msg)
            .map_err(|_| EngineError::Resolution("Watch Party connection closed".to_string()))
    }

    /// Disconnects from any joined room and shuts down any locally hosted room server.
    pub async fn leave(&self) {
        let _op_guard = self.op_lock.lock().await;
        self.leave_unlocked().await;
    }

    async fn leave_unlocked(&self) {
        if let Some(active) = self.client.lock().await.take() {
            let _ = active.shutdown_tx.send(true);
        }
        self.stop_host_only().await;
        let _ = self.ui_tx.send(WatchPartyUiEvent::StatusChanged {
            status: WatchPartyStatus::default(),
        });
    }

    /// Returns the current Watch Party connection status.
    pub async fn status(&self) -> WatchPartyStatus {
        self.client
            .lock()
            .await
            .as_ref()
            .map(|c| c.status.clone())
            .unwrap_or_default()
    }

    async fn stop_host_only(&self) {
        if let Some(host) = self.host.lock().await.take() {
            let _ = host.shutdown_tx.send(true);
        }
    }

    async fn connect_internal(
        &self,
        server_url: String,
        share_url: Option<String>,
        room_code: String,
        nickname_raw: String,
        is_host: bool,
    ) -> EngineResult<WatchPartyStatus> {
        let nickname = {
            let trimmed = nickname_raw.trim();
            if trimmed.is_empty() {
                "Guest".to_string()
            } else {
                trimmed.chars().take(32).collect()
            }
        };
        let client_id = generate_id("peer");

        let (ws_stream, _) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(&server_url),
        )
        .await
        .map_err(|_| EngineError::Resolution("Watch Party connection timed out".to_string()))?
        .map_err(|e| EngineError::Resolution(format!("Watch Party connect failed: {e}")))?;

        let (mut ws_sink, mut ws_source) = ws_stream.split();
        let join_msg = WatchPartyWireMessage::Join {
            room_code: room_code.clone(),
            nickname: nickname.clone(),
            client_id: client_id.clone(),
        };
        let join_json = serde_json::to_string(&join_msg)
            .map_err(|e| EngineError::Resolution(format!("serialize join failed: {e}")))?;
        ws_sink
            .send(ClientWsMessage::Text(join_json.into()))
            .await
            .map_err(|e| EngineError::Resolution(format!("failed to send Watch Party join: {e}")))?;

        let (outgoing_tx, mut outgoing_rx) = mpsc::unbounded_channel::<WatchPartyWireMessage>();
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let initial_status = WatchPartyStatus {
            connected: true,
            is_host,
            room_code: Some(room_code),
            server_url: Some(server_url),
            share_url,
            nickname,
            client_id: client_id.clone(),
            peer_count: 1,
        };

        *self.client.lock().await = Some(ActiveClient {
            outgoing_tx,
            shutdown_tx,
            status: initial_status.clone(),
        });

        let _ = self.ui_tx.send(WatchPartyUiEvent::StatusChanged {
            status: initial_status.clone(),
        });

        let client_state = Arc::clone(&self.client);
        let ui_tx = self.ui_tx.clone();
        let own_client_id = client_id;

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = wait_shutdown(&mut shutdown_rx) => {
                        let _ = ws_sink.close().await;
                        break;
                    }
                    maybe_out = outgoing_rx.recv() => {
                        match maybe_out {
                            Some(msg) => {
                                if let Ok(json) = serde_json::to_string(&msg) {
                                    if ws_sink.send(ClientWsMessage::Text(json.into())).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            None => break,
                        }
                    }
                    maybe_in = ws_source.next() => {
                        match maybe_in {
                            Some(Ok(ClientWsMessage::Text(text))) => {
                                if let Ok(wire) = serde_json::from_str::<WatchPartyWireMessage>(&text) {
                                    match wire {
                                        WatchPartyWireMessage::Welcome { peer_count, state, .. } => {
                                            if let Some(active) = client_state.lock().await.as_mut() {
                                                active.status.peer_count = peer_count;
                                                let _ = ui_tx.send(WatchPartyUiEvent::StatusChanged {
                                                    status: active.status.clone(),
                                                });
                                            }
                                            if let Some(sync_state) = state {
                                                let _ = ui_tx.send(WatchPartyUiEvent::RemoteSync {
                                                    sender_id: "host".to_string(),
                                                    sender_name: "Room Host".to_string(),
                                                    state: sync_state,
                                                });
                                            }
                                        }
                                        WatchPartyWireMessage::PeerEvent { nickname, peer_count, kind, .. } => {
                                            if let Some(active) = client_state.lock().await.as_mut() {
                                                active.status.peer_count = peer_count;
                                                let _ = ui_tx.send(WatchPartyUiEvent::StatusChanged {
                                                    status: active.status.clone(),
                                                });
                                            }
                                            let verb = if kind == "left" { "left" } else { "joined" };
                                            let _ = ui_tx.send(WatchPartyUiEvent::Notice {
                                                message: format!("{nickname} {verb} the Watch Party"),
                                            });
                                        }
                                        WatchPartyWireMessage::Sync { sender_id, sender_name, state, .. } => {
                                            if sender_id != own_client_id {
                                                let _ = ui_tx.send(WatchPartyUiEvent::RemoteSync {
                                                    sender_id,
                                                    sender_name,
                                                    state,
                                                });
                                            }
                                        }
                                        WatchPartyWireMessage::Chat { sender_name, text, ts_ms, .. } => {
                                            let _ = ui_tx.send(WatchPartyUiEvent::ChatMessage {
                                                sender_name,
                                                text,
                                                ts_ms,
                                            });
                                        }
                                        WatchPartyWireMessage::Error { message } => {
                                            let _ = ui_tx.send(WatchPartyUiEvent::Notice { message });
                                        }
                                        WatchPartyWireMessage::Join { .. } => {}
                                    }
                                }
                            }
                            Some(Ok(ClientWsMessage::Ping(payload))) => {
                                if ws_sink.send(ClientWsMessage::Pong(payload)).await.is_err() {
                                    break;
                                }
                            }
                            Some(Ok(ClientWsMessage::Close(_))) | Some(Err(_)) | None => {
                                break;
                            }
                            Some(Ok(_)) => {}
                        }
                    }
                }
            }

            let mut guard = client_state.lock().await;
            if let Some(active) = guard.as_ref() {
                if active.status.client_id == own_client_id {
                    guard.take();
                    let _ = ui_tx.send(WatchPartyUiEvent::StatusChanged {
                        status: WatchPartyStatus::default(),
                    });
                    let _ = ui_tx.send(WatchPartyUiEvent::Notice {
                        message: "Disconnected from Watch Party".to_string(),
                    });
                }
            }
        });

        Ok(initial_status)
    }
}

async fn wait_shutdown(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    let _ = rx.wait_for(|v| *v).await;
}

async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    State(hub): State<HostHub>,
) -> impl IntoResponse {
    ws.max_frame_size(WS_HARD_FRAME_LIMIT_BYTES)
        .max_message_size(WS_HARD_FRAME_LIMIT_BYTES)
        .on_upgrade(move |socket| handle_host_socket(socket, hub))
}

async fn handle_host_socket(socket: WebSocket, hub: HostHub) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (peer_tx, mut peer_rx) = mpsc::unbounded_channel::<OutgoingFrame>();
    let mut host_shutdown_rx = hub.shutdown_rx.clone();

    let writer_task = tokio::spawn(async move {
        while let Some(frame) = peer_rx.recv().await {
            let ws_msg = match frame {
                OutgoingFrame::Text(msg) => AxumWsMessage::Text(msg.into()),
                OutgoingFrame::Ping(payload) => AxumWsMessage::Ping(payload.into()),
            };
            if ws_tx.send(ws_msg).await.is_err() {
                break;
            }
        }
        let _ = ws_tx.close().await;
    });

    let mut joined: Option<(String, String, String)> = None;
    let mut last_activity = tokio::time::Instant::now();
    let mut msg_timestamps: VecDeque<tokio::time::Instant> = VecDeque::new();
    let mut ping_interval = tokio::time::interval_at(
        tokio::time::Instant::now() + WS_PING_INTERVAL,
        WS_PING_INTERVAL,
    );
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        let frame = tokio::select! {
            _ = wait_shutdown(&mut host_shutdown_rx) => break,
            _ = ping_interval.tick() => {
                if last_activity.elapsed() >= WS_IDLE_TIMEOUT {
                    break;
                }
                if peer_tx.send(OutgoingFrame::Ping(Vec::new())).is_err() {
                    break;
                }
                continue;
            }
            next = ws_rx.next() => match next {
                Some(Ok(f)) => f,
                _ => break,
            }
        };

        last_activity = tokio::time::Instant::now();

        let text = match frame {
            AxumWsMessage::Text(text) => text,
            AxumWsMessage::Close(_) => break,
            AxumWsMessage::Binary(bin) => {
                if bin.len() > MAX_INCOMING_FRAME_BYTES {
                    if let Ok(err_json) = serde_json::to_string(&WatchPartyWireMessage::Error {
                        message: "message too large (max 8 KiB)".to_string(),
                    }) {
                        let _ = peer_tx.send(OutgoingFrame::Text(err_json));
                    }
                }
                continue;
            }
            AxumWsMessage::Pong(_) | AxumWsMessage::Ping(_) => continue,
        };

        if text.len() > MAX_INCOMING_FRAME_BYTES {
            if let Ok(err_json) = serde_json::to_string(&WatchPartyWireMessage::Error {
                message: "message too large (max 8 KiB)".to_string(),
            }) {
                let _ = peer_tx.send(OutgoingFrame::Text(err_json));
            }
            continue;
        }

        let now = tokio::time::Instant::now();
        while let Some(&front) = msg_timestamps.front() {
            if now.duration_since(front) >= RATE_LIMIT_WINDOW {
                msg_timestamps.pop_front();
            } else {
                break;
            }
        }
        if msg_timestamps.len() >= RATE_LIMIT_MAX_MSGS {
            if let Ok(err_json) = serde_json::to_string(&WatchPartyWireMessage::Error {
                message: "rate limit exceeded; slow down".to_string(),
            }) {
                let _ = peer_tx.send(OutgoingFrame::Text(err_json));
            }
            continue;
        }
        msg_timestamps.push_back(now);

        let Ok(wire) = serde_json::from_str::<WatchPartyWireMessage>(&text) else {
            continue;
        };

        match wire {
            WatchPartyWireMessage::Join {
                room_code,
                nickname,
                client_id,
            } => {
                if let Some((prev_code, prev_id, prev_nick)) = joined.take() {
                    remove_peer_from_room(&hub, &prev_code, &prev_id, &prev_nick).await;
                }

                let code = normalize_room_code(Some(room_code));
                let clean_nick: String = nickname.trim().chars().take(32).collect();
                let clean_nick = if clean_nick.is_empty() {
                    "Guest".to_string()
                } else {
                    clean_nick
                };
                let clean_client_id: String = client_id.trim().chars().take(64).collect();
                if clean_client_id.is_empty() {
                    if let Ok(err_json) = serde_json::to_string(&WatchPartyWireMessage::Error {
                        message: "client_id cannot be empty".to_string(),
                    }) {
                        let _ = peer_tx.send(OutgoingFrame::Text(err_json));
                    }
                    continue;
                }
                let join_result = {
                    let mut rooms = hub.rooms.write().await;
                    let room = rooms.entry(code.clone()).or_default();
                    if room.peers.contains_key(&clean_client_id) {
                        Err("client_id is already in use in this room".to_string())
                    } else if room.peers.len() >= MAX_PEERS_PER_ROOM {
                        Err("Watch Party room is full".to_string())
                    } else {
                        room.peers
                            .insert(clean_client_id.clone(), (clean_nick.clone(), peer_tx.clone()));
                        let count = room.peers.len();
                        let recipients = room
                            .peers
                            .iter()
                            .filter(|(id, _)| *id != &clean_client_id)
                            .map(|(_, (_, tx))| tx.clone())
                            .collect::<Vec<_>>();
                        Ok((count, room.last_state.clone(), recipients))
                    }
                };
                let (peer_count, last_state, existing_peers) = match join_result {
                    Ok(ok) => ok,
                    Err(message) => {
                        if let Ok(err_json) =
                            serde_json::to_string(&WatchPartyWireMessage::Error { message })
                        {
                            let _ = peer_tx.send(OutgoingFrame::Text(err_json));
                        }
                        continue;
                    }
                };

                joined = Some((code.clone(), clean_client_id.clone(), clean_nick.clone()));

                if let Ok(welcome_json) = serde_json::to_string(&WatchPartyWireMessage::Welcome {
                    room_code: code.clone(),
                    client_id: clean_client_id,
                    peer_count,
                    state: last_state,
                }) {
                    let _ = peer_tx.send(OutgoingFrame::Text(welcome_json));
                }

                if let Ok(event_json) = serde_json::to_string(&WatchPartyWireMessage::PeerEvent {
                    room_code: code,
                    nickname: clean_nick,
                    peer_count,
                    kind: "joined".to_string(),
                }) {
                    for tx in existing_peers {
                        let _ = tx.send(OutgoingFrame::Text(event_json.clone()));
                    }
                }
            }
            WatchPartyWireMessage::Sync { state, .. } => {
                let Some((ref code, ref client_id, ref nick)) = joined else {
                    continue;
                };
                let recipients = {
                    let mut rooms = hub.rooms.write().await;
                    if let Some(room) = rooms.get_mut(code) {
                        room.last_state = Some(state.clone());
                        room.peers
                            .iter()
                            .filter(|(id, _)| *id != client_id)
                            .map(|(_, (_, tx))| tx.clone())
                            .collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    }
                };
                if let Ok(json) = serde_json::to_string(&WatchPartyWireMessage::Sync {
                    room_code: code.clone(),
                    sender_id: client_id.clone(),
                    sender_name: nick.clone(),
                    state,
                }) {
                    for tx in recipients {
                        let _ = tx.send(OutgoingFrame::Text(json.clone()));
                    }
                }
            }
            WatchPartyWireMessage::Chat { text, ts_ms, .. } => {
                let Some((ref code, ref client_id, ref nick)) = joined else {
                    continue;
                };
                let capped_text: String = text.trim().chars().take(MAX_CHAT_CHARS).collect();
                if capped_text.is_empty() {
                    continue;
                }
                let recipients = {
                    let rooms = hub.rooms.read().await;
                    rooms
                        .get(code)
                        .map(|room| {
                            room.peers
                                .values()
                                .map(|(_, tx)| tx.clone())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                };
                if let Ok(json) = serde_json::to_string(&WatchPartyWireMessage::Chat {
                    room_code: code.clone(),
                    sender_id: client_id.clone(),
                    sender_name: nick.clone(),
                    text: capped_text,
                    ts_ms,
                }) {
                    for tx in recipients {
                        let _ = tx.send(OutgoingFrame::Text(json.clone()));
                    }
                }
            }
            _ => {}
        }
    }

    if let Some((code, client_id, nickname)) = joined {
        remove_peer_from_room(&hub, &code, &client_id, &nickname).await;
    }

    drop(peer_tx);
    let _ = tokio::time::timeout(Duration::from_millis(250), writer_task).await;
}

async fn remove_peer_from_room(hub: &HostHub, code: &str, client_id: &str, nickname: &str) {
    let (remaining_count, recipients) = {
        let mut rooms = hub.rooms.write().await;
        if let Some(room) = rooms.get_mut(code) {
            room.peers.remove(client_id);
            let count = room.peers.len();
            let txs = room
                .peers
                .values()
                .map(|(_, tx)| tx.clone())
                .collect::<Vec<_>>();
            if count == 0 {
                rooms.remove(code);
            }
            (count, txs)
        } else {
            (0, Vec::new())
        }
    };

    if let Ok(event_json) = serde_json::to_string(&WatchPartyWireMessage::PeerEvent {
        room_code: code.to_string(),
        nickname: nickname.to_string(),
        peer_count: remaining_count,
        kind: "left".to_string(),
    }) {
        for tx in recipients {
            let _ = tx.send(OutgoingFrame::Text(event_json.clone()));
        }
    }
}

async fn discover_lan_ip() -> Option<String> {
    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect("8.8.8.8:80").await.ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_ws_urls_and_room_codes() {
        assert_eq!(
            normalize_ws_server_url("192.168.1.10:9000").unwrap(),
            "ws://192.168.1.10:9000/ws"
        );
        assert_eq!(
            normalize_ws_server_url("https://relay.example.com/party").unwrap(),
            "wss://relay.example.com/party"
        );
        assert_eq!(normalize_room_code(Some(" movie-1! ".into())), "MOVIE-1");
    }

    #[tokio::test]
    async fn host_and_guest_sync_and_chat_roundtrip() {
        let (host_mgr, mut host_rx) = WatchPartyManager::new();
        let (guest_mgr, mut guest_rx) = WatchPartyManager::new();

        let host_status = host_mgr
            .host_room(Some("TESTROOM".into()), "HostUser".into(), None)
            .await
            .expect("host room");
        assert!(host_status.connected);
        assert!(host_status.is_host);
        assert_eq!(host_status.room_code.as_deref(), Some("TESTROOM"));

        let connect_url = host_status.server_url.clone().unwrap();
        let guest_status = guest_mgr
            .join_room(connect_url, "TESTROOM".into(), "GuestUser".into())
            .await
            .expect("join room");
        assert!(guest_status.connected);
        assert!(!guest_status.is_host);

        host_mgr
            .send_sync(WatchPartySyncPayload {
                playing: true,
                position_sec: 123.5,
                speed: 1.0,
                video_id: Some("tt0133093".into()),
                title: Some("The Matrix".into()),
                sent_at_ms: 1000,
            })
            .await
            .expect("send sync");

        let mut got_sync = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(WatchPartyUiEvent::RemoteSync { state, .. })) =
                tokio::time::timeout(Duration::from_millis(500), guest_rx.recv()).await
            {
                assert!(state.playing);
                assert!((state.position_sec - 123.5).abs() < 0.01);
                got_sync = true;
                break;
            }
        }
        assert!(got_sync, "guest should receive remote sync payload");

        guest_mgr
            .send_chat("Hello party!".into())
            .await
            .expect("send chat");

        let mut got_chat = false;
        let deadline_chat = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline_chat {
            if let Ok(Some(WatchPartyUiEvent::ChatMessage {
                sender_name, text, ..
            })) = tokio::time::timeout(Duration::from_millis(500), host_rx.recv()).await
            {
                assert_eq!(sender_name, "GuestUser");
                assert_eq!(text, "Hello party!");
                got_chat = true;
                break;
            }
        }
        assert!(got_chat, "host should receive guest chat");

        guest_mgr.leave().await;
        host_mgr.leave().await;
    }

    #[tokio::test]
    async fn host_rejects_oversized_incoming_frame_cleanly() {
        let (host_mgr, _host_rx) = WatchPartyManager::new();
        let host_status = host_mgr
            .host_room(Some("SIZECHK".into()), "Host".into(), None)
            .await
            .expect("host room");
        let url = host_status.server_url.clone().unwrap();

        let (ws, _) = tokio_tungstenite::connect_async(&url)
            .await
            .expect("raw ws connect");
        let (mut sink, mut source) = ws.split();

        let big = "A".repeat(MAX_INCOMING_FRAME_BYTES + 128);
        sink.send(ClientWsMessage::Text(big.into()))
            .await
            .expect("send oversized frame");

        let reply = tokio::time::timeout(Duration::from_secs(3), source.next())
            .await
            .expect("error frame timeout")
            .expect("stream open")
            .expect("ws ok");
        let ClientWsMessage::Text(text) = reply else {
            panic!("expected text error frame");
        };
        let wire: WatchPartyWireMessage = serde_json::from_str(&text).expect("valid wire json");
        match wire {
            WatchPartyWireMessage::Error { message } => {
                assert!(message.contains("too large"), "unexpected error: {message}");
            }
            other => panic!("expected Error frame, got {other:?}"),
        }

        host_mgr.leave().await;
    }
}
