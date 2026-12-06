//! Fast local caches: 4h resolved stream link reuse and SQLite FTS5 instant search index.

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};

/// Default TTL (`4 hours`) for reusing the last resolved HTTP/Debrid stream URL.
pub const STREAM_LINK_CACHE_TTL_MS: i64 = 4 * 60 * 60 * 1000;

/// Stored stream link record returned to the player / Continue Watching launcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedStreamLink {
    pub profile_id: i32,
    pub cache_key: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub resolution: Option<String>,
    pub updated_at_epoch_ms: i64,
}

/// Input payload for caching a working stream URL.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UpsertCachedStreamLink {
    pub cache_key: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub resolution: Option<String>,
}

/// Repository for `stream_link_cache` with TTL validation and invalidation.
#[derive(Debug, Clone)]
pub struct StreamLinkCacheRepository {
    db: StorageDatabase,
}

impl StreamLinkCacheRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Returns a cached stream URL if present and younger than `max_age_ms`.
    pub async fn get_valid(
        &self,
        profile_index: i32,
        cache_key: &str,
        max_age_ms: i64,
        now_ms: Option<i64>,
    ) -> StorageResult<Option<CachedStreamLink>> {
        let key = cache_key.trim().to_string();
        if key.is_empty() {
            return Ok(None);
        }
        let current_ms = now_ms.unwrap_or_else(now_epoch_ms);
        self.db
            .with_conn(move |conn| {
                let row: Option<(String, String, Option<String>, i64)> = conn
                    .query_row(
                        "
                        SELECT url, headers_json, resolution, updated_at_epoch_ms
                        FROM stream_link_cache
                        WHERE profile_id = ?1 AND cache_key = ?2
                        ",
                        params![profile_index, key],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;

                let Some((url, headers_json, resolution, updated_at_epoch_ms)) = row else {
                    return Ok(None);
                };

                if current_ms.saturating_sub(updated_at_epoch_ms) > max_age_ms.max(0) {
                    let _ = conn.execute(
                        "DELETE FROM stream_link_cache WHERE profile_id = ?1 AND cache_key = ?2",
                        params![profile_index, key],
                    );
                    return Ok(None);
                }

                let headers: BTreeMap<String, String> =
                    serde_json::from_str(&headers_json).unwrap_or_default();
                Ok(Some(CachedStreamLink {
                    profile_id: profile_index,
                    cache_key: key,
                    url,
                    headers,
                    resolution,
                    updated_at_epoch_ms,
                }))
            })
            .await
    }

    /// Saves or refreshes a working HTTP/HTTPS stream URL for `cache_key`.
    pub async fn upsert(
        &self,
        profile_index: i32,
        input: UpsertCachedStreamLink,
        now_ms: Option<i64>,
    ) -> StorageResult<CachedStreamLink> {
        let key = input.cache_key.trim().to_string();
        let url = input.url.trim().to_string();
        if key.is_empty() || url.is_empty() {
            return Err(StorageError::InvalidInput(
                "cache_key and url must not be empty".to_string(),
            ));
        }
        let headers_json = serde_json::to_string(&input.headers)?;
        let resolution = input
            .resolution
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let ts = now_ms.unwrap_or_else(now_epoch_ms);

        let record = CachedStreamLink {
            profile_id: profile_index,
            cache_key: key.clone(),
            url: url.clone(),
            headers: input.headers,
            resolution: resolution.clone(),
            updated_at_epoch_ms: ts,
        };

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO stream_link_cache (
                        profile_id, cache_key, url, headers_json, resolution, updated_at_epoch_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT(profile_id, cache_key) DO UPDATE SET
                        url = excluded.url,
                        headers_json = excluded.headers_json,
                        resolution = excluded.resolution,
                        updated_at_epoch_ms = excluded.updated_at_epoch_ms
                    ",
                    params![profile_index, key, url, headers_json, resolution, ts],
                )?;
                Ok(())
            })
            .await?;

        Ok(record)
    }

    /// Invalidates a cached stream link (for example after an expired CDN URL fails to load).
    pub async fn invalidate(&self, profile_index: i32, cache_key: &str) -> StorageResult<bool> {
        let key = cache_key.trim().to_string();
        if key.is_empty() {
            return Ok(false);
        }
        self.db
            .with_conn(move |conn| {
                let deleted = conn.execute(
                    "DELETE FROM stream_link_cache WHERE profile_id = ?1 AND cache_key = ?2",
                    params![profile_index, key],
                )?;
                Ok(deleted > 0)
            })
            .await
    }
}

/// Entry indexed in `local_search_fts` for instant Command Palette matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSearchEntry {
    pub media_type: String,
    pub content_id: String,
    pub name: String,
    pub poster: Option<String>,
    pub release_info: Option<String>,
    pub source_kind: String,
}

fn build_fts_prefix_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split(|c: char| !c.is_alphanumeric())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("\"{s}\"*"))
        .collect();
    if tokens.is_empty() {
        return None;
    }
    Some(tokens.join(" "))
}

/// Repository for instant SQLite FTS5 local catalog, library, and history search.
#[derive(Debug, Clone)]
pub struct LocalSearchRepository {
    db: StorageDatabase,
}

impl LocalSearchRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Replaces or inserts entries into `local_search_fts` inside a single transaction.
    pub async fn upsert_batch(
        &self,
        profile_index: i32,
        entries: Vec<LocalSearchEntry>,
    ) -> StorageResult<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                for entry in entries {
                    let item_key = format!(
                        "{}:{}:{}",
                        profile_index,
                        entry.media_type.trim().to_ascii_lowercase(),
                        entry.content_id.trim()
                    );
                    let name = entry.name.trim();
                    if entry.content_id.trim().is_empty() || name.is_empty() {
                        continue;
                    }
                    tx.execute(
                        "DELETE FROM local_search_fts WHERE item_key = ?1",
                        params![item_key],
                    )?;
                    tx.execute(
                        "
                        INSERT INTO local_search_fts (
                            item_key, profile_id, media_type, content_id, name, poster, release_info, source_kind
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                        ",
                        params![
                            item_key,
                            profile_index,
                            entry.media_type.trim(),
                            entry.content_id.trim(),
                            name,
                            entry.poster,
                            entry.release_info,
                            entry.source_kind,
                        ],
                    )?;
                }
                tx.execute(
                    "
                    DELETE FROM local_search_fts
                    WHERE profile_id = ?1
                      AND rowid NOT IN (
                        SELECT rowid FROM local_search_fts
                        WHERE profile_id = ?1
                        ORDER BY rowid DESC
                        LIMIT 1500
                      )
                    ",
                    params![profile_index],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await
    }

    /// Queries `local_search_fts` using safe prefix tokens, returning up to `limit` hits.
    pub async fn search_prefix(
        &self,
        profile_index: i32,
        query: &str,
        limit: usize,
    ) -> StorageResult<Vec<LocalSearchEntry>> {
        let Some(fts_query) = build_fts_prefix_query(query) else {
            return Ok(Vec::new());
        };
        let cap = limit.clamp(1, 25) as i64;
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT media_type, content_id, name, poster, release_info, source_kind
                    FROM local_search_fts
                    WHERE local_search_fts MATCH ?1 AND (profile_id = ?2 OR profile_id = 0)
                    ORDER BY rank
                    LIMIT ?3
                    ",
                )?;
                let rows = stmt
                    .query_map(params![fts_query, profile_index, cap], |row| {
                        Ok(LocalSearchEntry {
                            media_type: row.get(0)?,
                            content_id: row.get(1)?,
                            name: row.get(2)?,
                            poster: row.get(3)?,
                            release_info: row.get(4)?,
                            source_kind: row.get(5)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await
    }
}
