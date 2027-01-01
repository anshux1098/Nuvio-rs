//! P2P torrent session management backed by `librqbit`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use librqbit::api::TorrentIdOrHash;
use librqbit::dht::DhtPersistenceConfig;
use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    AddTorrent, AddTorrentOptions, ConnectionOptions, DhtSessionConfig, ListenerMode,
    ListenerOptions, ManagedTorrent, PeerConnectionOptions, Session, SessionOptions,
};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use crate::error::{EngineError, EngineResult};
use crate::http_bridge::AsyncReadSeek;

pub const DEFAULT_METADATA_TIMEOUT: Duration = Duration::from_secs(45);
#[cfg(not(target_os = "android"))]
pub const DEFAULT_PEER_LIMIT: usize = 120;
#[cfg(target_os = "android")]
pub const DEFAULT_PEER_LIMIT: usize = 32;
#[cfg(not(target_os = "android"))]
pub const DEFAULT_PEER_REQUEST_WINDOW: usize = 256;
#[cfg(target_os = "android")]
pub const DEFAULT_PEER_REQUEST_WINDOW: usize = 128;
const VIDEO_EXTENSIONS: &[&str] = &[".mkv", ".mp4", ".webm", ".avi", ".mov", ".m4v", ".ts", ".m2ts"];

/// Reliable public fallback trackers (UDP + HTTP) merged with addon-supplied trackers.
pub const PUBLIC_FALLBACK_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://open.demonii.com:1337/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://explodie.org:6969/announce",
    "udp://tracker.dler.org:6969/announce",
    "udp://tracker-udp.gbitt.info:80/announce",
    "udp://tracker.tiny-vps.com:6969/announce",
    "udp://tracker.bittor.pw:1337/announce",
    "udp://tracker.dump.cl:6969/announce",
    "http://tracker.opentrackr.org:1337/announce",
    "http://tracker.qu.ax:6969/announce",
];

/// Live statistics snapshot for an active P2P torrent stream session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TorrentStats {
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: u32,
    pub progress_percent: f64,
    pub buffered_bytes: u64,
    pub total_bytes: u64,
    pub file_name: String,
}

/// Parameters describing a Stremio P2P torrent stream to start.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct P2pStartRequest {
    pub info_hash: Option<String>,
    pub file_idx: Option<usize>,
    pub magnet_uri: Option<String>,
    pub sources: Vec<String>,
    pub file_must_include: Option<String>,
}

/// Active torrent session entry managed by `TorrentEngine`.
#[derive(Clone)]
pub struct TorrentSessionHandle {
    pub session_id: String,
    pub info_hash: String,
    pub torrent_id: usize,
    pub handle: Arc<ManagedTorrent>,
    pub file_idx: usize,
    pub file_name: String,
    pub file_len: u64,
}

fn strip_prefix_ascii_case<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    input
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &input[prefix.len()..])
}

fn is_supported_tracker_url(raw: &str) -> bool {
    let Ok(parsed) = url::Url::parse(raw) else {
        return false;
    };
    matches!(
        parsed.scheme().to_ascii_lowercase().as_str(),
        "udp" | "http" | "https" | "ws" | "wss"
    )
}

/// Normalizes a BitTorrent info hash by removing whitespace and lowercasing hex hashes.
pub fn normalize_info_hash(raw: &str) -> EngineResult<String> {
    let cleaned: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(EngineError::Resolution("infoHash cannot be empty".into()));
    }
    if cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(cleaned.to_ascii_lowercase())
    } else {
        Ok(cleaned)
    }
}

/// Extracts a normalized lowercase `btih` info-hash from `req.info_hash` or `req.magnet_uri`.
pub fn extract_request_info_hash(req: &P2pStartRequest) -> Option<String> {
    if let Some(raw) = req.info_hash.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(norm) = normalize_info_hash(raw) {
            return Some(norm);
        }
    }
    let raw_magnet = req.magnet_uri.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
    let parsed = url::Url::parse(raw_magnet).ok()?;
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("xt") {
            let val = v.trim();
            if let Some(rest) = strip_prefix_ascii_case(val, "urn:btih:") {
                if let Ok(norm) = normalize_info_hash(rest) {
                    return Some(norm);
                }
            }
        }
    }
    None
}

/// Normalizes Stremio `sources` (`tracker:...`, `dht:...`, raw URLs), extracts any `tr=`
/// trackers from `magnet_uri`, deduplicates them, and appends public fallback trackers.
pub fn parse_stremio_trackers(sources: &[String], magnet_uri: Option<&str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut trackers = Vec::new();

    let mut push_if_valid = |candidate: &str| {
        let trimmed = candidate.trim();
        if trimmed.is_empty() || strip_prefix_ascii_case(trimmed, "dht:").is_some() {
            return;
        }
        let cleaned = strip_prefix_ascii_case(trimmed, "tracker:")
            .unwrap_or(trimmed)
            .trim();
        if !is_supported_tracker_url(cleaned) {
            return;
        }
        if seen.insert(cleaned.to_string()) {
            trackers.push(cleaned.to_string());
        }
    };

    if let Some(raw_magnet) = magnet_uri.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(parsed) = url::Url::parse(raw_magnet) {
            for (k, v) in parsed.query_pairs() {
                if k == "tr" {
                    push_if_valid(v.as_ref());
                }
            }
        }
    }

    for entry in sources {
        push_if_valid(entry);
    }

    for fallback in PUBLIC_FALLBACK_TRACKERS {
        push_if_valid(fallback);
    }

    trackers
}

/// Builds a magnet URI and normalized tracker list from `info_hash` / `magnet_uri` and `sources`.
pub fn build_magnet_uri_and_trackers(
    req: &P2pStartRequest,
) -> EngineResult<(String, Vec<String>)> {
    let trackers = parse_stremio_trackers(&req.sources, req.magnet_uri.as_deref());

    if let Some(raw_magnet) = req
        .magnet_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !raw_magnet.to_ascii_lowercase().starts_with("magnet:") {
            return Err(EngineError::Resolution(format!(
                "invalid magnet URI: {raw_magnet}"
            )));
        }
        let mut out = raw_magnet.to_string();
        for tr in &trackers {
            let encoded: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
            if !out.contains(&encoded) && !out.contains(tr.as_str()) {
                out.push_str("&tr=");
                out.push_str(&encoded);
            }
        }
        return Ok((out, trackers));
    }

    let raw_hash = req
        .info_hash
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Resolution("missing infoHash and magnetUri".into()))?;
    let hash = normalize_info_hash(raw_hash)?;

    let mut out = format!("magnet:?xt=urn:btih:{hash}");
    for tr in &trackers {
        let encoded: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
        out.push_str("&tr=");
        out.push_str(&encoded);
    }
    Ok((out, trackers))
}

/// Builds a magnet URI from `info_hash` / `magnet_uri` and Stremio `sources` trackers.
pub fn build_magnet_uri(req: &P2pStartRequest) -> EngineResult<String> {
    let (uri, _) = build_magnet_uri_and_trackers(req)?;
    Ok(uri)
}

/// Checks whether a filename has a supported video extension.
pub fn is_video_filename(name: &str) -> bool {
    let lower = name.to_lowercase();
    VIDEO_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

/// Infers an HTTP `Content-Type` from a video filename extension.
pub fn infer_video_content_type(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with(".mp4") || lower.ends_with(".m4v") {
        "video/mp4"
    } else if lower.ends_with(".mkv") {
        "video/x-matroska"
    } else if lower.ends_with(".webm") {
        "video/webm"
    } else if lower.ends_with(".avi") {
        "video/x-msvideo"
    } else if lower.ends_with(".mov") {
        "video/quicktime"
    } else {
        "application/octet-stream"
    }
}

/// Selects the target video file index from `(index, name, length)` entries.
pub fn select_video_file_index(
    files: &[(usize, String, u64)],
    explicit_idx: Option<usize>,
    file_must_include: Option<&str>,
) -> Option<usize> {
    if files.is_empty() {
        return None;
    }
    if let Some(idx) = explicit_idx {
        if let Some((found_idx, _, _)) = files.iter().find(|(i, _, _)| *i == idx) {
            return Some(*found_idx);
        }
    }

    let filter = file_must_include
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    if let Some(ref pat) = filter {
        if let Some((idx, _, _)) = files
            .iter()
            .filter(|(_, name, _)| is_video_filename(name) && name.to_lowercase().contains(pat))
            .max_by_key(|(_, _, len)| *len)
        {
            return Some(*idx);
        }
    }

    if let Some((idx, _, _)) = files
        .iter()
        .filter(|(_, name, _)| is_video_filename(name))
        .max_by_key(|(_, _, len)| *len)
    {
        return Some(*idx);
    }

    if let Some(ref pat) = filter {
        if let Some((idx, _, _)) = files
            .iter()
            .filter(|(_, name, _)| name.to_lowercase().contains(pat))
            .max_by_key(|(_, _, len)| *len)
        {
            return Some(*idx);
        }
    }

    files.iter().max_by_key(|(_, _, len)| *len).map(|(i, _, _)| *i)
}

/// Generates a 128-bit random lowercase hex session token.
pub fn generate_session_id() -> String {
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    let mut out = String::with_capacity(32);
    for b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn dir_size_excluding_dht(dir: &Path) -> std::io::Result<u64> {
    if !dir.exists() {
        return Ok(0);
    }
    let mut total = 0u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some("dht.json") {
            continue;
        }
        let meta = entry.metadata()?;
        if meta.is_dir() {
            total = total.saturating_add(dir_size_excluding_dht(&path)?);
        } else {
            total = total.saturating_add(meta.len());
        }
    }
    Ok(total)
}

/// Removes orphaned files and subdirectories in `cache_dir` while preserving `dht.json`.
/// Continues past individual locked files on Windows instead of aborting the whole sweep.
pub async fn sweep_orphan_cache(cache_dir: impl AsRef<Path>) -> EngineResult<u64> {
    let dir = cache_dir.as_ref().to_path_buf();
    tokio::task::spawn_blocking(move || -> std::io::Result<u64> {
        if !dir.exists() {
            return Ok(0);
        }
        let mut reclaimed = 0u64;
        for entry in std::fs::read_dir(&dir)? {
            let entry = match entry {
                Ok(e) => e,
                Err(err) => {
                    tracing::warn!("[nuvio-p2p] cache sweep read_dir entry error: {err}");
                    continue;
                }
            };
            let path = entry.path();
            if path.file_name().and_then(|n| n.to_str()) == Some("dht.json") {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(err) => {
                    tracing::warn!(
                        path = %path.display(),
                        "[nuvio-p2p] cache sweep metadata error: {err}"
                    );
                    continue;
                }
            };
            if meta.is_dir() {
                let size = dir_size_excluding_dht(&path).unwrap_or(0);
                match std::fs::remove_dir_all(&path) {
                    Ok(()) => reclaimed = reclaimed.saturating_add(size),
                    Err(err) => tracing::warn!(
                        path = %path.display(),
                        "[nuvio-p2p] failed to remove cached directory (will retry on next sweep): {err}"
                    ),
                }
            } else {
                let size = meta.len();
                match std::fs::remove_file(&path) {
                    Ok(()) => reclaimed = reclaimed.saturating_add(size),
                    Err(err) => tracing::warn!(
                        path = %path.display(),
                        "[nuvio-p2p] failed to remove cached file (will retry on next sweep): {err}"
                    ),
                }
            }
        }
        Ok(reclaimed)
    })
    .await
    .map_err(|e| EngineError::P2p(format!("cache sweep task failed: {e}")))?
    .map_err(EngineError::from)
}

fn remaining_duration(
    deadline: tokio::time::Instant,
    now: tokio::time::Instant,
) -> Option<Duration> {
    deadline
        .checked_duration_since(now)
        .filter(|d| !d.is_zero())
}

fn remaining_budget(
    deadline: tokio::time::Instant,
    phase: &str,
    total_timeout: Duration,
    tracker_count: usize,
    dht_enabled: bool,
) -> EngineResult<Duration> {
    remaining_duration(deadline, tokio::time::Instant::now()).ok_or_else(|| {
        EngineError::P2p(format!(
            "timed out waiting for torrent {phase} after {}s (trackers={tracker_count}, dht_enabled={dht_enabled})",
            total_timeout.as_secs(),
        ))
    })
}

/// Embedded `librqbit` P2P torrent session manager.
/// `librqbit` defaults `BlockingSpawner` to 8 permits and each `FileStream` holds one permit
/// for its entire lifetime. Capping concurrent open streams at 6 keeps 2 permits free for
/// `add_torrent` / metadata / storage operations so concurrent probes can never deadlock.
const MAX_CONCURRENT_TORRENT_STREAMS: usize = 6;
const STREAM_PERMIT_TIMEOUT: Duration = Duration::from_secs(8);

struct PermitGuardedStream {
    inner: Box<dyn AsyncReadSeek>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl tokio::io::AsyncRead for PermitGuardedStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncSeek for PermitGuardedStream {
    fn start_seek(
        mut self: std::pin::Pin<&mut Self>,
        position: std::io::SeekFrom,
    ) -> std::io::Result<()> {
        std::pin::Pin::new(&mut self.inner).start_seek(position)
    }

    fn poll_complete(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<u64>> {
        std::pin::Pin::new(&mut self.inner).poll_complete(cx)
    }
}

pub struct TorrentEngine {
    session: Arc<Session>,
    cache_dir: PathBuf,
    dht_enabled: bool,
    metadata_timeout: Duration,
    active: Arc<RwLock<HashMap<String, TorrentSessionHandle>>>,
    start_lock: Arc<Mutex<()>>,
    stream_permits: Arc<tokio::sync::Semaphore>,
}

impl std::fmt::Debug for TorrentEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TorrentEngine")
            .field("cache_dir", &self.cache_dir)
            .field("dht_enabled", &self.dht_enabled)
            .field("metadata_timeout", &self.metadata_timeout)
            .finish()
    }
}

impl TorrentEngine {
    /// Initializes a `librqbit` session storing temporary torrent files in `cache_dir`
    /// and persisting DHT routing state in `<cache_dir>/dht.json`.
    pub async fn new(cache_dir: impl AsRef<Path>) -> EngineResult<Self> {
        Self::with_metadata_timeout(cache_dir, DEFAULT_METADATA_TIMEOUT).await
    }

    /// Initializes a `librqbit` session with a configurable metadata resolution timeout.
    pub async fn with_metadata_timeout(
        cache_dir: impl AsRef<Path>,
        metadata_timeout: Duration,
    ) -> EngineResult<Self> {
        let dir = cache_dir.as_ref().to_path_buf();
        tokio::fs::create_dir_all(&dir).await?;
        let _ = sweep_orphan_cache(&dir).await;

        let default_trackers: HashSet<url::Url> = PUBLIC_FALLBACK_TRACKERS
            .iter()
            .filter_map(|raw| url::Url::parse(raw).ok())
            .collect();

        let build_opts = |dht_cfg: Option<DhtSessionConfig>| SessionOptions {
            dht: dht_cfg,
            fastresume: false,
            persistence: None,
            // Explicitly use standard positioned filesystem I/O (not mmap) to bound virtual/working-set RAM.
            default_storage_factory: Some(FilesystemStorageFactory::default().boxed()),
            concurrent_init_limit: Some(1),
            peer_limit: Some(DEFAULT_PEER_LIMIT),
            listen: Some(ListenerOptions {
                // Keep TcpOnly on Windows: librqbit-utp 0.7.0 terminates its UDP dispatcher on
                // Winsock WSAECONNRESET (os error 10054) when any peer returns ICMP Port Unreachable.
                mode: ListenerMode::TcpOnly,
                listen_addr: SocketAddr::from(([0, 0, 0, 0], 0)),
                enable_upnp_port_forwarding: true,
                ..Default::default()
            }),
            connect: Some(ConnectionOptions {
                enable_tcp: true,
                proxy_url: None,
                peer_opts: Some(PeerConnectionOptions {
                    connect_timeout: Some(Duration::from_secs(4)),
                    read_write_timeout: Some(Duration::from_secs(8)),
                    keep_alive_interval: Some(Duration::from_secs(30)),
                    max_request_window: Some(DEFAULT_PEER_REQUEST_WINDOW),
                }),
            }),
            trackers: default_trackers.clone(),
            ..Default::default()
        };

        let dht_with_persistence = |port: Option<u16>| DhtSessionConfig {
            bootstrap_addrs: None,
            port,
            persistence: Some(DhtPersistenceConfig {
                config_filename: Some(dir.join("dht.json")),
                ..Default::default()
            }),
        };

        let (session, dht_enabled) = match Session::new_with_opts(
            dir.clone(),
            build_opts(Some(dht_with_persistence(None))),
        )
        .await
        {
            Ok(s) => (s, true),
            Err(first_err) => {
                // On Windows, Hyper-V/WSL can reserve the previously persisted DHT UDP port
                // (os error 10013 / PermissionDenied). Retry with port=Some(0) while keeping
                // the cached dht.json routing table, and fall back to tracker-only if UDP fails.
                tracing::warn!(
                    error = %format!("{first_err:#}"),
                    "[nuvio-p2p] persistent DHT bind failed; retrying with ephemeral UDP port 0"
                );
                match Session::new_with_opts(
                    dir.clone(),
                    build_opts(Some(dht_with_persistence(Some(0)))),
                )
                .await
                {
                    Ok(s) => (s, true),
                    Err(second_err) => {
                        tracing::warn!(
                            error = %format!("{second_err:#}"),
                            "[nuvio-p2p] DHT bind still failed; falling back to tracker-only mode"
                        );
                        let s = Session::new_with_opts(dir.clone(), build_opts(None))
                            .await
                            .map_err(|e| {
                                EngineError::P2p(format!(
                                    "failed to initialize librqbit session: {e:#}"
                                ))
                            })?;
                        (s, false)
                    }
                }
            }
        };

        Ok(Self {
            session,
            cache_dir: dir,
            dht_enabled,
            metadata_timeout,
            active: Arc::new(RwLock::new(HashMap::new())),
            start_lock: Arc::new(Mutex::new(())),
            stream_permits: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_TORRENT_STREAMS)),
        })
    }

    /// Starts streaming a torrent, reusing an active live `librqbit` handle when `info_hash`
    /// matches (ideal for multi-file season packs), otherwise tearing down prior sessions first.
    pub async fn start_stream(&self, req: P2pStartRequest) -> EngineResult<TorrentSessionHandle> {
        let _start_guard = self.start_lock.lock().await;
        let req_hash = extract_request_info_hash(&req);

        // Reuse live season-pack handle if the requested info_hash is already active.
        if let Some(ref target_hash) = req_hash {
            let matching_entry = {
                let guard = self.active.read().await;
                guard
                    .values()
                    .find(|entry| entry.info_hash == *target_hash)
                    .cloned()
            };
            if let Some(reused) = matching_entry {
                let reuse_stats = reused.handle.stats();
                if let Some(err) = reuse_stats.error.as_deref() {
                    tracing::warn!(
                        info_hash = %reused.info_hash,
                        error = %err,
                        "Skipping season-pack handle reuse because torrent reported an error"
                    );
                } else if let Ok(files) = reused.handle.with_metadata(|meta| {
                    meta.file_infos
                        .iter()
                        .enumerate()
                        .map(|(idx, info)| {
                            (
                                idx,
                                info.relative_filename.to_string_lossy().into_owned(),
                                info.len,
                            )
                        })
                        .collect::<Vec<(usize, String, u64)>>()
                }) {
                    if let Some(selected_idx) = select_video_file_index(
                        &files,
                        req.file_idx,
                        req.file_must_include.as_deref(),
                    ) {
                        if let Some((_, file_name, file_len)) =
                            files.into_iter().find(|(idx, _, _)| *idx == selected_idx)
                        {
                            if selected_idx != reused.file_idx {
                                let mut only_files = HashSet::new();
                                only_files.insert(selected_idx);
                                self.session
                                    .update_only_files(&reused.handle, &only_files)
                                    .await
                                    .map_err(|e| {
                                        EngineError::P2p(format!(
                                            "failed to switch season-pack file: {e:#}"
                                        ))
                                    })?;
                            }
                            if matches!(reuse_stats.state, librqbit::TorrentStatsState::Paused) {
                                self.session
                                    .unpause(&reused.handle)
                                    .await
                                    .map_err(|e| {
                                        EngineError::P2p(format!(
                                            "failed to unpause reused season-pack torrent: {e:#}"
                                        ))
                                    })?;
                            }

                            let new_session_id = generate_session_id();
                            let entry = TorrentSessionHandle {
                                session_id: new_session_id.clone(),
                                info_hash: reused.info_hash.clone(),
                                torrent_id: reused.torrent_id,
                                handle: Arc::clone(&reused.handle),
                                file_idx: selected_idx,
                                file_name,
                                file_len,
                            };

                            let mut guard = self.active.write().await;
                            guard.insert(new_session_id, entry.clone());
                            // Keep old session_id alive briefly so trailing HTTP Range/stats reads drain cleanly.
                            let active_arc = Arc::clone(&self.active);
                            let old_session_id = reused.session_id.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep(Duration::from_secs(2)).await;
                                active_arc.write().await.remove(&old_session_id);
                            });
                            return Ok(entry);
                        }
                    }
                }
            }
        }

        self.stop_all_unlocked().await?;

        let (magnet, trackers) = build_magnet_uri_and_trackers(&req)?;
        let tracker_count = trackers.len();
        // For season-pack episodes with an explicit file_idx, restrict `only_files` immediately so
        // librqbit never allocates or fetches pieces for unrelated episodes. When file_idx is not
        // provided, start paused while resolving metadata so we only download the chosen video file.
        let initial_only_files = req.file_idx.map(|idx| vec![idx]);
        let mut start_paused = initial_only_files.is_none();
        let add_opts = AddTorrentOptions {
            overwrite: true,
            paused: start_paused,
            only_files: initial_only_files.clone(),
            peer_limit: Some(DEFAULT_PEER_LIMIT),
            trackers: Some(trackers.clone()),
            ..Default::default()
        };

        let deadline = tokio::time::Instant::now() + self.metadata_timeout;
        let first_timeout = remaining_budget(
            deadline,
            "metadata",
            self.metadata_timeout,
            tracker_count,
            self.dht_enabled,
        )?;
        let first_attempt = tokio::time::timeout(
            first_timeout,
            self.session.add_torrent(AddTorrent::from_url(&magnet), Some(add_opts)),
        )
        .await
        .map_err(|err| {
            EngineError::P2p(format!(
                "timed out waiting for torrent metadata after {}s (trackers={tracker_count}, dht_enabled={}, peers_seen=0): {err}",
                self.metadata_timeout.as_secs(),
                self.dht_enabled,
            ))
        })?;

        let response = match first_attempt {
            Ok(resp) => resp,
            Err(err) if initial_only_files.is_some() && format!("{err:#}").to_ascii_lowercase().contains("out of range") => {
                start_paused = true;
                let fallback_opts = AddTorrentOptions {
                    overwrite: true,
                    paused: true,
                    only_files: None,
                    peer_limit: Some(DEFAULT_PEER_LIMIT),
                    trackers: Some(trackers),
                    ..Default::default()
                };
                let fallback_timeout = remaining_budget(
                    deadline,
                    "metadata",
                    self.metadata_timeout,
                    tracker_count,
                    self.dht_enabled,
                )?;
                tokio::time::timeout(
                    fallback_timeout,
                    self.session.add_torrent(AddTorrent::from_url(&magnet), Some(fallback_opts)),
                )
                .await
                .map_err(|t_err| {
                    EngineError::P2p(format!(
                        "timed out waiting for torrent metadata after {}s (trackers={tracker_count}, dht_enabled={}, peers_seen=0): {t_err}",
                        self.metadata_timeout.as_secs(),
                        self.dht_enabled,
                    ))
                })?
                .map_err(|e| EngineError::P2p(format!("failed to add torrent: {e:#}")))?
            }
            Err(err) => return Err(EngineError::P2p(format!("failed to add torrent: {err:#}"))),
        };

        let (torrent_id, was_already_managed) = match &response {
            librqbit::AddTorrentResponse::Added(id, _) => (*id, false),
            librqbit::AddTorrentResponse::AlreadyManaged(id, _) => (*id, true),
            librqbit::AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::P2p("unexpected list_only torrent response".into()));
            }
        };

        let handle = response
            .into_handle()
            .ok_or_else(|| EngineError::P2p("torrent handle unavailable".into()))?;

        let init_timeout = match remaining_budget(
            deadline,
            "initialization",
            self.metadata_timeout,
            tracker_count,
            self.dht_enabled,
        ) {
            Ok(d) => d,
            Err(err) => {
                if !was_already_managed {
                    let _ = self.delete_torrent_with_retry(torrent_id).await;
                }
                return Err(err);
            }
        };

        match tokio::time::timeout(init_timeout, handle.wait_until_initialized()).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                if !was_already_managed {
                    let _ = self.delete_torrent_with_retry(torrent_id).await;
                }
                return Err(EngineError::P2p(format!(
                    "torrent initialization failed: {err:#}"
                )));
            }
            Err(err) => {
                let stats = handle.stats();
                let (live_peers, seen_peers, connecting_peers, dead_peers) = match stats.live {
                    Some(ref live) => (
                        live.snapshot.peer_stats.live,
                        live.snapshot.peer_stats.seen,
                        live.snapshot.peer_stats.connecting,
                        live.snapshot.peer_stats.dead,
                    ),
                    None => (0, 0, 0, 0),
                };
                if !was_already_managed {
                    let _ = self.delete_torrent_with_retry(torrent_id).await;
                }
                return Err(EngineError::P2p(format!(
                    "timed out waiting for torrent initialization after {}s (trackers={tracker_count}, dht_enabled={}, peers_live={live_peers}, peers_seen={seen_peers}, peers_connecting={connecting_peers}, peers_dead={dead_peers}): {err}",
                    self.metadata_timeout.as_secs(),
                    self.dht_enabled,
                )));
            }
        }

        let files: Vec<(usize, String, u64)> = match handle.with_metadata(|meta| {
            meta.file_infos
                .iter()
                .enumerate()
                .map(|(idx, info)| {
                    (
                        idx,
                        info.relative_filename.to_string_lossy().into_owned(),
                        info.len,
                    )
                })
                .collect()
        }) {
            Ok(list) => list,
            Err(e) => {
                let _ = self.delete_torrent_with_retry(torrent_id).await;
                return Err(EngineError::P2p(format!(
                    "failed to read torrent metadata: {e:#}"
                )));
            }
        };

        let Some(selected_idx) = select_video_file_index(
            &files,
            req.file_idx,
            req.file_must_include.as_deref(),
        ) else {
            let _ = self.delete_torrent_with_retry(torrent_id).await;
            return Err(EngineError::P2p("torrent contains no files".into()));
        };

        let Some((_, file_name, file_len)) =
            files.into_iter().find(|(idx, _, _)| *idx == selected_idx)
        else {
            let _ = self.delete_torrent_with_retry(torrent_id).await;
            return Err(EngineError::P2p("selected file index missing".into()));
        };

        if let Some(free_bytes) = available_disk_bytes(&self.cache_dir) {
            const MIN_HEADROOM_BYTES: u64 = 512 * 1024 * 1024;
            let already_on_disk = if was_already_managed {
                handle
                    .stats()
                    .file_progress
                    .get(selected_idx)
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            let remaining_bytes = file_len.saturating_sub(already_on_disk);
            let required = remaining_bytes.saturating_add(MIN_HEADROOM_BYTES);
            if free_bytes < required {
                if !was_already_managed {
                    let _ = self.delete_torrent_with_retry(torrent_id).await;
                }
                let need_gb = required as f64 / (1024.0 * 1024.0 * 1024.0);
                let free_gb = free_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
                return Err(EngineError::P2p(format!(
                    "Not enough free disk space for this P2P file: need {need_gb:.1} GB (including 0.5 GB headroom), only {free_gb:.1} GB free. Pick a smaller stream, use a direct HTTP stream, or free up disk space."
                )));
            }
        }

        if was_already_managed || req.file_idx != Some(selected_idx) {
            let mut only_files = HashSet::new();
            only_files.insert(selected_idx);
            if let Err(e) = self.session.update_only_files(&handle, &only_files).await {
                if !was_already_managed {
                    let _ = self.delete_torrent_with_retry(torrent_id).await;
                }
                return Err(EngineError::P2p(format!(
                    "failed to restrict torrent files: {e:#}"
                )));
            }
        }
        if start_paused {
            if let Err(e) = self.session.unpause(&handle).await {
                let _ = self.delete_torrent_with_retry(torrent_id).await;
                return Err(EngineError::P2p(format!(
                    "failed to unpause torrent: {e:#}"
                )));
            }
        }

        let resolved_hash = req_hash.unwrap_or_else(|| {
            format!(
                "tid-{}",
                handle.id()
            )
        });
        let session_id = generate_session_id();

        let entry = TorrentSessionHandle {
            session_id: session_id.clone(),
            info_hash: resolved_hash,
            torrent_id,
            handle,
            file_idx: selected_idx,
            file_name,
            file_len,
        };

        self.active
            .write()
            .await
            .insert(session_id, entry.clone());

        Ok(entry)
    }

    /// Returns the `file_len` of a specific active P2P session, if present.
    pub async fn file_len_for_session(&self, session_id: &str) -> Option<u64> {
        let guard = self.active.read().await;
        guard.get(session_id).map(|e| e.file_len)
    }

    /// Returns the largest `file_len` among currently active P2P sessions, if any.
    pub async fn max_active_file_len(&self) -> Option<u64> {
        let guard = self.active.read().await;
        guard.values().map(|e| e.file_len).max()
    }

    /// Returns `(file_len, file_name)` for `session_id` without opening a sequential reader.
    pub async fn stream_metadata(&self, session_id: &str) -> Option<(u64, String)> {
        let guard = self.active.read().await;
        guard
            .get(session_id)
            .map(|entry| (entry.file_len, entry.file_name.clone()))
    }

    /// Opens a sequential seekable stream reader (32 MiB lookahead) for `session_id`.
    pub async fn open_stream(
        &self,
        session_id: &str,
    ) -> EngineResult<(Box<dyn AsyncReadSeek>, u64, String)> {
        let entry = {
            let guard = self.active.read().await;
            guard
                .get(session_id)
                .cloned()
                .ok_or_else(|| EngineError::NotFound(session_id.to_string()))?
        };
        let permit = tokio::time::timeout(
            STREAM_PERMIT_TIMEOUT,
            Arc::clone(&self.stream_permits).acquire_owned(),
        )
        .await
        .map_err(|_| {
            EngineError::P2p("timed out waiting for available torrent stream slot".into())
        })?
        .map_err(|_| EngineError::P2p("torrent stream semaphore closed".into()))?;
        let stream = tokio::time::timeout(
            STREAM_PERMIT_TIMEOUT,
            Arc::clone(&entry.handle).stream(entry.file_idx),
        )
        .await
        .map_err(|_| EngineError::P2p("timed out opening torrent file stream".into()))?
        .map_err(|e| EngineError::P2p(format!("failed to open torrent file stream: {e:#}")))?;
        let piece_len = entry
            .handle
            .with_metadata(|m| m.lengths().default_piece_length())
            .unwrap_or(0);
        let raw_stats = entry.handle.stats();
        let file_progress = raw_stats
            .file_progress
            .get(entry.file_idx)
            .copied()
            .unwrap_or(raw_stats.progress_bytes);
        let live_peers = raw_stats
            .live
            .as_ref()
            .map(|l| l.snapshot.peer_stats.live)
            .unwrap_or(0);
        let session_prefix: String = session_id.chars().take(8).collect();
        tracing::info!(
            session_prefix = %session_prefix,
            file_idx = entry.file_idx,
            file_len = entry.file_len,
            piece_len,
            file_progress,
            live_peers,
            "[nuvio-p2p] opened file stream"
        );
        Ok((
            Box::new(PermitGuardedStream {
                inner: Box::new(stream),
                _permit: permit,
            }),
            entry.file_len,
            entry.file_name,
        ))
    }

    /// Returns live transfer/peer statistics for `session_id`.
    pub async fn stats(&self, session_id: &str) -> Option<TorrentStats> {
        let entry = {
            let guard = self.active.read().await;
            guard.get(session_id).cloned()?
        };
        let raw = entry.handle.stats();
        let file_progress = raw
            .file_progress
            .get(entry.file_idx)
            .copied()
            .unwrap_or(raw.progress_bytes);
        let total = if entry.file_len > 0 {
            entry.file_len
        } else {
            raw.total_bytes
        };
        let progress_percent = if total > 0 {
            ((file_progress as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let (download_speed_bps, upload_speed_bps, peers) = match raw.live {
            Some(live) => (
                (live.download_speed.mbps.max(0.0) * 1024.0 * 1024.0) as u64,
                (live.upload_speed.mbps.max(0.0) * 1024.0 * 1024.0) as u64,
                live.snapshot.peer_stats.live,
            ),
            None => (0, 0, 0),
        };

        Some(TorrentStats {
            download_speed_bps,
            upload_speed_bps,
            peers,
            progress_percent,
            buffered_bytes: file_progress,
            total_bytes: total,
            file_name: entry.file_name,
        })
    }

    async fn delete_torrent_with_retry(&self, torrent_id: usize) -> EngineResult<()> {
        let backoffs = [
            Duration::from_millis(150),
            Duration::from_millis(400),
            Duration::from_millis(900),
        ];
        let mut last_err: Option<String> = None;
        for (attempt, delay) in backoffs.iter().enumerate() {
            match self
                .session
                .delete(TorrentIdOrHash::Id(torrent_id), true)
                .await
            {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let msg = format!("{e:#}");
                    tracing::warn!(
                        torrent_id,
                        attempt = attempt + 1,
                        "[nuvio-p2p] torrent delete failed: {msg}"
                    );
                    last_err = Some(msg);
                    if attempt + 1 < backoffs.len() {
                        tokio::time::sleep(*delay).await;
                    }
                }
            }
        }
        Err(EngineError::P2p(format!(
            "failed to stop torrent session: {}",
            last_err.unwrap_or_else(|| "unknown error".into())
        )))
    }

    async fn sweep_if_idle_unlocked(&self) {
        if !self.active.read().await.is_empty() {
            return;
        }
        let reclaimed = sweep_orphan_cache(&self.cache_dir).await.unwrap_or(0);
        if reclaimed > 0 {
            tracing::info!(
                reclaimed_bytes = reclaimed,
                "[nuvio-p2p] orphan sweep reclaimed cached files after idle"
            );
        }
        let dir_for_size = self.cache_dir.clone();
        let remaining = tokio::task::spawn_blocking(move || {
            dir_size_excluding_dht(&dir_for_size).unwrap_or(0)
        })
        .await
        .unwrap_or(0);
        if remaining > 0 {
            let active = Arc::clone(&self.active);
            let start_lock = Arc::clone(&self.start_lock);
            let cache_dir = self.cache_dir.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                if !active.read().await.is_empty() {
                    return;
                }
                let Ok(_guard) = start_lock.try_lock() else {
                    return;
                };
                if !active.read().await.is_empty() {
                    return;
                }
                match sweep_orphan_cache(&cache_dir).await {
                    Ok(bytes) if bytes > 0 => tracing::info!(
                        reclaimed_bytes = bytes,
                        "[nuvio-p2p] deferred orphan sweep reclaimed locked files"
                    ),
                    Err(err) => tracing::warn!(
                        "[nuvio-p2p] deferred orphan sweep failed: {err}"
                    ),
                    _ => {}
                }
            });
        }
    }

    /// Stops and removes `session_id`, deleting cached files only if no sibling session shares `torrent_id`.
    pub async fn stop_session(&self, session_id: &str) -> EngineResult<bool> {
        let _start_guard = self.start_lock.lock().await;
        let (removed, still_in_use, is_now_idle) = {
            let mut guard = self.active.write().await;
            let Some(entry) = guard.remove(session_id) else {
                return Ok(false);
            };
            let shared = guard.values().any(|other| other.torrent_id == entry.torrent_id);
            (entry, shared, guard.is_empty())
        };
        let mut delete_res = Ok(());
        if !still_in_use {
            delete_res = self.delete_torrent_with_retry(removed.torrent_id).await;
        }
        if is_now_idle {
            self.sweep_if_idle_unlocked().await;
        }
        delete_res?;
        Ok(true)
    }

    async fn stop_all_unlocked(&self) -> EngineResult<()> {
        let entries: Vec<TorrentSessionHandle> = {
            let mut guard = self.active.write().await;
            guard.drain().map(|(_, v)| v).collect()
        };
        let mut seen_torrents = HashSet::new();
        for entry in entries {
            if seen_torrents.insert(entry.torrent_id) {
                if let Err(err) = self.delete_torrent_with_retry(entry.torrent_id).await {
                    tracing::warn!(
                        torrent_id = entry.torrent_id,
                        "[nuvio-p2p] stop_all delete error (falling back to orphan sweep): {err}"
                    );
                }
            }
        }
        if let Ok(reclaimed) = sweep_orphan_cache(&self.cache_dir).await {
            if reclaimed > 0 {
                tracing::info!(
                    reclaimed_bytes = reclaimed,
                    "[nuvio-p2p] stop_all orphan sweep reclaimed bytes"
                );
            }
        }
        Ok(())
    }

    /// Stops and deletes all active torrent sessions safely serialized with `start_stream`.
    pub async fn stop_all(&self) -> EngineResult<()> {
        let _start_guard = self.start_lock.lock().await;
        self.stop_all_unlocked().await
    }

    /// Returns total disk bytes currently used in `cache_dir` (excluding `dht.json`).
    pub async fn cache_size_bytes(&self) -> EngineResult<u64> {
        let dir = self.cache_dir.clone();
        tokio::task::spawn_blocking(move || dir_size_excluding_dht(&dir))
            .await
            .map_err(|e| EngineError::P2p(format!("cache size task failed: {e}")))?
            .map_err(EngineError::from)
    }

    /// Stops active sessions and sweeps all cached torrent files while preserving `dht.json`.
    pub async fn clear_cache(&self) -> EngineResult<u64> {
        let _start_guard = self.start_lock.lock().await;
        self.stop_all_unlocked().await?;
        sweep_orphan_cache(&self.cache_dir).await
    }
}

/// Returns available bytes for the caller on the filesystem containing `path`.
#[cfg(windows)]
pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free)
    };
    (ok != 0).then_some(free_avail)
}

#[cfg(not(windows))]
pub fn available_disk_bytes(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::{
        build_magnet_uri, build_magnet_uri_and_trackers, normalize_info_hash,
        parse_stremio_trackers, select_video_file_index, P2pStartRequest, PUBLIC_FALLBACK_TRACKERS,
    };

    #[test]
    fn builds_magnet_from_info_hash_and_tracker_sources() {
        let req = P2pStartRequest {
            info_hash: Some("ABCDEF0123456789ABCDEF0123456789ABCDEF01 ".into()),
            sources: vec![
                "tracker:udp://tracker.opentrackr.org:1337/announce".into(),
                "https://tracker.example.com/announce".into(),
            ],
            ..Default::default()
        };
        let uri = build_magnet_uri(&req).expect("magnet uri");
        assert!(uri.starts_with("magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01"));
        assert!(uri.contains("&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce"));
        assert!(uri.contains("&tr=https%3A%2F%2Ftracker.example.com%2Fannounce"));
    }

    #[test]
    fn extracts_normalized_info_hash_from_request_or_magnet() {
        assert_eq!(
            super::extract_request_info_hash(&P2pStartRequest {
                info_hash: Some("ABCDEF0123456789 ".into()),
                ..Default::default()
            }),
            Some("abcdef0123456789".to_string())
        );
        assert_eq!(
            super::extract_request_info_hash(&P2pStartRequest {
                magnet_uri: Some("magnet:?xt=urn:btih:AABBCCDD11223344&dn=SeasonPack".into()),
                ..Default::default()
            }),
            Some("aabbccdd11223344".to_string())
        );
        assert_eq!(
            super::extract_request_info_hash(&P2pStartRequest::default()),
            None
        );
    }

    #[test]
    fn normalizes_stremio_sources_strips_prefixes_ignores_dht_and_merges_fallbacks() {
        let sources = vec![
            "tracker:udp://a:1337/announce".to_string(),
            "TRACKER:https://upper.example/announce".to_string(),
            "dht:abc123".to_string(),
            "DHT:deadbeef".to_string(),
            "http://b/announce".to_string(),
            "http://b/announce".to_string(),
        ];

        let trackers = parse_stremio_trackers(&sources, None);
        assert_eq!(trackers[0], "udp://a:1337/announce");
        assert_eq!(trackers[1], "https://upper.example/announce");
        assert_eq!(trackers[2], "http://b/announce");
        assert!(!trackers.iter().any(|t| t.to_ascii_lowercase().starts_with("dht:")));
        assert!(!trackers.iter().any(|t| t.to_ascii_lowercase().starts_with("tracker:")));

        for fallback in PUBLIC_FALLBACK_TRACKERS {
            assert!(
                trackers.iter().any(|t| t == fallback),
                "missing fallback tracker {fallback}"
            );
        }

        let (uri, merged) = build_magnet_uri_and_trackers(&P2pStartRequest {
            info_hash: Some("  0123456789ABCDEF0123456789abcdef01234567  ".into()),
            magnet_uri: Some(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=http%3A%2F%2Fmagnet-only%2Fannounce"
                    .into(),
            ),
            sources,
            ..Default::default()
        })
        .expect("magnet and trackers");

        assert!(merged.contains(&"http://magnet-only/announce".to_string()));
        assert!(uri.contains("&tr=udp%3A%2F%2Fa%3A1337%2Fannounce"));
        assert!(!uri.contains("dht%3Aabc123"));
        assert_eq!(
            normalize_info_hash(" AA BB CC ").expect("hash"),
            "aabbcc"
        );
    }

    #[test]
    fn selects_video_file_by_explicit_index_or_largest_matching_video() {
        let files = vec![
            (0, "README.txt".to_string(), 1024),
            (1, "Show.S01E01.1080p.mkv".to_string(), 1_500_000_000),
            (2, "Show.S01E02.1080p.mkv".to_string(), 2_000_000_000),
            (3, "Extras.bin".to_string(), 5_000_000_000),
        ];

        assert_eq!(select_video_file_index(&files, Some(1), None), Some(1));
        assert_eq!(select_video_file_index(&files, None, None), Some(2));
        assert_eq!(
            select_video_file_index(&files, None, Some("S01E01")),
            Some(1)
        );
    }

    #[test]
    fn bounds_peer_limit_and_http_chunk_size() {
        #[cfg(not(target_os = "android"))]
        assert_eq!(super::DEFAULT_PEER_LIMIT, 120);
        #[cfg(target_os = "android")]
        assert_eq!(super::DEFAULT_PEER_LIMIT, 32);
        assert_eq!(crate::http_bridge::STREAM_CHUNK_SIZE, 1024 * 1024);
    }

    #[test]
    fn generates_128_bit_random_hex_session_ids() {
        let a = super::generate_session_id();
        let b = super::generate_session_id();
        assert_eq!(a.len(), 32);
        assert_eq!(b.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn sweep_orphan_cache_deletes_stale_files_and_preserves_dht_json() {
        let dir = std::env::temp_dir().join(format!("nuvio-p2p-sweep-{}", super::generate_session_id()));
        let sub = dir.join("stale_torrent_dir");
        tokio::fs::create_dir_all(&sub).await.unwrap();
        let dht = dir.join("dht.json");
        let stale_file = dir.join("orphan.mkv");
        let nested_file = sub.join("chunk.bin");
        tokio::fs::write(&dht, b"{\"routing\":true}").await.unwrap();
        tokio::fs::write(&stale_file, vec![0xAA; 1024]).await.unwrap();
        tokio::fs::write(&nested_file, vec![0xBB; 2048]).await.unwrap();

        let reclaimed = super::sweep_orphan_cache(&dir).await.unwrap();
        assert!(reclaimed >= 3072);
        assert!(dht.exists());
        assert!(!stale_file.exists());
        assert!(!sub.exists());

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "live network diagnostic for librqbit tracker/DHT metadata resolution"]
    async fn live_diagnose_librqbit_metadata_and_init() {
        use std::sync::atomic::{AtomicU64, Ordering};
        use tracing::field::{Field, Visit};
        use tracing::{Event, Level, Metadata, Subscriber};
        use tracing::span::{Attributes, Id, Record};

        struct PrintVisitor;
        impl Visit for PrintVisitor {
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                eprint!(" {}={:?}", field.name(), value);
            }
        }
        struct PrintSub(AtomicU64);
        impl Subscriber for PrintSub {
            fn enabled(&self, meta: &Metadata<'_>) -> bool {
                *meta.level() <= Level::DEBUG
                    && meta.target() != "librqbit::chunk_tracker"
                    && (meta.target().starts_with("librqbit")
                        || meta.target().starts_with("nuvio_engine"))
            }
            fn new_span(&self, _: &Attributes<'_>) -> Id {
                Id::from_u64(self.0.fetch_add(1, Ordering::Relaxed) + 1)
            }
            fn record(&self, _: &Id, _: &Record<'_>) {}
            fn record_follows_from(&self, _: &Id, _: &Id) {}
            fn event(&self, event: &Event<'_>) {
                let meta = event.metadata();
                if !self.enabled(meta) {
                    return;
                }
                eprint!("[{}] {}", meta.level(), meta.target());
                event.record(&mut PrintVisitor);
                eprintln!();
            }
            fn enter(&self, _: &Id) {}
            fn exit(&self, _: &Id) {}
        }

        let _ = tracing::subscriber::set_global_default(PrintSub(AtomicU64::new(0)));

        let tmp = std::env::temp_dir().join("nuvio_p2p_diag");
        let _ = std::fs::remove_dir_all(&tmp);
        let engine = super::TorrentEngine::with_metadata_timeout(
            &tmp,
            std::time::Duration::from_secs(20),
        )
        .await
        .expect("engine init");

        // Test well-seeded public legal magnet (Big Buck Bunny) with Stremio tracker + dht sources.
        let req = P2pStartRequest {
            info_hash: Some("dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".into()),
            sources: vec![
                "tracker:udp://tracker.opentrackr.org:1337/announce".into(),
                "tracker:http://tracker.opentrackr.org:1337/announce".into(),
                "dht:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c".into(),
            ],
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let res = engine.start_stream(req).await;
        let handle = res.expect("live torrent resolution should succeed");
        eprintln!(
            "DIAG_RESULT elapsed={:?} file_name={} file_len={}",
            started.elapsed(),
            handle.file_name,
            handle.file_len
        );
        let _ = engine.stop_all().await;
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn remaining_budget_never_exceeds_shared_deadline() {
        let now = tokio::time::Instant::now();
        let deadline = now + std::time::Duration::from_secs(45);
        let first = super::remaining_duration(deadline, now).expect("has budget");
        assert_eq!(first, std::time::Duration::from_secs(45));
        let later = now + std::time::Duration::from_secs(30);
        let second = super::remaining_duration(deadline, later).expect("remaining budget");
        assert_eq!(second, std::time::Duration::from_secs(15));
        assert!(super::remaining_duration(deadline, deadline).is_none());
        assert!(super::remaining_duration(deadline, deadline + std::time::Duration::from_secs(1)).is_none());
    }

    #[test]
    fn strip_prefix_ascii_case_handles_multibyte_utf8_without_panicking() {
        assert_eq!(super::strip_prefix_ascii_case("a😀", "dht:"), None);
        assert_eq!(super::strip_prefix_ascii_case("😀abc", "tracker:"), None);
        assert_eq!(super::strip_prefix_ascii_case("DHT:abc", "dht:"), Some("abc"));
        assert_eq!(
            super::parse_stremio_trackers(&["a😀".into(), "DHT:1234".into()], None).len(),
            super::PUBLIC_FALLBACK_TRACKERS.len()
        );
    }
}
