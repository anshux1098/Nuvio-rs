//! Local HTTP bridge exposing range-capable stream and stats endpoints on `127.0.0.1:0`.

use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HOST, RANGE,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tokio_util::io::ReaderStream;

use crate::error::EngineResult;
use crate::p2p::{infer_video_content_type, TorrentEngine, TorrentStats};
use crate::range_ring::{
    build_range_http_client, sanitize_proxy_headers, GlobalBufferBudget, RemoteHttpProxySession,
    DEFAULT_PROXY_IDLE_SECS,
};

pub const STREAM_CHUNK_SIZE: usize = 1024 * 1024;

/// Combined `AsyncRead + AsyncSeek` trait alias for seekable stream readers.
pub trait AsyncReadSeek: AsyncRead + AsyncSeek + Send + Unpin {}
impl<T: AsyncRead + AsyncSeek + Send + Unpin> AsyncReadSeek for T {}

/// Thin `AsyncRead` wrapper that logs time-to-first-byte once per `/stream` GET request.
struct FirstByteLoggingReader<R> {
    inner: R,
    session_prefix: String,
    start: u64,
    total_len: u64,
    started_at: std::time::Instant,
    logged: bool,
}

impl<R: AsyncRead + Unpin> AsyncRead for FirstByteLoggingReader<R> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let res = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if !self.logged {
            if let std::task::Poll::Ready(Ok(())) = &res {
                let n = buf.filled().len().saturating_sub(before);
                if n > 0 {
                    self.logged = true;
                    tracing::info!(
                        session_prefix = %self.session_prefix,
                        start = self.start,
                        total_len = self.total_len,
                        first_chunk_bytes = n,
                        first_byte_ms = self.started_at.elapsed().as_millis() as u64,
                        "[http-bridge] /stream first bytes served"
                    );
                }
            }
        }
        res
    }
}

/// Generic source served by `LocalHttpBridge` (implemented by `TorrentEngine` or test fixtures).
#[async_trait]
pub trait RangeStreamSource: Send + Sync {
    fn content_type(&self) -> &'static str;
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    async fn open_reader(&self) -> EngineResult<Box<dyn AsyncReadSeek>>;
    async fn stats(&self) -> Option<TorrentStats> {
        None
    }
}

/// Seekable local media file backed by `tokio::fs::File` for loopback range streaming.
#[derive(Debug, Clone)]
pub struct LocalFileRangeSource {
    path: std::path::PathBuf,
    total_len: u64,
    content_type: &'static str,
}

impl LocalFileRangeSource {
    pub async fn from_path(path: impl Into<std::path::PathBuf>) -> EngineResult<Self> {
        let path = path.into();
        let meta = tokio::fs::metadata(&path).await?;
        if !meta.is_file() {
            return Err(crate::error::EngineError::Resolution(
                "Dropped path is not a regular file".to_string(),
            ));
        }
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video.mp4");
        let content_type = infer_video_content_type(file_name);
        Ok(Self {
            path,
            total_len: meta.len(),
            content_type,
        })
    }
}

#[async_trait]
impl RangeStreamSource for LocalFileRangeSource {
    fn content_type(&self) -> &'static str {
        self.content_type
    }

    fn len(&self) -> u64 {
        self.total_len
    }

    async fn open_reader(&self) -> EngineResult<Box<dyn AsyncReadSeek>> {
        let file = tokio::fs::File::open(&self.path).await?;
        Ok(Box::new(file))
    }
}

/// Callback trait implemented by the storage/network layer to serve disk-cached artwork.
#[async_trait]
pub trait ImageCacheResolver: Send + Sync {
    async fn fetch_or_get_image(&self, url: &str) -> EngineResult<(Vec<u8>, String)>;
}

#[derive(Clone, Default)]
struct BridgeState {
    expected_port: Option<u16>,
    torrent_engine: Arc<RwLock<Option<Arc<TorrentEngine>>>>,
    custom_sources: Arc<RwLock<HashMap<String, Arc<dyn RangeStreamSource>>>>,
    http_proxies: Arc<RwLock<HashMap<String, Arc<RemoteHttpProxySession>>>>,
    image_resolver: Option<Arc<dyn ImageCacheResolver>>,
}

fn validate_loopback_host(headers: &HeaderMap, expected_port: Option<u16>) -> Result<(), StatusCode> {
    let Some(port) = expected_port else {
        return Ok(());
    };
    let Some(host) = headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        tracing::warn!(
            expected_port = port,
            "[http-bridge] 403 Forbidden: missing or non-ASCII Host header"
        );
        return Err(StatusCode::FORBIDDEN);
    };
    let expected_ip = format!("127.0.0.1:{port}");
    let expected_localhost = format!("localhost:{port}");
    if host.eq_ignore_ascii_case(&expected_ip) || host.eq_ignore_ascii_case(&expected_localhost) {
        Ok(())
    } else {
        tracing::warn!(
            host = %host,
            expected_ip = %expected_ip,
            expected_localhost = %expected_localhost,
            "[http-bridge] 403 Forbidden: rejected Host header"
        );
        Err(StatusCode::FORBIDDEN)
    }
}

/// Running local loopback HTTP bridge server handle.
pub struct LocalHttpBridge {
    addr: SocketAddr,
    torrent_engine: Arc<RwLock<Option<Arc<TorrentEngine>>>>,
    custom_sources: Arc<RwLock<HashMap<String, Arc<dyn RangeStreamSource>>>>,
    http_proxies: Arc<RwLock<HashMap<String, Arc<RemoteHttpProxySession>>>>,
    proxy_budget: Arc<GlobalBufferBudget>,
    http_client: Arc<tokio::sync::OnceCell<reqwest_013::Client>>,
    server_task: Option<tokio::task::JoinHandle<()>>,
}

impl std::fmt::Debug for LocalHttpBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalHttpBridge")
            .field("addr", &self.addr)
            .finish()
    }
}

impl Drop for LocalHttpBridge {
    fn drop(&mut self) {
        if let Some(task) = self.server_task.take() {
            task.abort();
        }
    }
}

impl LocalHttpBridge {
    /// Binds a local loopback TCP listener on `127.0.0.1:0` without spawning the server yet.
    pub async fn bind_loopback() -> EngineResult<(Self, TcpListener)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        Ok((
            Self {
                addr,
                torrent_engine: Arc::new(RwLock::new(None)),
                custom_sources: Arc::new(RwLock::new(HashMap::new())),
                http_proxies: Arc::new(RwLock::new(HashMap::new())),
                proxy_budget: Arc::new(GlobalBufferBudget::default()),
                http_client: Arc::new(tokio::sync::OnceCell::new()),
                server_task: None,
            },
            listener,
        ))
    }

    /// Starts the local loopback HTTP bridge backed by an optional `TorrentEngine`.
    pub async fn start(torrent_engine: Option<Arc<TorrentEngine>>) -> EngineResult<Self> {
        Self::start_with_resolver(torrent_engine, None).await
    }

    /// Starts the local loopback HTTP bridge with an optional `TorrentEngine` and disk image resolver.
    pub async fn start_with_resolver(
        torrent_engine: Option<Arc<TorrentEngine>>,
        image_resolver: Option<Arc<dyn ImageCacheResolver>>,
    ) -> EngineResult<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let torrent_slot = Arc::new(RwLock::new(torrent_engine));
        let custom_sources = Arc::new(RwLock::new(HashMap::new()));
        let http_proxies = Arc::new(RwLock::new(HashMap::new()));
        let proxy_budget = Arc::new(GlobalBufferBudget::default());
        let state = BridgeState {
            expected_port: Some(addr.port()),
            torrent_engine: Arc::clone(&torrent_slot),
            custom_sources: Arc::clone(&custom_sources),
            http_proxies: Arc::clone(&http_proxies),
            image_resolver,
        };
        let app = Self::router_with_state(state);
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Ok(Self {
            addr,
            torrent_engine: torrent_slot,
            custom_sources,
            http_proxies,
            proxy_budget,
            http_client: Arc::new(tokio::sync::OnceCell::new()),
            server_task: Some(server_task),
        })
    }

    /// Attaches a lazily warmed `TorrentEngine` to this already-running bridge.
    pub async fn attach_torrent_engine(&self, engine: Arc<TorrentEngine>) {
        *self.torrent_engine.write().await = Some(engine);
    }

    /// Registers a custom `RangeStreamSource` under `session_id`.
    pub async fn register_source(&self, session_id: String, source: Arc<dyn RangeStreamSource>) {
        self.custom_sources.write().await.insert(session_id, source);
    }

    /// Shared bounded RAM budget used by all in-process HTTP Range proxy sessions.
    pub fn proxy_budget(&self) -> Arc<GlobalBufferBudget> {
        Arc::clone(&self.proxy_budget)
    }

    /// Registers an active `RemoteHttpProxySession` under `session_id`, cancelling any previous
    /// session on overwrite and lazily reaping idle orphaned sessions.
    pub async fn register_http_proxy(
        &self,
        session_id: String,
        session: Arc<RemoteHttpProxySession>,
    ) {
        let mut stale = Vec::new();
        {
            let mut map = self.http_proxies.write().await;
            if let Some(prev) = map.insert(session_id, session) {
                stale.push(prev);
            }
            let expired_keys: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.is_idle_expired(DEFAULT_PROXY_IDLE_SECS))
                .map(|(k, _)| k.clone())
                .collect();
            for key in expired_keys {
                if let Some(old) = map.remove(&key) {
                    stale.push(old);
                }
            }
        }
        for s in stale {
            s.cancel_all();
        }
    }

    /// Lazily reaps expired idle HTTP proxy sessions to free shared `GlobalBufferBudget`.
    async fn reap_expired_http_proxies(&self) {
        let mut stale = Vec::new();
        {
            let mut map = self.http_proxies.write().await;
            let expired_keys: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.is_idle_expired(DEFAULT_PROXY_IDLE_SECS))
                .map(|(k, _)| k.clone())
                .collect();
            for key in expired_keys {
                if let Some(old) = map.remove(&key) {
                    stale.push(old);
                }
            }
        }
        for s in stale {
            s.cancel_all();
        }
    }

    /// Probes `url`, registers an 8-worker parallel Range proxy session, and returns its metadata.
    pub async fn open_and_register_http_proxy(
        &self,
        session_id: String,
        url: String,
        raw_headers: Option<&HashMap<String, String>>,
        known_size: Option<u64>,
    ) -> EngineResult<(String, bool, u64)> {
        self.reap_expired_http_proxies().await;
        let client = self
            .http_client
            .get_or_try_init(|| async { build_range_http_client() })
            .await?
            .clone();
        let headers = sanitize_proxy_headers(raw_headers)?;
        let session = RemoteHttpProxySession::open(
            client,
            url,
            headers,
            known_size,
            Arc::clone(&self.proxy_budget),
        )
        .await?;
        let range_supported = session.range_supported();
        let total_len = session.total_len();
        self.register_http_proxy(session_id.clone(), session).await;
        Ok((self.proxy_url(&session_id), range_supported, total_len))
    }

    /// Returns the full local proxy URL for `session_id`.
    pub fn proxy_url(&self, session_id: &str) -> String {
        format!("http://{}/proxy/{session_id}", self.addr)
    }

    /// Removes a previously registered custom `RangeStreamSource` or HTTP proxy session.
    pub async fn unregister_source(&self, session_id: &str) -> bool {
        let removed_custom = self.custom_sources.write().await.remove(session_id).is_some();
        let removed_proxy = self.http_proxies.write().await.remove(session_id);
        if let Some(session) = removed_proxy {
            session.cancel_all();
            return true;
        }
        removed_custom
    }

    /// Builds a standalone Axum router with no attached torrent engine.
    pub fn router() -> Router {
        Self::router_with_state(BridgeState::default())
    }

    fn router_with_state(state: BridgeState) -> Router {
        Router::new()
            .route("/health", get(handle_health))
            .route("/image", get(handle_image))
            .route("/stream/{session_id}", get(handle_stream).head(handle_stream_head))
            .route(
                "/proxy/{session_id}",
                get(handle_proxy).head(handle_proxy_head),
            )
            .route("/stats/{session_id}", get(handle_stats))
            .with_state(state)
    }

    /// Returns the base loopback origin (`http://127.0.0.1:<port>`).
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Returns the bound loopback socket address (`127.0.0.1:<port>`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns the full local stream URL for `session_id`.
    pub fn stream_url(&self, session_id: &str) -> String {
        format!("http://{}/stream/{session_id}", self.addr)
    }
}

/// Parsed HTTP `Range` request outcome.
enum RangeParseOutcome {
    Partial(u64, u64),
    Unsatisfiable,
    IgnoreUnsupportedUnit,
}

/// Parses an HTTP `Range: bytes=...` header into inclusive `(start, end)` bounds.
fn parse_byte_range(header_value: &str, total_len: u64) -> RangeParseOutcome {
    let trimmed = header_value.trim();
    let Some((unit, spec_raw)) = trimmed.split_once('=') else {
        return RangeParseOutcome::IgnoreUnsupportedUnit;
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return RangeParseOutcome::IgnoreUnsupportedUnit;
    }
    if total_len == 0 {
        return RangeParseOutcome::Unsatisfiable;
    }
    let spec = spec_raw.trim();
    if spec.contains(',') {
        return RangeParseOutcome::Unsatisfiable;
    }
    let Some((start_str, end_str)) = spec.split_once('-') else {
        return RangeParseOutcome::Unsatisfiable;
    };
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if start_str.is_empty() {
        let Ok(suffix_len) = end_str.parse::<u64>() else {
            return RangeParseOutcome::Unsatisfiable;
        };
        if suffix_len == 0 {
            return RangeParseOutcome::Unsatisfiable;
        }
        let start = total_len.saturating_sub(suffix_len);
        return RangeParseOutcome::Partial(start, total_len - 1);
    }

    let Ok(start) = start_str.parse::<u64>() else {
        return RangeParseOutcome::Unsatisfiable;
    };
    if start >= total_len {
        return RangeParseOutcome::Unsatisfiable;
    }

    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        let Ok(requested_end) = end_str.parse::<u64>() else {
            return RangeParseOutcome::Unsatisfiable;
        };
        if requested_end < start {
            return RangeParseOutcome::Unsatisfiable;
        }
        requested_end.min(total_len - 1)
    };

    RangeParseOutcome::Partial(start, end)
}

async fn lookup_session_meta(
    state: &BridgeState,
    session_id: &str,
) -> Result<(u64, &'static str), StatusCode> {
    if let Some(custom) = state.custom_sources.read().await.get(session_id).cloned() {
        return Ok((custom.len(), custom.content_type()));
    }
    let engine = { state.torrent_engine.read().await.clone() };
    let Some(engine) = engine else {
        return Err(StatusCode::NOT_FOUND);
    };
    let Some((total_len, file_name)) = engine.stream_metadata(session_id).await else {
        return Err(StatusCode::NOT_FOUND);
    };
    Ok((total_len, infer_video_content_type(&file_name)))
}

async fn open_session_reader(
    state: &BridgeState,
    session_id: &str,
) -> Result<(Box<dyn AsyncReadSeek>, u64, &'static str), StatusCode> {
    if let Some(custom) = state.custom_sources.read().await.get(session_id).cloned() {
        let reader = custom
            .open_reader()
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok((reader, custom.len(), custom.content_type()));
    }

    let engine = { state.torrent_engine.read().await.clone() };
    let Some(engine) = engine else {
        return Err(StatusCode::NOT_FOUND);
    };

    let (reader, total_len, file_name) = engine
        .open_stream(session_id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let content_type = infer_video_content_type(&file_name);
    Ok((reader, total_len, content_type))
}

#[derive(Deserialize)]
struct ImageQuery {
    url: String,
}

async fn handle_image(
    State(state): State<BridgeState>,
    Query(query): Query<ImageQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    let Some(ref resolver) = state.image_resolver else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match resolver.fetch_or_get_image(&query.url).await {
        Ok((bytes, mime)) => {
            let mut resp_headers = HeaderMap::new();
            if let Ok(val) = HeaderValue::from_str(&mime) {
                resp_headers.insert(CONTENT_TYPE, val);
            }
            resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            resp_headers.insert(
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=86400"),
            );
            (StatusCode::OK, resp_headers, Body::from(bytes)).into_response()
        }
        Err(_) => StatusCode::BAD_GATEWAY.into_response(),
    }
}

async fn handle_health(State(state): State<BridgeState>, headers: HeaderMap) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    (StatusCode::OK, "ok").into_response()
}

async fn handle_stream_head(
    State(state): State<BridgeState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    let (total_len, content_type) = match lookup_session_meta(&state, &session_id).await {
        Ok(res) => res,
        Err(status) => {
            if status == StatusCode::NOT_FOUND {
                let prefix: String = session_id.chars().take(8).collect();
                tracing::warn!(session_prefix = %prefix, "[http-bridge] 404 Not Found: HEAD /stream");
            }
            return status.into_response();
        }
    };
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    resp_headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Ok(val) = HeaderValue::from_str(&total_len.to_string()) {
        resp_headers.insert(CONTENT_LENGTH, val);
    }
    (StatusCode::OK, resp_headers).into_response()
}

async fn handle_stream(
    State(state): State<BridgeState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }

    let (total_len, _content_type) = match lookup_session_meta(&state, &session_id).await {
        Ok(res) => res,
        Err(status) => {
            if status == StatusCode::NOT_FOUND {
                let prefix: String = session_id.chars().take(8).collect();
                tracing::warn!(session_prefix = %prefix, "[http-bridge] 404 Not Found: GET /stream");
            }
            return status.into_response();
        }
    };

    // Validate `Range` before opening a `librqbit` `FileStream` so unsatisfiable 416 probes
    // never consume a stream permit or trigger unnecessary peer reconnects.
    let parsed_range = match headers.get(RANGE).and_then(|v| v.to_str().ok()) {
        Some(range_header) => match parse_byte_range(range_header, total_len) {
            RangeParseOutcome::IgnoreUnsupportedUnit => None,
            RangeParseOutcome::Unsatisfiable => {
                let mut err_headers = HeaderMap::new();
                err_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
                if let Ok(val) = HeaderValue::from_str(&format!("bytes */{total_len}")) {
                    err_headers.insert(CONTENT_RANGE, val);
                }
                return (StatusCode::RANGE_NOT_SATISFIABLE, err_headers).into_response();
            }
            RangeParseOutcome::Partial(start, end) => Some((start, end)),
        },
        None => None,
    };

    let (mut reader, total_len, content_type) = match open_session_reader(&state, &session_id).await
    {
        Ok(res) => res,
        Err(status) => {
            if status == StatusCode::NOT_FOUND {
                let prefix: String = session_id.chars().take(8).collect();
                tracing::warn!(session_prefix = %prefix, "[http-bridge] 404 Not Found: GET /stream");
            }
            return status.into_response();
        }
    };

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    resp_headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));

    if let Some((start, end)) = parsed_range {
        let Some(len) = end.checked_sub(start).and_then(|d| d.checked_add(1)) else {
            return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
        };

        if reader.seek(SeekFrom::Start(start)).await.is_err() {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }

        if let Ok(val) = HeaderValue::from_str(&len.to_string()) {
            resp_headers.insert(CONTENT_LENGTH, val);
        }
        if let Ok(val) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total_len}")) {
            resp_headers.insert(CONTENT_RANGE, val);
        }

        let session_prefix: String = session_id.chars().take(8).collect();
        tracing::info!(
            session_prefix = %session_prefix,
            start,
            end,
            total_len,
            is_tail = total_len > 0 && start.saturating_mul(10) >= total_len.saturating_mul(9),
            "[http-bridge] GET /stream Range"
        );
        let timed = FirstByteLoggingReader {
            inner: reader.take(len),
            session_prefix,
            start,
            total_len,
            started_at: std::time::Instant::now(),
            logged: false,
        };
        let body_stream = ReaderStream::with_capacity(timed, STREAM_CHUNK_SIZE);
        return (
            StatusCode::PARTIAL_CONTENT,
            resp_headers,
            Body::from_stream(body_stream),
        )
            .into_response();
    }

    let session_prefix: String = session_id.chars().take(8).collect();
    tracing::info!(
        session_prefix = %session_prefix,
        start = 0u64,
        end = total_len.saturating_sub(1),
        total_len,
        "[http-bridge] GET /stream full"
    );
    if let Ok(val) = HeaderValue::from_str(&total_len.to_string()) {
        resp_headers.insert(CONTENT_LENGTH, val);
    }
    let timed = FirstByteLoggingReader {
        inner: reader,
        session_prefix,
        start: 0,
        total_len,
        started_at: std::time::Instant::now(),
        logged: false,
    };
    let body_stream = ReaderStream::with_capacity(timed, STREAM_CHUNK_SIZE);
    (StatusCode::OK, resp_headers, Body::from_stream(body_stream)).into_response()
}

async fn handle_proxy_head(
    State(state): State<BridgeState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    let Some(session) = state.http_proxies.read().await.get(&session_id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        ACCEPT_RANGES,
        HeaderValue::from_static(if session.range_supported() { "bytes" } else { "none" }),
    );
    if let Ok(val) = HeaderValue::from_str(session.content_type()) {
        resp_headers.insert(CONTENT_TYPE, val);
    }
    resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if session.total_len() > 0 {
        if let Ok(val) = HeaderValue::from_str(&session.total_len().to_string()) {
            resp_headers.insert(CONTENT_LENGTH, val);
        }
    }
    (StatusCode::OK, resp_headers).into_response()
}

async fn handle_proxy(
    State(state): State<BridgeState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    let Some(session) = state.http_proxies.read().await.get(&session_id).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };

    let mut resp_headers = HeaderMap::new();
    if let Ok(val) = HeaderValue::from_str(session.content_type()) {
        resp_headers.insert(CONTENT_TYPE, val);
    }
    resp_headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));

    // Zero-buffer passthrough fallback when upstream ignores Range or omits Content-Length.
    if !session.range_supported() || session.total_len() == 0 {
        let reader_guard = session.acquire_reader();
        let Ok(upstream) = session.open_passthrough_response().await else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        resp_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("none"));
        if let Some(len) = upstream.content_length() {
            if let Ok(val) = HeaderValue::from_str(&len.to_string()) {
                resp_headers.insert(CONTENT_LENGTH, val);
            }
        }
        let body_stream = futures_util::stream::unfold(
            (upstream, session, reader_guard, false),
            |(mut r, sess, guard, done)| async move {
                if done || sess.is_cancelled() {
                    return None;
                }
                let next = tokio::select! {
                    _ = sess.cancelled() => return None,
                    res = r.chunk() => res,
                };
                match next {
                    Ok(Some(chunk)) => Some((
                        Ok::<bytes::Bytes, std::io::Error>(chunk),
                        (r, sess, guard, false),
                    )),
                    Ok(None) => None,
                    Err(e) => Some((
                        Err(std::io::Error::other(e)),
                        (r, sess, guard, true),
                    )),
                }
            },
        );
        return (StatusCode::OK, resp_headers, Body::from_stream(body_stream)).into_response();
    }

    let total_len = session.total_len();
    resp_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));

    let (start, end, is_partial) = match headers.get(RANGE).and_then(|v| v.to_str().ok()) {
        Some(range_header) => match parse_byte_range(range_header, total_len) {
            RangeParseOutcome::IgnoreUnsupportedUnit => (0, total_len - 1, false),
            RangeParseOutcome::Unsatisfiable => {
                let mut err_headers = HeaderMap::new();
                err_headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
                if let Ok(val) = HeaderValue::from_str(&format!("bytes */{total_len}")) {
                    err_headers.insert(CONTENT_RANGE, val);
                }
                return (StatusCode::RANGE_NOT_SATISFIABLE, err_headers).into_response();
            }
            RangeParseOutcome::Partial(s, e) => (s, e, true),
        },
        None => (0, total_len - 1, false),
    };

    let Some(len) = end.checked_sub(start).and_then(|d| d.checked_add(1)) else {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    };
    if let Ok(val) = HeaderValue::from_str(&len.to_string()) {
        resp_headers.insert(CONTENT_LENGTH, val);
    }
    if is_partial {
        if let Ok(val) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total_len}")) {
            resp_headers.insert(CONTENT_RANGE, val);
        }
    }

    let reader_guard = session.acquire_reader();
    let body_stream = futures_util::stream::unfold(
        (session, start, end.saturating_add(1), reader_guard),
        |(sess, pos, limit, guard)| async move {
            if pos >= limit {
                return None;
            }
            let remaining = (limit - pos).min(sess.chunk_size() as u64) as usize;
            match sess.read_slice(pos, remaining).await {
                Ok(chunk) if chunk.is_empty() => None,
                Ok(chunk) => {
                    let take = chunk.len().min(remaining);
                    let out = if take < chunk.len() {
                        chunk.slice(..take)
                    } else {
                        chunk
                    };
                    let next_pos = pos.saturating_add(out.len() as u64);
                    Some((
                        Ok::<bytes::Bytes, std::io::Error>(out),
                        (sess, next_pos, limit, guard),
                    ))
                }
                Err(e) => Some((
                    Err(std::io::Error::other(e.to_string())),
                    (sess, limit, limit, guard),
                )),
            }
        },
    );

    let status = if is_partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    (status, resp_headers, Body::from_stream(body_stream)).into_response()
}

async fn handle_stats(
    State(state): State<BridgeState>,
    Path(session_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    if let Err(status) = validate_loopback_host(&headers, state.expected_port) {
        return status.into_response();
    }
    if let Some(custom) = state.custom_sources.read().await.get(&session_id).cloned() {
        if let Some(stats) = custom.stats().await {
            return (StatusCode::OK, Json(stats)).into_response();
        }
    }
    let engine = { state.torrent_engine.read().await.clone() };
    if let Some(engine) = engine {
        if let Some(stats) = engine.stats(&session_id).await {
            return (StatusCode::OK, Json(stats)).into_response();
        }
    }
    let prefix: String = session_id.chars().take(8).collect();
    tracing::warn!(session_prefix = %prefix, "[http-bridge] 404 Not Found: GET /stats");
    StatusCode::NOT_FOUND.into_response()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use async_trait::async_trait;
    use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, HOST, RANGE};
    use reqwest::StatusCode;

    use super::{AsyncReadSeek, LocalHttpBridge, RangeStreamSource};
    use crate::error::EngineResult;

    struct TempFileSource {
        path: PathBuf,
        len: u64,
    }

    #[async_trait]
    impl RangeStreamSource for TempFileSource {
        fn content_type(&self) -> &'static str {
            "video/mp4"
        }

        fn len(&self) -> u64 {
            self.len
        }

        async fn open_reader(&self) -> EngineResult<Box<dyn AsyncReadSeek>> {
            let file = tokio::fs::File::open(&self.path).await?;
            Ok(Box::new(file))
        }
    }

    #[tokio::test]
    async fn binds_loopback_ephemeral_port() {
        let (bridge, _listener) = LocalHttpBridge::bind_loopback()
            .await
            .expect("bind loopback");
        assert!(bridge.addr().ip().is_loopback());
        assert_ne!(bridge.addr().port(), 0);
    }

    #[tokio::test]
    async fn serves_full_partial_and_invalid_ranges_over_loopback() {
        let temp_dir =
            std::env::temp_dir().join(format!("nuvio-bridge-test-{}", std::process::id()));
        tokio::fs::create_dir_all(&temp_dir).await.unwrap();
        let file_path = temp_dir.join("sample.mp4");
        let payload = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        tokio::fs::write(&file_path, payload).await.unwrap();

        let bridge = LocalHttpBridge::start(None).await.expect("start bridge");
        bridge
            .register_source(
                "test-session".into(),
                Arc::new(TempFileSource {
                    path: file_path.clone(),
                    len: payload.len() as u64,
                }),
            )
            .await;

        let url = bridge.stream_url("test-session");
        let client = reqwest::Client::new();

        // 1. Full 200 OK
        let full_resp = client.get(&url).send().await.unwrap();
        assert_eq!(full_resp.status(), StatusCode::OK);
        assert_eq!(
            full_resp.headers().get(ACCEPT_RANGES).unwrap().to_str().unwrap(),
            "bytes"
        );
        assert_eq!(
            full_resp.headers().get(CONTENT_LENGTH).unwrap().to_str().unwrap(),
            payload.len().to_string()
        );
        assert_eq!(full_resp.bytes().await.unwrap().as_ref(), payload);

        // 2. Partial 206 Range bytes=10-15
        let part_resp = client
            .get(&url)
            .header(RANGE, "bytes=10-15")
            .send()
            .await
            .unwrap();
        assert_eq!(part_resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            part_resp.headers().get(CONTENT_RANGE).unwrap().to_str().unwrap(),
            format!("bytes 10-15/{}", payload.len())
        );
        assert_eq!(
            part_resp.headers().get(CONTENT_LENGTH).unwrap().to_str().unwrap(),
            "6"
        );
        assert_eq!(part_resp.bytes().await.unwrap().as_ref(), b"ABCDEF");

        // 3. Invalid Range 416
        let bad_resp = client
            .get(&url)
            .header(RANGE, "bytes=99999-")
            .send()
            .await
            .unwrap();
        assert_eq!(bad_resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);

        // 4. Reject mismatched Host header (DNS rebinding guard) with 403 Forbidden
        let evil_host_resp = client
            .get(&url)
            .header(HOST, "evil.example:8080")
            .send()
            .await
            .unwrap();
        assert_eq!(evil_host_resp.status(), StatusCode::FORBIDDEN);

        let localhost_ok = client
            .get(&url)
            .header(HOST, format!("localhost:{}", bridge.addr().port()))
            .send()
            .await
            .unwrap();
        assert_eq!(localhost_ok.status(), StatusCode::OK);

        drop(bridge);
        let _ = tokio::fs::remove_dir_all(&temp_dir).await;
    }
}
