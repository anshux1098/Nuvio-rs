//! Asynchronous offline download transfer engine (HTTP Range resume & P2P stream saving).

use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch, Mutex, Semaphore};

use crate::error::{EngineError, EngineResult};
use crate::p2p::{P2pStartRequest, TorrentEngine};

const PROGRESS_EMIT_BYTES: u64 = 512 * 1024;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(500);
const CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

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

#[derive(Clone)]
struct ActiveTask {
    cancel_tx: watch::Sender<bool>,
    done_rx: watch::Receiver<bool>,
}

/// Manages background offline downloads with bounded concurrency and HTTP/P2P resume.
#[derive(Clone)]
pub struct DownloadEngine {
    http: reqwest_013::Client,
    p2p_engine: Arc<Mutex<Option<Arc<TorrentEngine>>>>,
    p2p_download_lock: Arc<Mutex<()>>,
    active_tasks: Arc<Mutex<HashMap<String, ActiveTask>>>,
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
            p2p_download_lock: Arc::new(Mutex::new(())),
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
            semaphore: Arc::new(Semaphore::new(2)),
            event_tx,
        };
        (engine, event_rx)
    }

    /// Queues a download transfer, waiting briefly if an earlier cancellation for `id` is wrapping up.
    pub async fn enqueue(&self, req: DownloadTransferRequest) -> EngineResult<()> {
        let (cancel_rx, done_tx) = {
            let mut guard = self.active_tasks.lock().await;
            if let Some(existing) = guard.get(&req.id).cloned() {
                if !*existing.cancel_tx.borrow() {
                    return Ok(());
                }
                drop(guard);
                let mut wait_rx = existing.done_rx;
                if tokio::time::timeout(Duration::from_secs(2), wait_rx.wait_for(|v| *v))
                    .await
                    .is_err()
                {
                    tracing::warn!(
                        id = %req.id,
                        "Timed out waiting for prior download cancellation before re-enqueue"
                    );
                    return Err(EngineError::Resolution(format!(
                        "previous download task for '{}' is still stopping; please retry",
                        req.id
                    )));
                }
                guard = self.active_tasks.lock().await;
                if guard.contains_key(&req.id) {
                    return Ok(());
                }
            }
            let (cancel_tx, cancel_rx) = watch::channel(false);
            let (done_tx, done_rx) = watch::channel(false);
            guard.insert(req.id.clone(), ActiveTask { cancel_tx, done_rx });
            (cancel_rx, done_tx)
        };

        let engine = self.clone();
        tokio::spawn(async move {
            let mut cancel_wait = cancel_rx.clone();
            let _permit = tokio::select! {
                _ = wait_flag(&mut cancel_wait) => {
                    let part_path = part_file_path(&req.target_path);
                    let bytes = match tokio::fs::metadata(&part_path).await {
                        Ok(m) => m.len(),
                        Err(_) => tokio::fs::metadata(&req.target_path).await.map(|m| m.len()).unwrap_or(0),
                    };
                    let _ = engine.event_tx.send(DownloadTransferEvent::Paused {
                        id: req.id.clone(),
                        bytes_downloaded: bytes,
                        total_bytes: None,
                    });
                    engine.finish_task(&req.id, &done_tx).await;
                    return;
                }
                permit = engine.semaphore.acquire() => match permit {
                    Ok(p) => p,
                    Err(_) => {
                        engine.finish_task(&req.id, &done_tx).await;
                        return;
                    }
                }
            };

            if req.source_kind.eq_ignore_ascii_case("p2p") {
                engine.run_p2p_download(req, cancel_rx, done_tx).await;
            } else {
                engine.run_http_download(req, cancel_rx, done_tx).await;
            }
        });

        Ok(())
    }

    async fn finish_task(&self, id: &str, done_tx: &watch::Sender<bool>) {
        self.active_tasks.lock().await.remove(id);
        let _ = done_tx.send(true);
    }

    /// Requests pause/cancellation of an active or queued download.
    pub async fn pause(&self, id: &str) -> bool {
        let guard = self.active_tasks.lock().await;
        if let Some(task) = guard.get(id) {
            let _ = task.cancel_tx.send(true);
            true
        } else {
            false
        }
    }

    /// Requests pause/cancellation and waits up to `timeout` for the task & file handle to exit cleanly.
    pub async fn pause_and_wait(&self, id: &str, timeout: Duration) -> bool {
        let task_opt = {
            let guard = self.active_tasks.lock().await;
            guard.get(id).cloned()
        };
        let Some(mut task) = task_opt else {
            return false;
        };
        let _ = task.cancel_tx.send(true);
        let _ = tokio::time::timeout(timeout, wait_flag(&mut task.done_rx)).await;
        true
    }

    /// Cancels all active downloads cleanly on shutdown.
    pub async fn cancel_all(&self) {
        let tasks: Vec<ActiveTask> = {
            let guard = self.active_tasks.lock().await;
            guard.values().cloned().collect()
        };
        for task in &tasks {
            let _ = task.cancel_tx.send(true);
        }
        for mut task in tasks {
            let _ = tokio::time::timeout(Duration::from_millis(400), wait_flag(&mut task.done_rx)).await;
        }
        if let Some(p2p) = self.p2p_engine.lock().await.take() {
            let _ = p2p.stop_all().await;
        }
    }

    /// Computes total disk bytes used in `dir` (excluding internal `.p2p_tmp` staging directory).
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

    async fn run_http_download(
        &self,
        req: DownloadTransferRequest,
        cancel_rx: watch::Receiver<bool>,
        done_tx: watch::Sender<bool>,
    ) {
        let id = req.id.clone();
        let outcome = self.execute_http_transfer(&req, cancel_rx).await;
        self.finish_task(&id, &done_tx).await;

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

        let part_path = part_file_path(&req.target_path);
        let part_bytes = tokio::fs::metadata(&part_path).await.ok().map(|m| m.len());
        let legacy_target_bytes = if part_bytes.is_none() {
            tokio::fs::metadata(&req.target_path)
                .await
                .ok()
                .map(|m| m.len())
        } else {
            None
        };
        let existing_bytes = part_bytes.or(legacy_target_bytes).unwrap_or(0);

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
            _ = wait_flag(&mut cancel_rx) => {
                return Ok(TransferEnd::Paused { bytes_downloaded: existing_bytes, total_bytes: None });
            }
            res = builder.send() => res.map_err(|e| (existing_bytes, None, format!("HTTP request failed: {e}")))?,
        };

        let status = resp.status();
        let (mut downloaded, total_bytes, mut file) =
            if status == reqwest_013::StatusCode::PARTIAL_CONTENT && existing_bytes > 0 {
                let (range_start, total) = parse_content_range(
                    resp.headers()
                        .get(reqwest_013::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok()),
                );
                let total = total.or_else(|| resp.content_length().map(|len| existing_bytes + len));
                if range_start == Some(existing_bytes) {
                    if let Some(t) = total {
                        if existing_bytes > t {
                            return Err((
                                existing_bytes,
                                total,
                                "local partial file is larger than remote Content-Range total"
                                    .to_string(),
                            ));
                        }
                    }
                    if part_bytes.is_none() && legacy_target_bytes.is_some() {
                        tokio::fs::rename(&req.target_path, &part_path)
                            .await
                            .map_err(|e| {
                                (
                                    existing_bytes,
                                    total,
                                    format!("failed to stage partial download file: {e}"),
                                )
                            })?;
                    }
                    let file = tokio::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&part_path)
                        .await
                        .map_err(|e| {
                            (
                                existing_bytes,
                                total,
                                format!("failed to open download file: {e}"),
                            )
                        })?;
                    (existing_bytes, total, file)
                } else if range_start == Some(0) {
                    tracing::warn!(
                        id = %req.id,
                        existing_bytes,
                        "Server returned Content-Range starting at 0; restarting download from beginning"
                    );
                    let file = tokio::fs::File::create(&part_path)
                        .await
                        .map_err(|e| (0, total, format!("failed to recreate download file: {e}")))?;
                    (0u64, total, file)
                } else {
                    return Err((
                        existing_bytes,
                        total,
                        "server returned missing or mismatched Content-Range start offset"
                            .to_string(),
                    ));
                }
            } else if status == reqwest_013::StatusCode::RANGE_NOT_SATISFIABLE && existing_bytes > 0
            {
                let (_, total) = parse_content_range(
                    resp.headers()
                        .get(reqwest_013::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok()),
                );
                if let Some(total_len) = total {
                    if total_len == existing_bytes {
                        if part_bytes.is_some() {
                            finalize_part_file(&part_path, &req.target_path)
                                .await
                                .map_err(|e| {
                                    (
                                        existing_bytes,
                                        Some(total_len),
                                        format!("failed to finalize download file: {e}"),
                                    )
                                })?;
                        }
                        return Ok(TransferEnd::Completed {
                            bytes_downloaded: existing_bytes,
                            total_bytes: Some(total_len),
                        });
                    }
                }
                return Err((
                    existing_bytes,
                    None,
                    "server rejected resume range (HTTP 416)".to_string(),
                ));
            } else if status.is_success() {
                if existing_bytes > 0 {
                    tracing::warn!(
                        id = %req.id,
                        existing_bytes,
                        "Server ignored Range request (HTTP {}); restarting download from byte 0",
                        status.as_u16()
                    );
                }
                let total = resp.content_length();
                let file = tokio::fs::File::create(&part_path)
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
                _ = wait_flag(&mut cancel_rx) => {
                    let _ = file.flush().await;
                    return Ok(TransferEnd::Paused { bytes_downloaded: downloaded, total_bytes });
                }
                next = tokio::time::timeout(CHUNK_IDLE_TIMEOUT, resp.chunk()) => match next {
                    Ok(res) => res.map_err(|e| (downloaded, total_bytes, format!("stream read failed: {e}")))?,
                    Err(_) => {
                        let _ = file.flush().await;
                        return Err((
                            downloaded,
                            total_bytes,
                            format!("stream stalled (no data for {}s)", CHUNK_IDLE_TIMEOUT.as_secs()),
                        ));
                    }
                }
            };

            let Some(bytes) = chunk else {
                break;
            };
            file.write_all(&bytes)
                .await
                .map_err(|e| (downloaded, total_bytes, format!("disk write failed: {e}")))?;
            downloaded += bytes.len() as u64;

            if downloaded.saturating_sub(last_emit_bytes) >= PROGRESS_EMIT_BYTES
                && last_emit_time.elapsed() >= PROGRESS_EMIT_INTERVAL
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
        file.sync_data()
            .await
            .map_err(|e| (downloaded, total_bytes, format!("disk sync failed: {e}")))?;
        drop(file);
        finalize_part_file(&part_path, &req.target_path)
            .await
            .map_err(|e| {
                (
                    downloaded,
                    total_bytes,
                    format!("failed to finalize download file: {e}"),
                )
            })?;

        Ok(TransferEnd::Completed {
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
        })
    }

    async fn run_p2p_download(
        &self,
        req: DownloadTransferRequest,
        cancel_rx: watch::Receiver<bool>,
        done_tx: watch::Sender<bool>,
    ) {
        let id = req.id.clone();
        let outcome = self.execute_p2p_transfer(&req, cancel_rx).await;
        self.finish_task(&id, &done_tx).await;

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
        let _p2p_guard = tokio::select! {
            _ = wait_flag(&mut cancel_rx) => {
                let bytes = tokio::fs::metadata(&req.target_path).await.map(|m| m.len()).unwrap_or(0);
                return Ok(TransferEnd::Paused { bytes_downloaded: bytes, total_bytes: None });
            }
            g = self.p2p_download_lock.lock() => g,
        };

        let part_path = part_file_path(&req.target_path);
        let part_bytes = tokio::fs::metadata(&part_path).await.ok().map(|m| m.len());
        let legacy_target_bytes = if part_bytes.is_none() {
            tokio::fs::metadata(&req.target_path)
                .await
                .ok()
                .map(|m| m.len())
        } else {
            None
        };
        let existing_bytes = part_bytes.or(legacy_target_bytes).unwrap_or(0);

        let p2p = self
            .get_or_init_p2p(&req.p2p_temp_dir)
            .await
            .map_err(|e| (existing_bytes, None, e.to_string()))?;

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
            _ = wait_flag(&mut cancel_rx) => {
                let _ = p2p.stop_all().await;
                return Ok(TransferEnd::Paused { bytes_downloaded: existing_bytes, total_bytes: None });
            }
            res = p2p.start_stream(start_req) => res.map_err(|e| (existing_bytes, None, e.to_string()))?,
        };

        let opened = p2p.open_stream(&handle.session_id).await;
        let (mut reader, file_len, file_name) = match opened {
            Ok(res) => res,
            Err(err) => {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((existing_bytes, None, err.to_string()));
            }
        };

        let total_bytes = (file_len > 0).then_some(file_len);
        if file_len > 0 && existing_bytes >= file_len {
            let _ = p2p.stop_session(&handle.session_id).await;
            return Ok(TransferEnd::Completed {
                bytes_downloaded: existing_bytes,
                total_bytes: Some(file_len),
            });
        }

        if let Some(parent) = req.target_path.parent() {
            if let Err(e) = tokio::fs::create_dir_all(parent).await {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((
                    existing_bytes,
                    total_bytes,
                    format!("failed to create download directory: {e}"),
                ));
            }
        }

        let (mut file, mut downloaded) = if existing_bytes > 0 {
            if let Err(e) = reader.seek(SeekFrom::Start(existing_bytes)).await {
                let _ = p2p.stop_session(&handle.session_id).await;
                return Err((
                    existing_bytes,
                    total_bytes,
                    format!("failed to seek P2P resume offset: {e}"),
                ));
            }
            let f = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&req.target_path)
                .await
                .map_err(|e| {
                    (
                        existing_bytes,
                        total_bytes,
                        format!("failed to open resume file: {e}"),
                    )
                })?;
            (f, existing_bytes)
        } else {
            let f = tokio::fs::File::create(&req.target_path).await.map_err(|e| {
                (0, total_bytes, format!("failed to create target file: {e}"))
            })?;
            (f, 0u64)
        };

        let _ = self.event_tx.send(DownloadTransferEvent::Started {
            id: req.id.clone(),
            total_bytes,
            file_name: Some(file_name),
        });

        let mut buf = vec![0u8; 64 * 1024];
        let mut last_emit_bytes = downloaded;
        let mut last_emit_time = Instant::now();

        loop {
            let n = tokio::select! {
                _ = wait_flag(&mut cancel_rx) => {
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
                && last_emit_time.elapsed() >= PROGRESS_EMIT_INTERVAL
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
        let _ = file.sync_data().await;
        let _ = p2p.stop_session(&handle.session_id).await;

        Ok(TransferEnd::Completed {
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.or(Some(downloaded)),
        })
    }
}

/// Returns the temporary `.part` staging path used while an HTTP download is in progress.
pub fn part_file_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

async fn finalize_part_file(part_path: &Path, target_path: &Path) -> Result<(), std::io::Error> {
    tokio::fs::rename(part_path, target_path).await
}

async fn wait_flag(rx: &mut watch::Receiver<bool>) {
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

fn parse_content_range(header_val: Option<&str>) -> (Option<u64>, Option<u64>) {
    let Some(raw) = header_val else {
        return (None, None);
    };
    let Some((range_spec, total_part)) = raw.trim().split_once('/') else {
        return (None, None);
    };
    let total = {
        let t = total_part.trim();
        if t == "*" {
            None
        } else {
            t.parse::<u64>().ok()
        }
    };
    let start = range_spec
        .trim()
        .strip_prefix("bytes")
        .map(str::trim)
        .and_then(|s| s.split_once('-'))
        .and_then(|(start_str, _)| start_str.trim().parse::<u64>().ok());
    (start, total)
}

fn dir_size_sync(path: &Path) -> EngineResult<u64> {
    if !path.exists() {
        return Ok(0);
    }
    let mut total = 0u64;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name() == ".p2p_tmp" {
            continue;
        }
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
    fn parses_content_range_start_and_total_safely() {
        assert_eq!(
            parse_content_range(Some("bytes 100-199/500")),
            (Some(100), Some(500))
        );
        assert_eq!(parse_content_range(Some("bytes */1024")), (None, Some(1024)));
        assert_eq!(parse_content_range(Some("bytes 0-10/*")), (Some(0), None));
        assert_eq!(parse_content_range(None), (None, None));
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
                                                format!(
                                                    "bytes {}-{}/{}",
                                                    start,
                                                    data.len() - 1,
                                                    data.len()
                                                ),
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
        assert!(!part_file_path(&target).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn http_download_stages_in_part_file_and_renames_atomically() {
        let payload = b"staged-download-payload-0123456789";
        let app = Router::new().route(
            "/fresh.bin",
            get(move || async move { (StatusCode::OK, Body::from(payload.to_vec())) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let dir = std::env::temp_dir().join(format!(
            "nuvio_dl_part_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("fresh.bin");
        let part = part_file_path(&target);
        // Seed partial `.part` file to verify `.part` resume and atomic promotion.
        std::fs::write(&part, &payload[..7]).unwrap();

        let (engine, mut rx) = DownloadEngine::new();
        engine
            .enqueue(DownloadTransferRequest {
                id: "dl-part".into(),
                target_path: target.clone(),
                source_kind: "http".into(),
                source_url: Some(format!("http://{addr}/fresh.bin")),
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
                ..
            } = ev
            {
                assert_eq!(id, "dl-part");
                assert_eq!(bytes_downloaded, payload.len() as u64);
                completed = true;
                break;
            }
        }
        assert!(completed);
        assert_eq!(std::fs::read(&target).unwrap().as_slice(), payload);
        assert!(!part.exists(), ".part file should be renamed into target");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
