//! Asynchronous offline download transfer engine (HTTP Range resume & P2P stream saving).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch, Mutex, Semaphore};

use crate::error::{EngineError, EngineResult};
use crate::p2p::{P2pStartRequest, TorrentEngine};

const PROGRESS_EMIT_BYTES: u64 = 256 * 1024;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(300);

/// Lifecycle events emitted by [`DownloadEngine`] for persistent DB & UI updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadTransferEvent {
    Started {
        id: String,
        total_bytes: Option<u64>,
        file_name: Option<String>,
    },
    Progress {
        id: String,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
    },
    Paused {
        id: String,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
    },
    Completed {
        id: String,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
    },
    Failed {
        id: String,
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
        error: String,
    },
}

/// Transfer specification handed to [`DownloadEngine::enqueue`].
#[derive(Debug, Clone)]
pub struct DownloadTransferRequest {
    pub id: String,
    pub target_path: PathBuf,
    pub source_kind: String,
    pub source_url: Option<String>,
    pub headers: HashMap<String, String>,
    pub info_hash: Option<String>,
    pub file_idx: Option<usize>,
    pub file_must_include: Option<String>,
    pub sources: Vec<String>,
    pub p2p_temp_dir: PathBuf,
}

/// Manages background offline downloads with bounded concurrency and HTTP Range resume.
#[derive(Clone)]
pub struct DownloadEngine {
    http: reqwest_013::Client,
    p2p_engine: Arc<Mutex<Option<Arc<TorrentEngine>>>>,
    active_tokens: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    semaphore: Arc<Semaphore>,
    event_tx: mpsc::UnboundedSender<DownloadTransferEvent>,
}

impl std::fmt::Debug for DownloadEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadEngine").finish_non_exhaustive()
    }
}

impl DownloadEngine {
    /// Creates a transfer engine and returns its companion unbounded event receiver.
    pub fn new() -> (Self, mpsc::UnboundedReceiver<DownloadTransferEvent>) {
        let http = reqwest_013::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .redirect(reqwest_013::redirect::Policy::limited(8))
            .build()
            .unwrap_or_else(|_| reqwest_013::Client::new());
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let engine = Self {
            http,
            p2p_engine: Arc::new(Mutex::new(None)),
            active_tokens: Arc::new(Mutex::new(HashMap::new())),
            semaphore: Arc::new(Semaphore::new(2)),
            event_tx,
        };
        (engine, event_rx)
    }

    /// Queues a download transfer if not already active/queued.
    pub async fn enqueue(&self, req: DownloadTransferRequest) -> EngineResult<()> {
        let cancel_rx = {
            let mut guard = self.active_tokens.lock().await;
            if guard.contains_key(&req.id) {
                return Ok(());
            }
            let (tx, rx) = watch::channel(false);
            guard.insert(req.id.clone(), tx);
            rx
        };

        let engine = self.clone();
        tokio::spawn(async move {
            let mut cancel_wait = cancel_rx.clone();
            let _permit = tokio::select! {
                _ = wait_cancelled(&mut cancel_wait) => {
                    let bytes = tokio::fs::metadata(&req.target_path).await.map(|m| m.len()).unwrap_or(0);
                    let _ = engine.event_tx.send(DownloadTransferEvent::Paused {
                        id: req.id.clone(),
                        bytes_downloaded: bytes,
                        total_bytes: None,
                    });
                    engine.active_tokens.lock().await.remove(&req.id);
                    return;
                }
                permit = engine.semaphore.acquire() => match permit {
                    Ok(p) => p,
                    Err(_) => {
                        engine.active_tokens.lock().await.remove(&req.id);
                        return;
                    }
                }
            };

            if req.source_kind.eq_ignore_ascii_case("p2p") {
                engine.run_p2p_download(req, cancel_rx).await;
            } else {
                engine.run_http_download(req, cancel_rx).await;
            }
        });

        Ok(())
    }

    /// Requests pause/cancellation of an active or queued download.
    pub async fn pause(&self, id: &str) -> bool {
        let guard = self.active_tokens.lock().await;
        if let Some(tx) = guard.get(id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    /// Cancels all active downloads cleanly on shutdown.
    pub async fn cancel_all(&self) {
        let guard = self.active_tokens.lock().await;
        for tx in guard.values() {
            let _ = tx.send(true);
        }
        drop(guard);
        if let Some(p2p) = self.p2p_engine.lock().await.take() {
            let _ = p2p.stop_all().await;
        }
    }

    /// Computes total disk bytes used in `dir`.
    pub async fn directory_size_bytes(dir: impl AsRef<Path>) -> EngineResult<u64> {
        let path = dir.as_ref().to_path_buf();
        tokio::task::spawn_blocking(move || dir_size_sync(&path))
            .await
            .map_err(|e| EngineError::Resolution(format!("directory size join failed: {e}")))?
    }

    async fn get_or_init_p2p(&self, temp_dir: &Path) -> EngineResult<Arc<TorrentEngine>> {
        let mut guard = self.p2p_engine.lock().await;
        if let Some(existing) = guard.as_ref() {
            return Ok(Arc::clone(existing));
        }
        let created = Arc::new(TorrentEngine::new(temp_dir).await?);
        *guard = Some(Arc::clone(&created));
        Ok(created)
    }

    async fn run_http_download(&self, req: DownloadTransferRequest, cancel_rx: watch::Receiver<bool>) {
        let id = req.id.clone();
        let outcome = self.execute_http_transfer(&req, cancel_rx).await;
        self.active_tokens.lock().await.remove(&id);

        match outcome {
            Ok(TransferEnd::Completed {
                bytes_downloaded,
                total_bytes,
            }) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Completed {
                    id,
                    bytes_downloaded,
                    total_bytes,
                });
            }
            Ok(TransferEnd::Paused {
                bytes_downloaded,
                total_bytes,
            }) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Paused {
                    id,
                    bytes_downloaded,
                    total_bytes,
                });
            }
            Err((bytes_downloaded, total_bytes, err)) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Failed {
                    id,
                    bytes_downloaded,
                    total_bytes,
                    error: err,
                });
            }
        }
    }

    async fn execute_http_transfer(
        &self,
        req: &DownloadTransferRequest,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<TransferEnd, (u64, Option<u64>, String)> {
        let url = req
            .source_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| (0, None, "missing HTTP download URL".to_string()))?;

        if let Some(parent) = req.target_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| (0, None, format!("failed to create download directory: {e}")))?;
        }

        let existing_bytes = tokio::fs::metadata(&req.target_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let mut builder = self.http.get(url);
        for (k, v) in &req.headers {
            let lower = k.to_ascii_lowercase();
            if lower == "host" || lower == "content-length" || lower == "range" {
                continue;
            }
            builder = builder.header(k.as_str(), v.as_str());
        }
        if existing_bytes > 0 {
            builder = builder.header("Range", format!("bytes={existing_bytes}-"));
        }

        let mut resp = tokio::select! {
            _ = wait_cancelled(&mut cancel_rx) => {
                return Ok(TransferEnd::Paused { bytes_downloaded: existing_bytes, total_bytes: None });
            }
            res = builder.send() => res.map_err(|e| (existing_bytes, None, format!("HTTP request failed: {e}")))?,
        };

        let status = resp.status();
        let (mut downloaded, total_bytes, mut file) =
            if status == reqwest_013::StatusCode::PARTIAL_CONTENT && existing_bytes > 0 {
                let total = parse_content_range_total(
                    resp.headers()
                        .get(reqwest_013::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok()),
                )
                .or_else(|| resp.content_length().map(|len| existing_bytes + len));
                let file = tokio::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&req.target_path)
                    .await
                    .map_err(|e| {
                        (
                            existing_bytes,
                            total,
                            format!("failed to open download file: {e}"),
                        )
                    })?;
                (existing_bytes, total, file)
            } else if status == reqwest_013::StatusCode::RANGE_NOT_SATISFIABLE && existing_bytes > 0
            {
                if let Some(total) = parse_content_range_total(
                    resp.headers()
                        .get(reqwest_013::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok()),
                ) {
                    if total == existing_bytes {
                        return Ok(TransferEnd::Completed {
                            bytes_downloaded: existing_bytes,
                            total_bytes: Some(total),
                        });
                    }
                }
                return Err((
                    existing_bytes,
                    None,
                    "server rejected resume range (HTTP 416)".to_string(),
                ));
            } else if status.is_success() {
                let total = resp.content_length();
                let file = tokio::fs::File::create(&req.target_path)
                    .await
                    .map_err(|e| (0, total, format!("failed to create download file: {e}")))?;
                (0u64, total, file)
            } else {
                return Err((
                    existing_bytes,
                    None,
                    format!("download returned HTTP {}", status.as_u16()),
                ));
            };

        let _ = self.event_tx.send(DownloadTransferEvent::Started {
            id: req.id.clone(),
            total_bytes,
            file_name: None,
        });

        let mut last_emit_bytes = downloaded;
        let mut last_emit_time = Instant::now();

        loop {
            let chunk = tokio::select! {
                _ = wait_cancelled(&mut cancel_rx) => {
                    let _ = file.flush().await;
                    return Ok(TransferEnd::Paused { bytes_downloaded: downloaded, total_bytes });
                }
                next = resp.chunk() => next.map_err(|e| (downloaded, total_bytes, format!("stream read failed: {e}")))?,
            };

            let Some(bytes) = chunk else {
                break;
            };
            file.write_all(&bytes)
                .await
                .map_err(|e| (downloaded, total_bytes, format!("disk write failed: {e}")))?;
            downloaded += bytes.len() as u64;

            if downloaded.saturating_sub(last_emit_bytes) >= PROGRESS_EMIT_BYTES
                || last_emit_time.elapsed() >= PROGRESS_EMIT_INTERVAL
            {
                last_emit_bytes = downloaded;
                last_emit_time = Instant::now();
                let _ = self.event_tx.send(DownloadTransferEvent::Progress {
                    id: req.id.clone(),
                    bytes_downloaded: downloaded,
                    total_bytes,
                });
            }
        }

        file.flush()
            .await
            .map_err(|e| (downloaded, total_bytes, format!("disk flush failed: {e}")))?;

        Ok(TransferEnd::Completed {
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
        })
    }

    async fn run_p2p_download(&self, req: DownloadTransferRequest, cancel_rx: watch::Receiver<bool>) {
        let id = req.id.clone();
        let outcome = self.execute_p2p_transfer(&req, cancel_rx).await;
        self.active_tokens.lock().await.remove(&id);

        match outcome {
            Ok(TransferEnd::Completed {
                bytes_downloaded,
                total_bytes,
            }) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Completed {
                    id,
                    bytes_downloaded,
                    total_bytes,
                });
            }
            Ok(TransferEnd::Paused {
                bytes_downloaded,
                total_bytes,
            }) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Paused {
                    id,
                    bytes_downloaded,
                    total_bytes,
                });
            }
            Err((bytes_downloaded, total_bytes, err)) => {
                let _ = self.event_tx.send(DownloadTransferEvent::Failed {
                    id,
                    bytes_downloaded,
                    total_bytes,
                    error: err,
                });
            }
        }
    }

    async fn execute_p2p_transfer(
        &self,
        req: &DownloadTransferRequest,
        mut cancel_rx: watch::Receiver<bool>,
    ) -> Result<TransferEnd, (u64, Option<u64>, String)> {
        let p2p = self
            .get_or_init_p2p(&req.p2p_temp_dir)
            .await
            .map_err(|e| (0, None, e.to_string()))?;

        let start_req = P2pStartRequest {
            magnet_uri: req
                .source_url
                .as_deref()
                .filter(|u| u.starts_with("magnet:"))
                .map(ToString::to_string),
            info_hash: req.info_hash.clone(),
            file_idx: req.file_idx,
            file_must_include: req.file_must_include.clone(),
            sources: req.sources.clone(),
        };

        let handle = tokio::select! {
            _ = wait_cancelled(&mut cancel_rx) => return Ok(TransferEnd::Paused { bytes_downloaded: 0, total_bytes: None }),
            res = p2p.start_stream(start_req) => res.map_err(|e| (0, None, e.to_string()))?,
        };

        let opened = p2p.open_stream(&handle.session_id).await;
        let (mut reader, file_len, file_name) = match opened {
            Ok(res) => res,
            Err(err) => {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((0, None, err.to_string()));
            }
        };

        if let Some(parent) = req.target_path.parent() {
            if let Err(e) = tokio::fs::create_dir_all(parent).await {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((
                    0,
                    Some(file_len),
                    format!("failed to create download directory: {e}"),
                ));
            }
        }

        let mut file = match tokio::fs::File::create(&req.target_path).await {
            Ok(f) => f,
            Err(e) => {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((0, Some(file_len), format!("failed to create target file: {e}")));
            }
        };

        let total_bytes = (file_len > 0).then_some(file_len);
        let _ = self.event_tx.send(DownloadTransferEvent::Started {
            id: req.id.clone(),
            total_bytes,
            file_name: Some(file_name),
        });

        let mut buf = vec![0u8; 64 * 1024];
        let mut downloaded: u64 = 0;
        let mut last_emit_bytes = 0u64;
        let mut last_emit_time = Instant::now();

        loop {
            let n = tokio::select! {
                _ = wait_cancelled(&mut cancel_rx) => {
                    let _ = file.flush().await;
                    let _ = p2p.stop_session(&handle.session_id).await;
                    return Ok(TransferEnd::Paused { bytes_downloaded: downloaded, total_bytes });
                }
                res = reader.read(&mut buf) => match res {
                    Ok(n) => n,
                    Err(e) => {
                        let _ = p2p.stop_session(&handle.session_id).await;
                        return Err((downloaded, total_bytes, format!("P2P stream read failed: {e}")));
                    }
                }
            };

            if n == 0 {
                break;
            }
            if let Err(e) = file.write_all(&buf[..n]).await {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((downloaded, total_bytes, format!("disk write failed: {e}")));
            }
            downloaded += n as u64;

            if downloaded.saturating_sub(last_emit_bytes) >= PROGRESS_EMIT_BYTES
                || last_emit_time.elapsed() >= PROGRESS_EMIT_INTERVAL
            {
                last_emit_bytes = downloaded;
                last_emit_time = Instant::now();
                let _ = self.event_tx.send(DownloadTransferEvent::Progress {
                    id: req.id.clone(),
                    bytes_downloaded: downloaded,
                    total_bytes,
                });
            }
        }

        let _ = file.flush().await;
        let _ = p2p.stop_session(&handle.session_id).await;

        Ok(TransferEnd::Completed {
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
        })
    }
}

async fn wait_cancelled(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    let _ = rx.wait_for(|v| *v).await;
}

enum TransferEnd {
    Completed {
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
    },
    Paused {
        bytes_downloaded: u64,
        total_bytes: Option<u64>,
    },
}

fn parse_content_range_total(header_val: Option<&str>) -> Option<u64> {
    let (_, total_part) = header_val?.trim().split_once('/')?;
    let trimmed = total_part.trim();
    if trimmed == "*" {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

fn dir_size_sync(path: &Path) -> EngineResult<u64> {
    if !path.exists() {
        return Ok(0);
    }
    let mut total = 0u64;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_sync(&entry.path())?);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{header, HeaderMap, StatusCode},
        response::IntoResponse,
        routing::get,
        Router,
    };

    #[test]
    fn parses_content_range_total_safely() {
        assert_eq!(parse_content_range_total(Some("bytes 100-199/500")), Some(500));
        assert_eq!(parse_content_range_total(Some("bytes */1024")), Some(1024));
        assert_eq!(parse_content_range_total(Some("bytes 0-10/*")), None);
        assert_eq!(parse_content_range_total(None), None);
    }

    #[tokio::test]
    async fn http_download_resumes_with_range_header() {
        let payload = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let payload_arc = Arc::new(payload.to_vec());

        let app = Router::new().route(
            "/video.bin",
            get({
                let payload = Arc::clone(&payload_arc);
                move |headers: HeaderMap| {
                    let data = Arc::clone(&payload);
                    async move {
                        if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok())
                        {
                            if let Some(start_str) =
                                range.strip_prefix("bytes=").and_then(|s| s.strip_suffix('-'))
                            {
                                if let Ok(start) = start_str.parse::<usize>() {
                                    if start < data.len() {
                                        let slice = data[start..].to_vec();
                                        return (
                                            StatusCode::PARTIAL_CONTENT,
                                            [(
                                                header::CONTENT_RANGE,
                                                format!("bytes {}-{}/{}", start, data.len() - 1, data.len()),
                                            )],
                                            Body::from(slice),
                                        )
                                            .into_response();
                                    }
                                }
                            }
                        }
                        (StatusCode::OK, Body::from(data.as_ref().clone())).into_response()
                    }
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = std::env::temp_dir().join(format!(
            "nuvio_dl_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("movie.bin");
        // Seed first 10 bytes to simulate resumed partial download.
        std::fs::write(&target, &payload[..10]).unwrap();

        let (engine, mut rx) = DownloadEngine::new();
        engine
            .enqueue(DownloadTransferRequest {
                id: "dl-range".into(),
                target_path: target.clone(),
                source_kind: "http".into(),
                source_url: Some(format!("http://{addr}/video.bin")),
                headers: HashMap::new(),
                info_hash: None,
                file_idx: None,
                file_must_include: None,
                sources: vec![],
                p2p_temp_dir: dir.join(".p2p_tmp"),
            })
            .await
            .unwrap();

        let mut completed = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("event timeout")
        {
            if let DownloadTransferEvent::Completed {
                id,
                bytes_downloaded,
                total_bytes,
            } = ev
            {
                assert_eq!(id, "dl-range");
                assert_eq!(bytes_downloaded, payload.len() as u64);
                assert_eq!(total_bytes, Some(payload.len() as u64));
                completed = true;
                break;
            }
        }
        assert!(completed);
        let written = std::fs::read(&target).unwrap();
        assert_eq!(written.as_slice(), payload);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
