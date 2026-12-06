//! Disk-backed LRU image cache metadata index with byte-budget eviction.

use std::path::Path;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::StorageResult;

/// Metadata for a cached artwork asset on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedImageEntry {
    pub url: String,
    pub file_path: String,
    pub size_bytes: i64,
    pub last_accessed_epoch_ms: i64,
}

/// Input payload for recording or refreshing a cached image entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageCacheEntryInput {
    pub url: String,
    pub file_path: String,
    pub size_bytes: i64,
    pub last_accessed_epoch_ms: Option<i64>,
}

/// Async repository managing the SQLite LRU index for cached image files.
#[derive(Debug, Clone)]
pub struct ImageCacheRepository {
    db: StorageDatabase,
}

impl ImageCacheRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Inserts or updates a cache entry and evicts oldest entries until total size
    /// is within `max_budget_bytes`. Returns the evicted URLs.
    pub async fn record_access(
        &self,
        input: ImageCacheEntryInput,
        max_budget_bytes: i64,
    ) -> StorageResult<Vec<String>> {
        let accessed_at = input.last_accessed_epoch_ms.unwrap_or_else(now_epoch_ms);
        let size_bytes = input.size_bytes.max(0);

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO image_cache (url, file_path, size_bytes, last_accessed_epoch_ms)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(url) DO UPDATE SET
                        file_path = excluded.file_path,
                        size_bytes = excluded.size_bytes,
                        last_accessed_epoch_ms = excluded.last_accessed_epoch_ms
                    ",
                    params![input.url, input.file_path, size_bytes, accessed_at],
                )?;

                evict_lru_locked(conn, max_budget_bytes.max(0), Some(input.url.as_str()))
            })
            .await
    }

    pub async fn touch(&self, url: &str, accessed_epoch_ms: Option<i64>) -> StorageResult<bool> {
        let url_owned = url.to_string();
        let ts = accessed_epoch_ms.unwrap_or_else(now_epoch_ms);
        self.db
            .with_conn(move |conn| {
                let updated = conn.execute(
                    "UPDATE image_cache SET last_accessed_epoch_ms = ?1 WHERE url = ?2",
                    params![ts, url_owned],
                )?;
                Ok(updated > 0)
            })
            .await
    }

    pub async fn get_entry(&self, url: &str) -> StorageResult<Option<CachedImageEntry>> {
        let url_owned = url.to_string();
        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT url, file_path, size_bytes, last_accessed_epoch_ms
                    FROM image_cache
                    WHERE url = ?1
                    ",
                    [url_owned],
                    |row| {
                        Ok(CachedImageEntry {
                            url: row.get(0)?,
                            file_path: row.get(1)?,
                            size_bytes: row.get(2)?,
                            last_accessed_epoch_ms: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    pub async fn total_bytes(&self) -> StorageResult<i64> {
        self.db
            .with_conn(|conn| {
                let total: i64 = conn.query_row(
                    "SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache",
                    [],
                    |row| row.get(0),
                )?;
                Ok(total)
            })
            .await
    }

    pub async fn evict_to_budget(&self, max_budget_bytes: i64) -> StorageResult<Vec<String>> {
        self.db
            .with_conn(move |conn| evict_lru_locked(conn, max_budget_bytes.max(0), None))
            .await
    }
}

fn evict_lru_locked(
    conn: &mut rusqlite::Connection,
    max_budget_bytes: i64,
    keep_url: Option<&str>,
) -> StorageResult<Vec<String>> {
    let mut total: i64 = conn.query_row(
        "SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache",
        [],
        |row| row.get(0),
    )?;
    if total <= max_budget_bytes {
        return Ok(Vec::new());
    }

    let mut stmt = conn.prepare(
        "
        SELECT url, file_path, size_bytes
        FROM image_cache
        ORDER BY last_accessed_epoch_ms ASC, url ASC
        ",
    )?;
    let candidates: Vec<(String, String, i64)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);

    let mut evicted_urls = Vec::new();
    let mut paths_to_delete = Vec::new();
    let tx = conn.transaction()?;

    for (url, file_path, size_bytes) in candidates {
        if total <= max_budget_bytes {
            break;
        }
        if keep_url == Some(url.as_str()) {
            continue;
        }
        tx.execute("DELETE FROM image_cache WHERE url = ?1", [&url])?;
        total -= size_bytes;
        evicted_urls.push(url);
        paths_to_delete.push(file_path);
    }

    tx.commit()?;

    for file_path in paths_to_delete {
        let path = Path::new(&file_path);
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }

    Ok(evicted_urls)
}
