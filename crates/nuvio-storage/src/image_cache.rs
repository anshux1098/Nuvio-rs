//! Disk-backed LRU image cache metadata index with byte-budget eviction.

use std::path::{Component, Path, PathBuf};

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
        let allowed_dir = Path::new(&input.file_path).parent().map(Path::to_path_buf);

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

                evict_lru_locked(
                    conn,
                    max_budget_bytes.max(0),
                    Some(input.url.as_str()),
                    allowed_dir.as_deref(),
                )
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
            .with_conn(move |conn| evict_lru_locked(conn, max_budget_bytes.max(0), None, None))
            .await
    }
}

fn is_safe_evict_path(path: &Path, allowed_dir: Option<&Path>) -> bool {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return false;
    }
    let Some(dir) = allowed_dir else {
        return true;
    };
    if let (Ok(canon_dir), Ok(canon_path)) = (std::fs::canonicalize(dir), std::fs::canonicalize(path))
    {
        return canon_path.starts_with(&canon_dir);
    }
    path.starts_with(dir)
}

fn evict_lru_locked(
    conn: &mut rusqlite::Connection,
    max_budget_bytes: i64,
    keep_url: Option<&str>,
    allowed_dir: Option<&Path>,
) -> StorageResult<Vec<String>> {
    const EVICT_BATCH_SIZE: i64 = 64;

    let mut total: i64 = conn.query_row(
        "SELECT COALESCE(SUM(size_bytes), 0) FROM image_cache",
        [],
        |row| row.get(0),
    )?;
    if total <= max_budget_bytes {
        return Ok(Vec::new());
    }

    let mut evicted_urls = Vec::new();
    let mut paths_to_delete: Vec<PathBuf> = Vec::new();
    let tx = conn.transaction()?;

    loop {
        if total <= max_budget_bytes {
            break;
        }
        let batch: Vec<(String, String, i64)> = if let Some(keep) = keep_url {
            let mut stmt = tx.prepare(
                "
                SELECT url, file_path, size_bytes
                FROM image_cache
                WHERE url != ?1
                ORDER BY last_accessed_epoch_ms ASC, url ASC
                LIMIT ?2
                ",
            )?;
            let rows = stmt
                .query_map(params![keep, EVICT_BATCH_SIZE], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        } else {
            let mut stmt = tx.prepare(
                "
                SELECT url, file_path, size_bytes
                FROM image_cache
                ORDER BY last_accessed_epoch_ms ASC, url ASC
                LIMIT ?1
                ",
            )?;
            let rows = stmt
                .query_map([EVICT_BATCH_SIZE], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        if batch.is_empty() {
            break;
        }

        for (url, file_path, size_bytes) in batch {
            if total <= max_budget_bytes {
                break;
            }
            tx.execute("DELETE FROM image_cache WHERE url = ?1", [&url])?;
            total -= size_bytes;
            evicted_urls.push(url);
            paths_to_delete.push(PathBuf::from(file_path));
        }
    }

    tx.commit()?;

    for path in paths_to_delete {
        if !is_safe_evict_path(&path, allowed_dir) {
            tracing::warn!(
                path = %path.display(),
                "Skipped deleting evicted image cache file outside cache directory"
            );
            continue;
        }
        if path.exists() {
            if let Err(err) = std::fs::remove_file(&path) {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "Failed to remove evicted image cache file"
                );
            }
        }
    }

    Ok(evicted_urls)
}
