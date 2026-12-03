//! P2P torrent session management backed by `librqbit`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent, Session, SessionOptions};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::error::{EngineError, EngineResult};
use crate::http_bridge::AsyncReadSeek;

const METADATA_INIT_TIMEOUT: Duration = Duration::from_secs(45);
const VIDEO_EXTENSIONS: &[&str] = &[".mkv", ".mp4", ".webm", ".avi", ".mov"];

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
    pub torrent_id: usize,
    pub handle: Arc<ManagedTorrent>,
    pub file_idx: usize,
    pub file_name: String,
    pub file_len: u64,
}

/// Builds a magnet URI from `info_hash` / `magnet_uri` and Stremio `sources` trackers.
pub fn build_magnet_uri(req: &P2pStartRequest) -> EngineResult<String> {
    let trackers: Vec<String> = req
        .sources
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.strip_prefix("tracker:").unwrap_or(s).to_string())
        .collect();

    if let Some(raw_magnet) = req
        .magnet_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !raw_magnet.to_lowercase().starts_with("magnet:") {
            return Err(EngineError::Resolution(format!(
                "invalid magnet URI: {raw_magnet}"
            )));
        }
        let mut out = raw_magnet.to_string();
        for tr in trackers {
            let encoded: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
            if !out.contains(&encoded) && !out.contains(&tr) {
                out.push_str("&tr=");
                out.push_str(&encoded);
            }
        }
        return Ok(out);
    }

    let hash = req
        .info_hash
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Resolution("missing infoHash and magnetUri".into()))?;

    let mut out = format!("magnet:?xt=urn:btih:{hash}");
    for tr in trackers {
        let encoded: String = url::form_urlencoded::byte_serialize(tr.as_bytes()).collect();
        out.push_str("&tr=");
        out.push_str(&encoded);
    }
    Ok(out)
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

/// Embedded `librqbit` P2P torrent session manager.
pub struct TorrentEngine {
    session: Arc<Session>,
    cache_dir: PathBuf,
    active: RwLock<HashMap<String, TorrentSessionHandle>>,
    next_seq: AtomicU64,
}

impl std::fmt::Debug for TorrentEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TorrentEngine")
            .field("cache_dir", &self.cache_dir)
            .finish()
    }
}

impl TorrentEngine {
    /// Initializes a `librqbit` session storing temporary torrent files in `cache_dir`.
    pub async fn new(cache_dir: impl AsRef<Path>) -> EngineResult<Self> {
        let dir = cache_dir.as_ref().to_path_buf();
        tokio::fs::create_dir_all(&dir).await?;

        let opts = SessionOptions {
            disable_dht: false,
            disable_dht_persistence: true,
            fastresume: false,
            persistence: None,
            enable_upnp_port_forwarding: false,
            ..Default::default()
        };

        let session = Session::new_with_opts(dir.clone(), opts)
            .await
            .map_err(|e| EngineError::P2p(format!("failed to initialize librqbit session: {e:#}")))?;

        Ok(Self {
            session,
            cache_dir: dir,
            active: RwLock::new(HashMap::new()),
            next_seq: AtomicU64::new(1),
        })
    }

    /// Starts streaming a torrent, tearing down any previous active session cleanly first.
    pub async fn start_stream(&self, req: P2pStartRequest) -> EngineResult<TorrentSessionHandle> {
        self.stop_all().await?;

        let magnet = build_magnet_uri(&req)?;
        let add_opts = AddTorrentOptions {
            overwrite: true,
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_url(&magnet), Some(add_opts))
            .await
            .map_err(|e| EngineError::P2p(format!("failed to add torrent: {e:#}")))?;

        let torrent_id = match &response {
            librqbit::AddTorrentResponse::Added(id, _)
            | librqbit::AddTorrentResponse::AlreadyManaged(id, _) => *id,
            librqbit::AddTorrentResponse::ListOnly(_) => {
                return Err(EngineError::P2p("unexpected list_only torrent response".into()));
            }
        };

        let handle = response
            .into_handle()
            .ok_or_else(|| EngineError::P2p("torrent handle unavailable".into()))?;

        if let Err(err) = tokio::time::timeout(METADATA_INIT_TIMEOUT, handle.wait_until_initialized()).await {
            let _ = self
                .session
                .delete(TorrentIdOrHash::Id(torrent_id), true)
                .await;
            return Err(EngineError::P2p(format!(
                "timed out waiting for torrent metadata: {err}"
            )));
        }

        // Wait_until_initialized returns Result; surface initialization errors cleanly.
        if let Err(err) = handle.wait_until_initialized().await {
            let _ = self
                .session
                .delete(TorrentIdOrHash::Id(torrent_id), true)
                .await;
            return Err(EngineError::P2p(format!(
                "torrent initialization failed: {err:#}"
            )));
        }

        let files: Vec<(usize, String, u64)> = handle
            .with_metadata(|meta| {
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
            })
            .map_err(|e| EngineError::P2p(format!("failed to read torrent metadata: {e:#}")))?;

        let selected_idx = select_video_file_index(
            &files,
            req.file_idx,
            req.file_must_include.as_deref(),
        )
        .ok_or_else(|| EngineError::P2p("torrent contains no files".into()))?;

        let (_, file_name, file_len) = files
            .into_iter()
            .find(|(idx, _, _)| *idx == selected_idx)
            .ok_or_else(|| EngineError::P2p("selected file index missing".into()))?;

        let mut only_files = HashSet::new();
        only_files.insert(selected_idx);
        self.session
            .update_only_files(&handle, &only_files)
            .await
            .map_err(|e| EngineError::P2p(format!("failed to restrict torrent files: {e:#}")))?;

        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let session_id = format!("p2p-{seq}-{}", handle.info_hash().as_string());

        let entry = TorrentSessionHandle {
            session_id: session_id.clone(),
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
        let stream = entry
            .handle
            .stream(entry.file_idx)
            .map_err(|e| EngineError::P2p(format!("failed to open torrent file stream: {e:#}")))?;
        Ok((Box::new(stream), entry.file_len, entry.file_name))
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
                u32::try_from(live.snapshot.peer_stats.live).unwrap_or(u32::MAX),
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

    /// Stops and removes `session_id`, deleting cached files from disk.
    pub async fn stop_session(&self, session_id: &str) -> EngineResult<bool> {
        let removed = self.active.write().await.remove(session_id);
        let Some(entry) = removed else {
            return Ok(false);
        };
        self.session
            .delete(TorrentIdOrHash::Id(entry.torrent_id), true)
            .await
            .map_err(|e| EngineError::P2p(format!("failed to stop torrent session: {e:#}")))?;
        Ok(true)
    }

    /// Stops and deletes all active torrent sessions.
    pub async fn stop_all(&self) -> EngineResult<()> {
        let entries: Vec<TorrentSessionHandle> = {
            let mut guard = self.active.write().await;
            guard.drain().map(|(_, v)| v).collect()
        };
        for entry in entries {
            let _ = self
                .session
                .delete(TorrentIdOrHash::Id(entry.torrent_id), true)
                .await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{build_magnet_uri, select_video_file_index, P2pStartRequest};

    #[test]
    fn builds_magnet_from_info_hash_and_tracker_sources() {
        let req = P2pStartRequest {
            info_hash: Some("abcdef0123456789abcdef0123456789abcdef01".into()),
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
}
