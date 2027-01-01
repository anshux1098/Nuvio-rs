//! Bounded-RAM parallel Range ring-buffer proxy with pinned MKV head/tail seek regions,
//! `seek_epoch` rapid-seek cancellation, SSRF/redirect guards, and idle-reader tracking.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::{Bytes, BytesMut};
use reqwest_013::header::{
    HeaderMap as ReqHeaderMap, HeaderName as ReqHeaderName, HeaderValue as ReqHeaderValue,
    ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE, RETRY_AFTER,
};
use reqwest_013::{redirect, Client, StatusCode};
use tokio::sync::{watch, Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::error::{EngineError, EngineResult};
use crate::p2p::infer_video_content_type;

/// Step-down chunk sizes used when global RAM budget is constrained.
pub const RING_CHUNK_STEP_DOWNS: &[usize] = &[
    4 * 1024 * 1024,
    2 * 1024 * 1024,
    1024 * 1024,
    512 * 1024,
    256 * 1024,
    64 * 1024,
];

/// Default global RAM cap across all active HTTP Range ring-buffer sessions (64 MiB).
pub const DEFAULT_RANGE_PROXY_BUDGET_BYTES: usize = 64 * 1024 * 1024;

/// Default parallel Range chunk size (2 MiB).
pub const DEFAULT_RANGE_CHUNK_SIZE: usize = 2 * 1024 * 1024;

/// Default number of concurrent HTTP Range prefetch workers.
pub const DEFAULT_PREFETCH_WORKERS: usize = 8;

/// Pinned byte window at the start of large MKV files so header probing stays instant.
pub const DEFAULT_MKV_PIN_BYTES: u64 = 2 * 1024 * 1024;

/// Pinned byte window at the end of very large (>= 10 GiB) MKV files for Cues/index seeks.
pub const DEFAULT_MKV_TAIL_LARGE_BYTES: u64 = 4 * 1024 * 1024;

/// File size threshold (10 GiB) above which tail pinning bumps to 4 MiB.
pub const LARGE_MKV_TAIL_THRESHOLD_BYTES: u64 = 10 * 1024 * 1024 * 1024;

/// Default idle timeout for reaping orphaned HTTP proxy sessions with 0 active readers.
pub const DEFAULT_PROXY_IDLE_SECS: u64 = 60;

const UPSTREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const UPSTREAM_READ_TIMEOUT: Duration = Duration::from_secs(20);
const FAILED_CHUNK_COOLDOWN_SECS: u64 = 8;
const MAX_RETRY_AFTER_SECS: u64 = 2;
const MAX_REDIRECT_HOPS: usize = 5;

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Returns `true` if `url_str` targets a loopback address (`localhost`, `127.0.0.1`, `[::1]`).
pub fn is_loopback_url(url_str: &str) -> bool {
    let Ok(parsed) = Url::parse(url_str.trim()) else {
        return false;
    };
    is_loopback_host(&parsed)
}

fn is_loopback_host(parsed: &Url) -> bool {
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if bare.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    false
}

fn is_private_ipv4(v4: std::net::Ipv4Addr) -> bool {
    let octets = v4.octets();
    let is_cgnat = octets[0] == 100 && (64..=127).contains(&octets[1]);
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || is_cgnat
}

fn is_private_or_link_local_host(parsed: &Url) -> bool {
    if is_loopback_host(parsed) {
        return true;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let bare = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => is_private_ipv4(v4),
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || v6.to_ipv4_mapped().is_some_and(is_private_ipv4)
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Returns `true` if this URL should go through the in-process parallel Range proxy.
///
/// Bypasses loopback proxies (e.g., `veloce-4k` `/play/<token>` or our own bridge),
/// HLS playlists/segments, and non-HTTP(S) schemes.
pub fn should_use_range_proxy(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    if is_loopback_host(url) {
        return false;
    }
    let path = url.path().to_ascii_lowercase();
    if path.ends_with(".m3u8") || path.ends_with(".mpd") || path.contains("/hls/") {
        return false;
    }
    if let Some(query) = url.query() {
        let lower_q = query.to_ascii_lowercase();
        if lower_q.contains(".m3u8") || lower_q.contains("format=hls") {
            return false;
        }
    }
    true
}

/// Parses `(start, end, total)` from a `Content-Range: bytes X-Y/TOTAL` header.
pub fn parse_content_range_bounds(header_val: &str) -> Option<(u64, u64, Option<u64>)> {
    let trimmed = header_val.trim();
    let rest = trimmed
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bytes "))
        .map(|_| &trimmed[6..])?;
    let (range_part, total_part) = rest.split_once('/')?;
    let (start_s, end_s) = range_part.trim().split_once('-')?;
    let start = start_s.trim().parse::<u64>().ok()?;
    let end = end_s.trim().parse::<u64>().ok()?;
    if end < start {
        return None;
    }
    let total = {
        let trimmed = total_part.trim();
        if trimmed == "*" {
            None
        } else {
            Some(trimmed.parse::<u64>().ok().filter(|&n| n > 0)?)
        }
    };
    Some((start, end, total))
}

/// Parses the total length suffix from a `Content-Range: bytes X-Y/TOTAL` header.
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    parse_content_range_bounds(header_val).and_then(|(_, _, total)| total)
}

/// Computes `(head_pin, tail_pin)` byte sizes based on total file length.
pub fn mkv_pin_windows(total_len: u64) -> (u64, u64) {
    if total_len < 4 * 1024 * 1024 {
        return (0, 0);
    }
    let max_each = total_len / 4;
    let head = DEFAULT_MKV_PIN_BYTES.min(max_each);
    let tail_target = if total_len >= LARGE_MKV_TAIL_THRESHOLD_BYTES {
        DEFAULT_MKV_TAIL_LARGE_BYTES
    } else {
        DEFAULT_MKV_PIN_BYTES
    };
    let tail = tail_target.min(max_each);
    (head, tail)
}

/// Global bounded RAM accounting shared across all active HTTP Range ring buffers.
#[derive(Debug)]
pub struct GlobalBufferBudget {
    cap: AtomicUsize,
    allocated: AtomicUsize,
}

impl Default for GlobalBufferBudget {
    fn default() -> Self {
        Self::new(DEFAULT_RANGE_PROXY_BUDGET_BYTES)
    }
}

impl GlobalBufferBudget {
    pub fn new(cap_bytes: usize) -> Self {
        Self {
            cap: AtomicUsize::new(cap_bytes.max(1024 * 1024)),
            allocated: AtomicUsize::new(0),
        }
    }

    pub fn cap(&self) -> usize {
        self.cap.load(Ordering::Relaxed)
    }

    pub fn allocated(&self) -> usize {
        self.allocated.load(Ordering::Relaxed)
    }

    pub fn try_reserve(&self, bytes: usize) -> bool {
        let cap = self.cap();
        let mut cur = self.allocated.load(Ordering::Relaxed);
        loop {
            let next = cur.saturating_add(bytes);
            if next > cap {
                return false;
            }
            match self.allocated.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn release(&self, bytes: usize) {
        let mut cur = self.allocated.load(Ordering::Relaxed);
        loop {
            let next = cur.saturating_sub(bytes);
            match self.allocated.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
    }
}

/// Chooses the largest chunk size that fits in `remaining_budget`.
pub fn select_chunk_size(remaining_budget: usize) -> usize {
    for &size in RING_CHUNK_STEP_DOWNS {
        if remaining_budget >= size {
            return size;
        }
    }
    *RING_CHUNK_STEP_DOWNS.last().unwrap_or(&65_536)
}

/// Bounded in-memory byte-range store that pins MKV head/tail chunks against eviction.
pub struct RangeRingBuffer {
    total_len: u64,
    head_pin_bytes: u64,
    tail_pin_bytes: u64,
    budget: Arc<GlobalBufferBudget>,
    chunks: Mutex<BTreeMap<u64, Bytes>>,
}

impl RangeRingBuffer {
    pub fn new(total_len: u64, budget: Arc<GlobalBufferBudget>) -> Self {
        let (mut head, mut tail) = mkv_pin_windows(total_len);
        let max_pin_total = (budget.cap() / 2) as u64;
        if head.saturating_add(tail) > max_pin_total {
            let max_each = max_pin_total / 2;
            head = head.min(max_each);
            tail = tail.min(max_each);
        }
        Self {
            total_len,
            head_pin_bytes: head,
            tail_pin_bytes: tail,
            budget,
            chunks: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn with_pins(
        total_len: u64,
        head_pin_bytes: u64,
        tail_pin_bytes: u64,
        budget: Arc<GlobalBufferBudget>,
    ) -> Self {
        Self {
            total_len,
            head_pin_bytes,
            tail_pin_bytes,
            budget,
            chunks: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    pub fn head_pin_bytes(&self) -> u64 {
        self.head_pin_bytes
    }

    pub fn tail_pin_bytes(&self) -> u64 {
        self.tail_pin_bytes
    }

    pub fn is_pinned(&self, offset: u64, len: usize) -> bool {
        if self.head_pin_bytes == 0 && self.tail_pin_bytes == 0 {
            return false;
        }
        let end = offset.saturating_add(len as u64);
        (self.head_pin_bytes > 0 && offset < self.head_pin_bytes)
            || (self.tail_pin_bytes > 0 && end > self.total_len.saturating_sub(self.tail_pin_bytes))
    }

    /// Inserts `data` at `offset`, reserving only the delta against `GlobalBufferBudget` before
    /// replacing any existing chunk so contention never drops previously pinned data.
    pub fn insert(&self, offset: u64, data: Bytes, playhead: u64) -> bool {
        let needed = data.len();
        if needed == 0 {
            return true;
        }
        let mut map = match self.chunks.lock() {
            Ok(m) => m,
            Err(_) => return false,
        };
        let prev_len = map.get(&offset).map(Bytes::len).unwrap_or(0);
        let extra = needed.saturating_sub(prev_len);

        if extra > 0 && !self.budget.try_reserve(extra) {
            let mut candidates: Vec<(u64, u64)> = map
                .iter()
                .filter(|(&off, b)| off != offset && !self.is_pinned(off, b.len()))
                .map(|(&off, _)| (off, playhead.abs_diff(off)))
                .collect();
            // Evict farthest-from-playhead unpinned chunks first.
            candidates.sort_by_key(|c| std::cmp::Reverse(c.1));
            let mut freed = false;
            for (evict_off, _) in candidates {
                if let Some(removed) = map.remove(&evict_off) {
                    self.budget.release(removed.len());
                    if self.budget.try_reserve(extra) {
                        freed = true;
                        break;
                    }
                }
            }
            if !freed {
                return false;
            }
        }

        if let Some(old) = map.insert(offset, data) {
            let refund = old.len().saturating_sub(needed);
            if refund > 0 {
                self.budget.release(refund);
            }
        }
        true
    }

    /// Returns `true` if `offset` is already covered by a cached slice.
    pub fn contains_offset(&self, offset: u64) -> bool {
        let Ok(map) = self.chunks.lock() else {
            return false;
        };
        let Some((&start, chunk)) = map.range(..=offset).next_back() else {
            return false;
        };
        offset < start.saturating_add(chunk.len() as u64)
    }

    /// Reads a cached slice covering `offset` if present.
    pub fn read_at(&self, offset: u64, max_len: usize) -> Option<Bytes> {
        let map = self.chunks.lock().ok()?;
        let (&start, chunk) = map.range(..=offset).next_back()?;
        let end = start.saturating_add(chunk.len() as u64);
        if offset >= end {
            return None;
        }
        let rel = (offset - start) as usize;
        let take = max_len.min(chunk.len() - rel);
        Some(chunk.slice(rel..rel + take))
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.lock().map(|m| m.len()).unwrap_or(0)
    }
}

impl Drop for RangeRingBuffer {
    fn drop(&mut self) {
        if let Ok(mut map) = self.chunks.lock() {
            for chunk in map.values() {
                self.budget.release(chunk.len());
            }
            map.clear();
        }
    }
}

/// Validates redirect hops against SSRF (public -> loopback/private) and HTTPS -> HTTP downgrade.
fn redirect_allowed(from: &Url, to: &Url) -> bool {
    if !matches!(to.scheme(), "http" | "https") {
        return false;
    }
    if from.scheme() == "https" && to.scheme() == "http" {
        return false;
    }
    if !is_private_or_link_local_host(from) && is_private_or_link_local_host(to) {
        return false;
    }
    true
}

/// Builds a shared `reqwest_013::Client` with TLS matching the platform (`native-tls` / `rustls`),
/// no total request timeout (so long passthrough streams stay alive), and hardened redirects.
pub fn build_range_http_client() -> EngineResult<Client> {
    let policy = redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= MAX_REDIRECT_HOPS {
            return attempt.error("too many redirects");
        }
        if let Some(prev) = attempt.previous().last() {
            if !redirect_allowed(prev, attempt.url()) {
                return attempt.error("blocked unsafe redirect target");
            }
        }
        attempt.follow()
    });
    Client::builder()
        .connect_timeout(UPSTREAM_CONNECT_TIMEOUT)
        .read_timeout(UPSTREAM_READ_TIMEOUT)
        .redirect(policy)
        .pool_max_idle_per_host(DEFAULT_PREFETCH_WORKERS + 4)
        .build()
        .map_err(|e| EngineError::Resolution(format!("Failed to build HTTP proxy client: {e}")))
}

/// Validates and filters user-supplied request headers for upstream Range requests.
/// Rejects CRLF injection and strips hop-by-hop / range-control headers.
pub fn sanitize_proxy_headers(raw: Option<&HashMap<String, String>>) -> EngineResult<ReqHeaderMap> {
    let mut out = ReqHeaderMap::new();
    let Some(map) = raw else {
        return Ok(out);
    };
    for (k, v) in map {
        let name = k.trim();
        let val = v.trim();
        if name.is_empty() || val.is_empty() {
            continue;
        }
        if name.contains('\r') || name.contains('\n') || val.contains('\r') || val.contains('\n') {
            return Err(EngineError::Resolution(format!(
                "Invalid header '{name}': CRLF characters are forbidden"
            )));
        }
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host"
                | "range"
                | "content-length"
                | "connection"
                | "transfer-encoding"
                | "accept-encoding"
        ) {
            continue;
        }
        let header_name = ReqHeaderName::from_bytes(name.as_bytes()).map_err(|e| {
            EngineError::Resolution(format!("Invalid header name '{name}': {e}"))
        })?;
        let header_val = ReqHeaderValue::from_str(val).map_err(|e| {
            EngineError::Resolution(format!("Invalid header value for '{name}': {e}"))
        })?;
        out.insert(header_name, header_val);
    }
    Ok(out)
}

/// Result of probing an upstream HTTP(S) media URL.
#[derive(Debug, Clone)]
pub struct HttpProbeResult {
    pub final_url: String,
    pub total_len: u64,
    pub range_supported: bool,
    pub content_type: String,
}

/// Probes upstream for `Content-Length`, `Accept-Ranges: bytes`, `Content-Type`, and post-redirect URL.
pub async fn probe_upstream(
    client: &Client,
    url: &str,
    headers: &ReqHeaderMap,
    known_size: Option<u64>,
) -> EngineResult<HttpProbeResult> {
    let fallback_ct = infer_content_type_from_url(url);

    // Try fast HEAD first.
    let head_res = client.head(url).headers(headers.clone()).send().await;
    if let Ok(resp) = head_res {
        if resp.status().is_success() {
            let final_url = resp.url().to_string();
            let ct = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| fallback_ct.clone());
            let accept_ranges = resp
                .headers()
                .get(ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_ascii_lowercase().contains("bytes"))
                .unwrap_or(false);
            let content_len = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|&n| n > 0)
                .or(known_size.filter(|&n| n > 0));
            if let Some(total_len) = content_len {
                if accept_ranges {
                    return Ok(HttpProbeResult {
                        final_url,
                        total_len,
                        range_supported: true,
                        content_type: ct,
                    });
                }
            }
        }
    }

    // Fallback: probe with `Range: bytes=0-0` (handles CDNs that reject HEAD or omit Accept-Ranges).
    let range_res = client
        .get(url)
        .headers(headers.clone())
        .header(RANGE, "bytes=0-0")
        .send()
        .await;
    if let Ok(resp) = range_res {
        let status = resp.status();
        let final_url = resp.url().to_string();
        let ct = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
            .unwrap_or_else(|| fallback_ct.clone());
        if status == StatusCode::PARTIAL_CONTENT {
            let total_len = resp
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .or(known_size.filter(|&n| n > 0))
                .unwrap_or(0);
            if total_len > 0 {
                return Ok(HttpProbeResult {
                    final_url,
                    total_len,
                    range_supported: true,
                    content_type: ct,
                });
            }
        }
        if status.is_success() {
            let total_len = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|&n| n > 0)
                .or(known_size.filter(|&n| n > 0))
                .unwrap_or(0);
            return Ok(HttpProbeResult {
                final_url,
                total_len,
                range_supported: false,
                content_type: ct,
            });
        }
    }

    Ok(HttpProbeResult {
        final_url: url.to_string(),
        total_len: known_size.unwrap_or(0),
        range_supported: false,
        content_type: fallback_ct,
    })
}

fn infer_content_type_from_url(url: &str) -> String {
    let path = Url::parse(url)
        .ok()
        .map(|u| u.path().to_string())
        .unwrap_or_else(|| url.to_string());
    infer_video_content_type(&path).to_string()
}

/// RAII guard tracking an active HTTP reader on a `RemoteHttpProxySession`.
pub struct ProxyReaderGuard {
    session: Arc<RemoteHttpProxySession>,
}

impl Drop for ProxyReaderGuard {
    fn drop(&mut self) {
        self.session
            .last_active_unix
            .store(now_unix_secs(), Ordering::Release);
        self.session.active_readers.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Active parallel HTTP Range ring-buffer proxy session registered on `LocalHttpBridge`.
pub struct RemoteHttpProxySession {
    client: Client,
    url: String,
    headers: ReqHeaderMap,
    content_type: String,
    total_len: u64,
    range_supported: bool,
    chunk_size: usize,
    prefetch_workers: usize,
    ring: Arc<RangeRingBuffer>,
    inflight: Arc<Mutex<HashSet<u64>>>,
    failed_cooldown: Arc<Mutex<HashMap<u64, u64>>>,
    chunk_notify: Arc<Notify>,
    worker_sem: Arc<Semaphore>,
    last_cursor: AtomicU64,
    active_readers: AtomicUsize,
    last_active_unix: AtomicU64,
    seek_epoch_tx: watch::Sender<u64>,
    cancel: CancellationToken,
}

impl RemoteHttpProxySession {
    /// Probes `url` and creates a bounded-RAM parallel Range proxy session.
    /// Pins the post-redirect `final_url` and immediately starts MKV head + tail prefetch.
    pub async fn open(
        client: Client,
        url: String,
        headers: ReqHeaderMap,
        known_size: Option<u64>,
        budget: Arc<GlobalBufferBudget>,
    ) -> EngineResult<Arc<Self>> {
        let parsed = Url::parse(&url)
            .map_err(|e| EngineError::Resolution(format!("Invalid HTTP proxy URL: {e}")))?;
        if !should_use_range_proxy(&parsed) {
            return Err(EngineError::Resolution(
                "URL is bypassed from parallel Range proxy".to_string(),
            ));
        }

        let probe = probe_upstream(&client, &url, &headers, known_size).await?;
        let mut pinned_headers = headers;
        if let Ok(final_parsed) = Url::parse(&probe.final_url) {
            if parsed.origin() != final_parsed.origin() {
                pinned_headers.remove(reqwest_013::header::AUTHORIZATION);
                pinned_headers.remove(reqwest_013::header::PROXY_AUTHORIZATION);
                pinned_headers.remove(reqwest_013::header::COOKIE);
            }
        }
        let chunk_size = select_chunk_size(budget.cap()).min(DEFAULT_RANGE_CHUNK_SIZE);
        let ring = Arc::new(RangeRingBuffer::new(probe.total_len, budget));
        let (seek_epoch_tx, _) = watch::channel(0u64);

        let session = Arc::new(Self {
            client,
            url: probe.final_url,
            headers: pinned_headers,
            content_type: probe.content_type,
            total_len: probe.total_len,
            range_supported: probe.range_supported && probe.total_len > 0,
            chunk_size,
            prefetch_workers: DEFAULT_PREFETCH_WORKERS,
            ring,
            inflight: Arc::new(Mutex::new(HashSet::new())),
            failed_cooldown: Arc::new(Mutex::new(HashMap::new())),
            chunk_notify: Arc::new(Notify::new()),
            worker_sem: Arc::new(Semaphore::new(DEFAULT_PREFETCH_WORKERS)),
            last_cursor: AtomicU64::new(0),
            active_readers: AtomicUsize::new(0),
            last_active_unix: AtomicU64::new(now_unix_secs()),
            seek_epoch_tx,
            cancel: CancellationToken::new(),
        });

        if session.range_supported {
            session.spawn_head_tail_prefetch();
        }
        Ok(session)
    }

    /// Acquires an RAII reader guard marking this session actively consumed.
    pub fn acquire_reader(self: &Arc<Self>) -> ProxyReaderGuard {
        self.active_readers.fetch_add(1, Ordering::AcqRel);
        self.last_active_unix
            .store(now_unix_secs(), Ordering::Relaxed);
        ProxyReaderGuard {
            session: Arc::clone(self),
        }
    }

    /// Returns `true` if this session has zero active readers and has been idle >= `max_idle_secs`.
    pub fn is_idle_expired(&self, max_idle_secs: u64) -> bool {
        self.active_readers.load(Ordering::Acquire) == 0
            && now_unix_secs().saturating_sub(self.last_active_unix.load(Ordering::Acquire))
                >= max_idle_secs
    }

    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    pub fn range_supported(&self) -> bool {
        self.range_supported
    }

    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    pub fn chunk_size(&self) -> usize {
        self.chunk_size
    }

    pub fn seek_epoch(&self) -> u64 {
        *self.seek_epoch_tx.borrow()
    }

    /// Returns `true` if cancellation was triggered on this session.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Future that completes when this session is cancelled.
    pub async fn cancelled(&self) {
        self.cancel.cancelled().await;
    }

    /// Cancels all in-flight lookahead workers immediately (called on session close/unregister).
    pub fn cancel_all(&self) {
        self.cancel.cancel();
        let next_epoch = self.seek_epoch_tx.borrow().wrapping_add(1);
        let _ = self.seek_epoch_tx.send(next_epoch);
        self.chunk_notify.notify_waiters();
    }

    /// Records a read cursor at `offset`. If this is an out-of-window seek, bumps `seek_epoch`
    /// so stale lookahead workers abort immediately.
    pub fn record_seek_and_get_epoch(&self, offset: u64) -> u64 {
        self.last_active_unix
            .store(now_unix_secs(), Ordering::Relaxed);
        let prev = self.last_cursor.swap(offset, Ordering::AcqRel);
        let window = (self.chunk_size as u64).saturating_mul((self.prefetch_workers as u64) + 2);
        if offset.abs_diff(prev) > window {
            let next_epoch = self.seek_epoch_tx.borrow().wrapping_add(1);
            let _ = self.seek_epoch_tx.send(next_epoch);
            return next_epoch;
        }
        *self.seek_epoch_tx.borrow()
    }

    /// Opens a zero-buffer passthrough upstream stream (used when Range is unsupported).
    pub async fn open_passthrough_response(&self) -> EngineResult<reqwest_013::Response> {
        let resp = self
            .client
            .get(&self.url)
            .headers(self.headers.clone())
            .send()
            .await
            .map_err(|e| EngineError::Resolution(format!("Upstream GET failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(EngineError::Resolution(format!(
                "Upstream returned HTTP {}",
                resp.status()
            )));
        }
        Ok(resp)
    }

    fn align_chunk_start(&self, offset: u64) -> u64 {
        let cs = self.chunk_size as u64;
        (offset / cs) * cs
    }

    fn is_in_cooldown(&self, chunk_start: u64) -> bool {
        let now = now_unix_secs();
        let Ok(mut map) = self.failed_cooldown.lock() else {
            return false;
        };
        if let Some(&until) = map.get(&chunk_start) {
            if until > now {
                return true;
            }
            map.remove(&chunk_start);
        }
        false
    }

    fn mark_cooldown(&self, chunk_start: u64) {
        let now = now_unix_secs();
        if let Ok(mut map) = self.failed_cooldown.lock() {
            if map.len() > 256 {
                map.retain(|_, &mut until| until > now);
            }
            map.insert(chunk_start, now.saturating_add(FAILED_CHUNK_COOLDOWN_SECS));
        }
    }

    fn spawn_head_tail_prefetch(self: &Arc<Self>) {
        let epoch = self.seek_epoch();
        let cs = self.chunk_size as u64;

        let head_end = self.ring.head_pin_bytes().min(self.total_len);
        let mut off = 0u64;
        while off < head_end {
            self.spawn_chunk_fetch(off, 0, epoch, true);
            off = off.saturating_add(cs);
        }

        let tail_len = self.ring.tail_pin_bytes().min(self.total_len);
        if tail_len > 0 {
            let tail_start = self.align_chunk_start(self.total_len.saturating_sub(tail_len));
            let mut toff = tail_start;
            while toff < self.total_len {
                if toff >= head_end {
                    self.spawn_chunk_fetch(toff, toff, epoch, true);
                }
                toff = toff.saturating_add(cs);
            }
        }
    }

    fn schedule_lookahead(self: &Arc<Self>, playhead: u64, epoch: u64) {
        let cs = self.chunk_size as u64;
        let base = self.align_chunk_start(playhead);
        for i in 0..self.prefetch_workers {
            let off = base.saturating_add((i as u64).saturating_mul(cs));
            if off >= self.total_len {
                break;
            }
            self.spawn_chunk_fetch(off, playhead, epoch, false);
        }
    }

    fn spawn_chunk_fetch(
        self: &Arc<Self>,
        chunk_start: u64,
        playhead: u64,
        epoch: u64,
        is_pin: bool,
    ) {
        if chunk_start >= self.total_len || self.cancel.is_cancelled() {
            return;
        }
        if self.ring.contains_offset(chunk_start) || self.is_in_cooldown(chunk_start) {
            return;
        }
        {
            let Ok(mut set) = self.inflight.lock() else {
                return;
            };
            if !set.insert(chunk_start) {
                return;
            }
        }

        let this = Arc::clone(self);
        tokio::spawn(async move {
            struct InflightGuard {
                inflight: Arc<Mutex<HashSet<u64>>>,
                chunk_notify: Arc<Notify>,
                chunk_start: u64,
            }
            impl Drop for InflightGuard {
                fn drop(&mut self) {
                    if let Ok(mut set) = self.inflight.lock() {
                        set.remove(&self.chunk_start);
                    }
                    self.chunk_notify.notify_waiters();
                }
            }
            let _inflight_guard = InflightGuard {
                inflight: Arc::clone(&this.inflight),
                chunk_notify: Arc::clone(&this.chunk_notify),
                chunk_start,
            };

            let mut epoch_rx = this.seek_epoch_tx.subscribe();
            let permit = tokio::select! {
                _ = this.cancel.cancelled() => None,
                p = this.worker_sem.clone().acquire_owned() => p.ok(),
                changed = epoch_rx.changed(), if !is_pin => {
                    if changed.is_ok() && *epoch_rx.borrow() != epoch {
                        None
                    } else {
                        tokio::select! {
                            _ = this.cancel.cancelled() => None,
                            p = this.worker_sem.clone().acquire_owned() => p.ok(),
                        }
                    }
                }
            };

            let should_abort = permit.is_none()
                || this.cancel.is_cancelled()
                || (!is_pin && *this.seek_epoch_tx.borrow() != epoch);

            if !should_abort && !this.ring.contains_offset(chunk_start) {
                let cs = this.chunk_size as u64;
                let end = chunk_start.saturating_add(cs - 1).min(this.total_len - 1);
                let bytes_opt = if is_pin {
                    tokio::select! {
                        _ = this.cancel.cancelled() => None,
                        res = this.fetch_upstream_range(chunk_start, end) => Some(res),
                    }
                } else {
                    tokio::select! {
                        _ = this.cancel.cancelled() => None,
                        _ = wait_for_epoch_change(&mut epoch_rx, epoch) => None,
                        res = this.fetch_upstream_range(chunk_start, end) => Some(res),
                    }
                };
                match bytes_opt {
                    Some(Ok(bytes))
                        if !this.cancel.is_cancelled()
                            && (is_pin || *this.seek_epoch_tx.borrow() == epoch) =>
                    {
                        let _ = this.ring.insert(chunk_start, bytes, playhead);
                    }
                    Some(Err(_)) => {
                        this.mark_cooldown(chunk_start);
                    }
                    _ => {}
                }
            }
            drop(permit);
        });
    }

    async fn fetch_upstream_range(&self, start: u64, end: u64) -> EngineResult<Bytes> {
        let range_val = format!("bytes={start}-{end}");
        let mut resp = self
            .client
            .get(&self.url)
            .headers(self.headers.clone())
            .header(RANGE, &range_val)
            .send()
            .await
            .map_err(|e| EngineError::Resolution(format!("Range GET failed: {e}")))?;

        // Single short Retry-After backoff on 429 / 503.
        if matches!(resp.status(), StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE) {
            let wait_secs = resp
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(1)
                .min(MAX_RETRY_AFTER_SECS);
            drop(resp);
            tokio::select! {
                _ = self.cancel.cancelled() => {
                    return Err(EngineError::Resolution("Proxy session cancelled".to_string()));
                }
                _ = tokio::time::sleep(Duration::from_secs(wait_secs)) => {}
            }
            resp = self
                .client
                .get(&self.url)
                .headers(self.headers.clone())
                .header(RANGE, &range_val)
                .send()
                .await
                .map_err(|e| EngineError::Resolution(format!("Range GET retry failed: {e}")))?;
        }

        // Strictly require 206 Partial Content matching the requested start byte to prevent
        // silent byte corruption when a CDN ignores Range and replies 200 OK.
        if resp.status() != StatusCode::PARTIAL_CONTENT {
            return Err(EngineError::Resolution(format!(
                "Upstream Range returned HTTP {} (expected 206)",
                resp.status()
            )));
        }
        let cr_header = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| EngineError::Resolution("Upstream 206 missing Content-Range".into()))?;
        let Some((cr_start, cr_end, cr_total)) = parse_content_range_bounds(cr_header) else {
            return Err(EngineError::Resolution(format!(
                "Malformed Content-Range header: {cr_header}"
            )));
        };
        if cr_start != start {
            return Err(EngineError::Resolution(format!(
                "Content-Range start mismatch: requested {start}, got {cr_start}"
            )));
        }
        if let Some(total) = cr_total {
            if total != self.total_len {
                return Err(EngineError::Resolution(format!(
                    "Content-Range total mismatch: expected {}, got {total}",
                    self.total_len
                )));
            }
        }

        let expected = end.saturating_sub(start).saturating_add(1);
        let body_expected = cr_end
            .saturating_sub(cr_start)
            .saturating_add(1)
            .min(expected) as usize;
        let mut buf = BytesMut::with_capacity(body_expected.min(self.chunk_size));
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| EngineError::Resolution(format!("Range body read failed: {e}")))?
        {
            if self.cancel.is_cancelled() {
                return Err(EngineError::Resolution("Proxy session cancelled".to_string()));
            }
            buf.extend_from_slice(&chunk);
            if buf.len() >= body_expected {
                buf.truncate(body_expected);
                break;
            }
        }
        if body_expected > 0 && buf.len() < body_expected {
            return Err(EngineError::Resolution(format!(
                "Upstream 206 truncated: expected {body_expected} bytes, got {}",
                buf.len()
            )));
        }
        Ok(buf.freeze())
    }

    /// Reads up to `max_len` bytes starting at `offset`, using the ring buffer and lookahead pool.
    pub async fn read_slice(self: &Arc<Self>, offset: u64, max_len: usize) -> EngineResult<Bytes> {
        if offset >= self.total_len || max_len == 0 {
            return Ok(Bytes::new());
        }

        // Fast-path cache hit inside a pinned head/tail region: return directly without bumping
        // `seek_epoch` or cancelling the main playhead's lookahead prefetch (prevents two-reader
        // thrashing during MKV Cues / MP4 moov tail probes).
        if self.ring.is_pinned(offset, max_len) {
            if let Some(hit) = self.ring.read_at(offset, max_len) {
                self.last_active_unix
                    .store(now_unix_secs(), Ordering::Release);
                return Ok(hit);
            }
        }

        let epoch = self.record_seek_and_get_epoch(offset);

        // Fast-path cache hit: still top up lookahead asynchronously when playing.
        if let Some(hit) = self.ring.read_at(offset, max_len) {
            self.schedule_lookahead(offset, epoch);
            return Ok(hit);
        }

        self.schedule_lookahead(offset, epoch);

        let aligned = self.align_chunk_start(offset);
        let wait_deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        loop {
            if self.cancel.is_cancelled() {
                return Err(EngineError::Resolution("Proxy session cancelled".to_string()));
            }
            if let Some(hit) = self.ring.read_at(offset, max_len) {
                return Ok(hit);
            }
            let is_inflight = self
                .inflight
                .lock()
                .map(|s| s.contains(&aligned))
                .unwrap_or(false);
            if !is_inflight {
                break;
            }
            let notified = self.chunk_notify.notified();
            tokio::select! {
                _ = self.cancel.cancelled() => {
                    return Err(EngineError::Resolution("Proxy session cancelled".to_string()));
                }
                _ = tokio::time::sleep_until(wait_deadline) => break,
                _ = notified => {}
            }
        }

        if let Some(hit) = self.ring.read_at(offset, max_len) {
            return Ok(hit);
        }

        // Direct uncached fetch without inserting unaligned slices into the ring cache.
        let take = max_len.min(self.chunk_size) as u64;
        let end = offset.saturating_add(take - 1).min(self.total_len - 1);
        self.fetch_upstream_range(offset, end).await
    }
}

async fn wait_for_epoch_change(rx: &mut watch::Receiver<u64>, expected: u64) {
    loop {
        if *rx.borrow() != expected {
            return;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for RemoteHttpProxySession {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        is_loopback_url, mkv_pin_windows, parse_content_range_bounds, parse_content_range_total,
        redirect_allowed, sanitize_proxy_headers, should_use_range_proxy, GlobalBufferBudget,
        RangeRingBuffer, DEFAULT_MKV_PIN_BYTES, DEFAULT_MKV_TAIL_LARGE_BYTES,
        LARGE_MKV_TAIL_THRESHOLD_BYTES,
    };
    use bytes::Bytes;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, AtomicUsize};
    use std::sync::{Arc, Mutex};
    use tokio::sync::watch;
    use url::Url;

    #[test]
    fn enforces_budget_pins_head_and_releases_on_drop() {
        let budget = Arc::new(GlobalBufferBudget::new(1024 * 1024));
        {
            let ring = RangeRingBuffer::new(100 * 1024 * 1024, Arc::clone(&budget));
            let half_mb = Bytes::from(vec![1u8; 512 * 1024]);
            assert!(ring.insert(0, half_mb.clone(), 0)); // pinned head
            assert!(ring.insert(10 * 1024 * 1024, half_mb.clone(), 10 * 1024 * 1024));
            assert_eq!(budget.allocated(), 1024 * 1024);

            // Replacing pinned head with same size succeeds via delta-reserve.
            assert!(ring.insert(0, half_mb.clone(), 0));
            assert_eq!(budget.allocated(), 1024 * 1024);

            // Inserting a third 512 KiB chunk evicts the unpinned middle chunk, keeping head pinned.
            assert!(ring.insert(50 * 1024 * 1024, half_mb, 50 * 1024 * 1024));
            assert!(ring.read_at(0, 16).is_some(), "pinned MKV head must survive eviction");
            assert!(ring.read_at(10 * 1024 * 1024, 16).is_none(), "old unpinned chunk evicted");
            assert!(ring.read_at(50 * 1024 * 1024, 16).is_some());
            assert_eq!(budget.allocated(), 1024 * 1024);
        }
        assert_eq!(budget.allocated(), 0, "Drop must release all reserved budget");
    }

    #[test]
    fn bypasses_loopback_hls_and_non_http_from_range_proxy() {
        assert!(is_loopback_url("http://127.0.0.1:7000/play/abc"));
        assert!(is_loopback_url("http://localhost:7000/play/abc"));
        assert!(is_loopback_url("http://[::1]:7000/play/abc"));
        assert!(!is_loopback_url("https://cdn.example.com/movie.mkv"));

        assert!(!should_use_range_proxy(&Url::parse("http://127.0.0.1:7000/play/abc").unwrap()));
        assert!(!should_use_range_proxy(&Url::parse("http://localhost:7000/play/abc").unwrap()));
        assert!(!should_use_range_proxy(&Url::parse("https://cdn.example.com/master.m3u8").unwrap()));
        assert!(!should_use_range_proxy(&Url::parse("https://cdn.example.com/hls/seg1.ts").unwrap()));
        assert!(!should_use_range_proxy(&Url::parse("ftp://cdn.example.com/movie.mkv").unwrap()));
        assert!(should_use_range_proxy(&Url::parse("https://cdn.example.com/movie.mkv").unwrap()));
    }

    #[test]
    fn parses_content_range_bounds_and_scales_mkv_tail_pin() {
        assert_eq!(
            parse_content_range_bounds("bytes 100-199/96636764160"),
            Some((100, 199, Some(96_636_764_160)))
        );
        assert_eq!(parse_content_range_total("bytes 0-0/96636764160"), Some(96_636_764_160));
        assert_eq!(parse_content_range_total("bytes 0-10/*"), None);
        assert_eq!(parse_content_range_bounds("bytes 200-100/500"), None);
        assert_eq!(parse_content_range_total("invalid"), None);

        let (small_h, small_t) = mkv_pin_windows(1024 * 1024 * 1024);
        assert_eq!(small_h, DEFAULT_MKV_PIN_BYTES);
        assert_eq!(small_t, DEFAULT_MKV_PIN_BYTES);

        let (big_h, big_t) = mkv_pin_windows(LARGE_MKV_TAIL_THRESHOLD_BYTES);
        assert_eq!(big_h, DEFAULT_MKV_PIN_BYTES);
        assert_eq!(big_t, DEFAULT_MKV_TAIL_LARGE_BYTES);
    }

    #[test]
    fn blocks_ssrf_and_https_downgrade_redirects() {
        let pub_https = Url::parse("https://cdn.example.com/a.mkv").unwrap();
        let pub_https_2 = Url::parse("https://edge.example.com/a.mkv").unwrap();
        let pub_http = Url::parse("http://edge.example.com/a.mkv").unwrap();
        let loopback = Url::parse("https://127.0.0.1:7000/secret").unwrap();
        let metadata = Url::parse("https://169.254.169.254/latest/meta-data").unwrap();

        assert!(redirect_allowed(&pub_https, &pub_https_2));
        assert!(!redirect_allowed(&pub_https, &pub_http));
        assert!(!redirect_allowed(&pub_https, &loopback));
        assert!(!redirect_allowed(&pub_https, &metadata));
    }

    #[test]
    fn sanitizes_proxy_headers_and_rejects_crlf() {
        let mut raw = HashMap::new();
        raw.insert("Referer".to_string(), "https://cdn.example/".to_string());
        raw.insert("Host".to_string(), "evil.example".to_string());
        raw.insert("Range".to_string(), "bytes=0-1".to_string());
        let ok = sanitize_proxy_headers(Some(&raw)).expect("valid headers");
        assert!(ok.contains_key("referer"));
        assert!(!ok.contains_key("host"));
        assert!(!ok.contains_key("range"));

        let mut bad = HashMap::new();
        bad.insert("Referer".to_string(), "https://ok\r\nX-Evil: 1".to_string());
        assert!(sanitize_proxy_headers(Some(&bad)).is_err());
    }

    #[test]
    fn seek_epoch_bumps_only_on_out_of_window_seek() {
        let budget = Arc::new(GlobalBufferBudget::new(8 * 1024 * 1024));
        let client = super::build_range_http_client().expect("client");
        let (tx, _) = watch::channel(0u64);
        let session = super::RemoteHttpProxySession {
            client,
            url: "https://cdn.example.com/movie.mkv".to_string(),
            headers: super::ReqHeaderMap::new(),
            content_type: "video/x-matroska".to_string(),
            total_len: 90 * 1024 * 1024 * 1024,
            range_supported: true,
            chunk_size: 2 * 1024 * 1024,
            prefetch_workers: 8,
            ring: Arc::new(RangeRingBuffer::new(90 * 1024 * 1024 * 1024, budget)),
            inflight: Arc::new(Mutex::new(std::collections::HashSet::new())),
            failed_cooldown: Arc::new(Mutex::new(HashMap::new())),
            chunk_notify: Arc::new(tokio::sync::Notify::new()),
            worker_sem: Arc::new(tokio::sync::Semaphore::new(8)),
            last_cursor: AtomicU64::new(0),
            active_readers: AtomicUsize::new(0),
            last_active_unix: AtomicU64::new(super::now_unix_secs()),
            seek_epoch_tx: tx,
            cancel: tokio_util::sync::CancellationToken::new(),
        };

        assert_eq!(session.record_seek_and_get_epoch(2 * 1024 * 1024), 0);
        assert_eq!(session.record_seek_and_get_epoch(50 * 1024 * 1024 * 1024), 1);
    }

    #[test]
    fn content_range_case_insensitive_and_ssrf_guards_ipv4_mapped_ipv6() {
        assert_eq!(
            super::parse_content_range_bounds("Bytes 0-1023/2048"),
            Some((0, 1023, Some(2048)))
        );
        let mapped_loopback = url::Url::parse("https://[::ffff:127.0.0.1]:7000/play/x").unwrap();
        let mapped_meta = url::Url::parse("https://[::ffff:169.254.169.254]/latest").unwrap();
        let dot_localhost = url::Url::parse("http://localhost.:7000/play/x").unwrap();
        let cgnat = url::Url::parse("http://100.64.0.1/stream").unwrap();
        assert!(super::is_loopback_host(&mapped_loopback));
        assert!(super::is_loopback_host(&dot_localhost));
        assert!(super::is_private_or_link_local_host(&mapped_meta));
        assert!(super::is_private_or_link_local_host(&cgnat));

        // Pin budget clamped to <= cap / 2 on small budgets.
        let small_budget = Arc::new(GlobalBufferBudget::new(2 * 1024 * 1024));
        let ring = RangeRingBuffer::new(20 * 1024 * 1024 * 1024, small_budget);
        assert!(ring.head_pin_bytes() + ring.tail_pin_bytes() <= 1024 * 1024);
    }
}
