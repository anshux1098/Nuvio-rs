//! Two-tier SWR stream cache (`DashMap` RAM + optional persistent store) with singleflight coalescing.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use dashmap::mapref::entry::Entry;
use dashmap::{DashMap, DashSet};
use tokio::sync::watch;

use crate::aggregator::AddonStreamGroup;

pub const STREAM_FRESH_TTL_SECS: u64 = 10 * 60;
pub const STREAM_SWR_GRACE_SECS: u64 = 60 * 60;
pub const NEGATIVE_STREAM_TTL_SECS: u64 = 2 * 60;
const MAX_RAM_STREAM_ENTRIES: usize = 512;

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Clone)]
struct RamCacheEntry {
    groups: Arc<Vec<AddonStreamGroup>>,
    expires_at: u64,
    last_access: Arc<AtomicU32>,
}

impl RamCacheEntry {
    fn new(groups: Arc<Vec<AddonStreamGroup>>, expires_at: u64) -> Self {
        Self {
            groups,
            expires_at,
            last_access: Arc::new(AtomicU32::new(now_unix_secs() as u32)),
        }
    }

    fn touch(&self) {
        self.last_access
            .store(now_unix_secs() as u32, Ordering::Relaxed);
    }
}

/// Result of querying the two-tier stream cache.
#[derive(Debug, Clone)]
pub enum StreamCacheLookup {
    Fresh(Arc<Vec<AddonStreamGroup>>),
    Stale(Arc<Vec<AddonStreamGroup>>),
    Miss,
}

/// Snapshot of in-memory stream cache statistics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCacheStats {
    pub ram_entries: usize,
    pub hits: u64,
    pub misses: u64,
}

/// Optional persistent backing store (e.g. SQLite WAL in `nuvio-storage`).
#[async_trait]
pub trait PersistentStreamCache: Send + Sync {
    async fn get(&self, key: &str) -> Option<(Vec<AddonStreamGroup>, u64)>;
    async fn put(&self, key: &str, groups: &[AddonStreamGroup], expires_at: u64);
}

pub type InflightStreamResult = Result<Arc<Vec<AddonStreamGroup>>, String>;

/// RAII guard that notifies coalesced waiters and clears the singleflight slot even on cancel/panic.
#[derive(Debug)]
pub struct SingleflightGuard {
    map: Arc<DashMap<String, watch::Receiver<Option<InflightStreamResult>>>>,
    key: String,
    tx: Option<watch::Sender<Option<InflightStreamResult>>>,
}

impl SingleflightGuard {
    pub fn finish(mut self, result: InflightStreamResult) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(result));
        }
        self.map.remove(&self.key);
    }
}

impl Drop for SingleflightGuard {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Some(Err("stream lookup cancelled".to_string())));
        }
        self.map.remove(&self.key);
    }
}

/// Bounded two-tier SWR stream cache with singleflight request coalescing.
#[derive(Default)]
pub struct StreamCache {
    ram: DashMap<String, RamCacheEntry>,
    inflight: Arc<DashMap<String, watch::Receiver<Option<InflightStreamResult>>>>,
    prewarm_inflight: Arc<DashSet<String>>,
    persistent: Option<Arc<dyn PersistentStreamCache>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl std::fmt::Debug for StreamCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamCache")
            .field("ram_entries", &self.ram.len())
            .field("has_persistent", &self.persistent.is_some())
            .finish()
    }
}

impl StreamCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_persistent(persistent: Arc<dyn PersistentStreamCache>) -> Self {
        Self {
            persistent: Some(persistent),
            ..Self::default()
        }
    }

    pub fn stats(&self) -> StreamCacheStats {
        StreamCacheStats {
            ram_entries: self.ram.len(),
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    pub fn clear_ram(&self) {
        self.ram.clear();
    }

    pub async fn lookup(&self, key: &str) -> StreamCacheLookup {
        let now = now_unix_secs();
        if let Some(entry) = self.ram.get(key) {
            if entry.expires_at > now {
                entry.touch();
                self.hits.fetch_add(1, Ordering::Relaxed);
                return StreamCacheLookup::Fresh(Arc::clone(&entry.groups));
            }
            if entry.expires_at.saturating_add(STREAM_SWR_GRACE_SECS) > now {
                entry.touch();
                self.hits.fetch_add(1, Ordering::Relaxed);
                return StreamCacheLookup::Stale(Arc::clone(&entry.groups));
            }
        }

        if let Some(ref db) = self.persistent {
            if let Some((groups, expires_at)) = db.get(key).await {
                let arc = Arc::new(groups);
                if expires_at > now {
                    self.insert_ram(key, Arc::clone(&arc), expires_at);
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    return StreamCacheLookup::Fresh(arc);
                }
                if expires_at.saturating_add(STREAM_SWR_GRACE_SECS) > now {
                    self.insert_ram(key, Arc::clone(&arc), expires_at);
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    return StreamCacheLookup::Stale(arc);
                }
            }
        }

        self.misses.fetch_add(1, Ordering::Relaxed);
        StreamCacheLookup::Miss
    }

    pub async fn store(&self, key: &str, groups: Vec<AddonStreamGroup>) -> Arc<Vec<AddonStreamGroup>> {
        let ttl = if groups.is_empty() {
            NEGATIVE_STREAM_TTL_SECS
        } else {
            STREAM_FRESH_TTL_SECS
        };
        let expires_at = now_unix_secs().saturating_add(ttl);
        let arc = Arc::new(groups);
        self.insert_ram(key, Arc::clone(&arc), expires_at);
        if let Some(ref db) = self.persistent {
            db.put(key, &arc, expires_at).await;
        }
        arc
    }

    pub fn acquire_singleflight(
        &self,
        key: &str,
    ) -> Result<SingleflightGuard, watch::Receiver<Option<InflightStreamResult>>> {
        match self.inflight.entry(key.to_string()) {
            Entry::Occupied(occ) => Err(occ.get().clone()),
            Entry::Vacant(vac) => {
                let (tx, rx) = watch::channel(None);
                vac.insert(rx);
                Ok(SingleflightGuard {
                    map: Arc::clone(&self.inflight),
                    key: key.to_string(),
                    tx: Some(tx),
                })
            }
        }
    }

    pub fn try_begin_prewarm(&self, key: &str) -> bool {
        self.prewarm_inflight.insert(key.to_string())
    }

    pub fn end_prewarm(&self, key: &str) {
        self.prewarm_inflight.remove(key);
    }

    fn insert_ram(&self, key: &str, groups: Arc<Vec<AddonStreamGroup>>, expires_at: u64) {
        if self.ram.len() >= MAX_RAM_STREAM_ENTRIES {
            let mut entries: Vec<(String, u32)> = self
                .ram
                .iter()
                .map(|kv| (kv.key().clone(), kv.value().last_access.load(Ordering::Relaxed)))
                .collect();
            entries.sort_by_key(|(_, ts)| *ts);
            let remove_count = (MAX_RAM_STREAM_ENTRIES / 4).max(1);
            for (old_key, _) in entries.into_iter().take(remove_count) {
                self.ram.remove(&old_key);
            }
        }
        self.ram
            .insert(key.to_string(), RamCacheEntry::new(groups, expires_at));
    }
}

/// Computes the next episode's Stremio video ID (`tt1234:1:3` -> `tt1234:1:4`, `kitsu:12:3` -> `kitsu:12:4`).
pub fn next_episode_video_id(video_id: &str) -> Option<String> {
    let trimmed = video_id.trim();
    let (prefix, last) = trimmed.rsplit_once(':')?;
    let ep: u32 = last.parse().ok()?;
    if ep == 0 || prefix.is_empty() {
        return None;
    }
    Some(format!("{prefix}:{}", ep.checked_add(1)?))
}

#[cfg(test)]
mod tests {
    use super::{next_episode_video_id, StreamCache, StreamCacheLookup};

    #[tokio::test]
    async fn ram_cache_hit_and_singleflight_coalescing() {
        let cache = StreamCache::new();
        assert!(matches!(cache.lookup("k1").await, StreamCacheLookup::Miss));

        let g1 = cache.acquire_singleflight("k1").expect("leader acquires");
        let rx = cache.acquire_singleflight("k1").expect_err("follower waits");

        let stored = cache.store("k1", Vec::new()).await;
        g1.finish(Ok(stored.clone()));

        let res = rx.borrow().clone().expect("result sent").expect("ok");
        assert!(res.is_empty());
        assert!(matches!(cache.lookup("k1").await, StreamCacheLookup::Fresh(_)));
    }

    #[test]
    fn computes_next_episode_id() {
        assert_eq!(
            next_episode_video_id("tt0903747:1:3").as_deref(),
            Some("tt0903747:1:4")
        );
        assert_eq!(
            next_episode_video_id("kitsu:12345:9").as_deref(),
            Some("kitsu:12345:10")
        );
        assert_eq!(next_episode_video_id("tt1375666"), None);
    }
}
