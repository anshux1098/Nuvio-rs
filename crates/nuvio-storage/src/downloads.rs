//! Persistent storage repository for offline media downloads.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};

/// Valid lifecycle states for an offline download entry.
pub const DOWNLOAD_STATUS_QUEUED: &str = "queued";
pub const DOWNLOAD_STATUS_DOWNLOADING: &str = "downloading";
pub const DOWNLOAD_STATUS_PAUSED: &str = "paused";
pub const DOWNLOAD_STATUS_COMPLETED: &str = "completed";
pub const DOWNLOAD_STATUS_FAILED: &str = "failed";

/// Persisted offline download record stored in `offline_downloads`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineDownloadRecord {
    pub id: String,
    pub profile_id: i32,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub episode_title: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub file_path: String,
    pub file_name: String,
    pub source_kind: String,
    pub source_url: Option<String>,
    pub info_hash: Option<String>,
    pub file_idx: Option<i32>,
    pub file_must_include: Option<String>,
    pub sources_json: String,
    pub headers_json: String,
    pub status: String,
    pub bytes_downloaded: i64,
    pub total_bytes: Option<i64>,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Input payload to enqueue a new offline download row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateOfflineDownloadInput {
    pub id: String,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub episode_title: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub file_path: String,
    pub file_name: String,
    pub source_kind: String,
    pub source_url: Option<String>,
    pub info_hash: Option<String>,
    pub file_idx: Option<i32>,
    pub file_must_include: Option<String>,
    pub sources_json: String,
    pub headers_json: String,
    pub total_bytes: Option<i64>,
}

/// SQLite repository for managing per-profile offline downloads.
#[derive(Clone, Debug)]
pub struct DownloadsRepository {
    db: StorageDatabase,
}

impl DownloadsRepository {
    /// Creates a repository backed by `db`.
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Inserts a new queued download record and returns the stored row.
    pub async fn insert(
        &self,
        profile_id: i32,
        input: CreateOfflineDownloadInput,
    ) -> StorageResult<OfflineDownloadRecord> {
        if input.id.trim().is_empty()
            || input.content_id.trim().is_empty()
            || input.video_id.trim().is_empty()
            || input.title.trim().is_empty()
            || input.file_path.trim().is_empty()
        {
            return Err(StorageError::InvalidInput(
                "download id, content_id, video_id, title, and file_path are required".to_string(),
            ));
        }

        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO offline_downloads (
                        id, profile_id, content_id, content_type, video_id, title,
                        episode_title, season_number, episode_number, poster, backdrop,
                        file_path, file_name, source_kind, source_url, info_hash, file_idx,
                        file_must_include, sources_json, headers_json, status,
                        bytes_downloaded, total_bytes, error, created_at_ms, updated_at_ms
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6,
                        ?7, ?8, ?9, ?10, ?11,
                        ?12, ?13, ?14, ?15, ?16, ?17,
                        ?18, ?19, ?20, ?21,
                        0, ?22, NULL, ?23, ?23
                    )
                    ",
                    params![
                        input.id,
                        profile_id,
                        input.content_id,
                        input.content_type,
                        input.video_id,
                        input.title,
                        input.episode_title,
                        input.season_number,
                        input.episode_number,
                        input.poster,
                        input.backdrop,
                        input.file_path,
                        input.file_name,
                        input.source_kind,
                        input.source_url,
                        input.info_hash,
                        input.file_idx,
                        input.file_must_include,
                        input.sources_json,
                        input.headers_json,
                        DOWNLOAD_STATUS_QUEUED,
                        input.total_bytes,
                        now,
                    ],
                )?;
                query_by_id(conn, &input.id)?
                    .ok_or_else(|| StorageError::NotFound(format!("download {}", input.id)))
            })
            .await
    }

    /// Fetches a download record by primary ID.
    pub async fn get(&self, id: impl Into<String>) -> StorageResult<Option<OfflineDownloadRecord>> {
        let id = id.into();
        self.db.with_conn(move |conn| query_by_id(conn, &id)).await
    }

    /// Lists all download records for `profile_id`, newest first.
    pub async fn list(&self, profile_id: i32) -> StorageResult<Vec<OfflineDownloadRecord>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT
                        id, profile_id, content_id, content_type, video_id, title,
                        episode_title, season_number, episode_number, poster, backdrop,
                        file_path, file_name, source_kind, source_url, info_hash, file_idx,
                        file_must_include, sources_json, headers_json, status,
                        bytes_downloaded, total_bytes, error, created_at_ms, updated_at_ms
                    FROM offline_downloads
                    WHERE profile_id = ?1
                    ORDER BY created_at_ms DESC, rowid DESC
                    ",
                )?;
                let rows = stmt
                    .query_map([profile_id], map_row)?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await
    }

    /// Resets any rows stuck in `queued` or `downloading` back to `paused` on startup.
    pub async fn mark_interrupted_as_paused(&self) -> StorageResult<usize> {
        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                let updated = conn.execute(
                    "
                    UPDATE offline_downloads
                    SET status = ?1, updated_at_ms = ?2
                    WHERE status IN (?3, ?4)
                    ",
                    params![
                        DOWNLOAD_STATUS_PAUSED,
                        now,
                        DOWNLOAD_STATUS_QUEUED,
                        DOWNLOAD_STATUS_DOWNLOADING,
                    ],
                )?;
                Ok(updated)
            })
            .await
    }

    /// Updates byte progress (and optionally resolved total size) while keeping current status.
    pub async fn update_progress(
        &self,
        id: impl Into<String>,
        bytes_downloaded: i64,
        total_bytes: Option<i64>,
    ) -> StorageResult<Option<OfflineDownloadRecord>> {
        let id = id.into();
        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    UPDATE offline_downloads
                    SET bytes_downloaded = ?2,
                        total_bytes = COALESCE(?3, total_bytes),
                        updated_at_ms = ?4
                    WHERE id = ?1
                    ",
                    params![id, bytes_downloaded.max(0), total_bytes, now],
                )?;
                query_by_id(conn, &id)
            })
            .await
    }

    /// Updates lifecycle status, transferred byte counters, and optional error/file details.
    #[allow(clippy::too_many_arguments)]
    pub async fn update_state(
        &self,
        id: impl Into<String>,
        status: &str,
        bytes_downloaded: Option<i64>,
        total_bytes: Option<i64>,
        file_path: Option<String>,
        file_name: Option<String>,
        error: Option<String>,
    ) -> StorageResult<Option<OfflineDownloadRecord>> {
        let id = id.into();
        let status = status.to_string();
        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    UPDATE offline_downloads
                    SET status = ?2,
                        bytes_downloaded = COALESCE(?3, bytes_downloaded),
                        total_bytes = COALESCE(?4, total_bytes),
                        file_path = COALESCE(?5, file_path),
                        file_name = COALESCE(?6, file_name),
                        error = ?7,
                        updated_at_ms = ?8
                    WHERE id = ?1
                    ",
                    params![
                        id,
                        status,
                        bytes_downloaded,
                        total_bytes,
                        file_path,
                        file_name,
                        error,
                        now
                    ],
                )?;
                query_by_id(conn, &id)
            })
            .await
    }

    /// Deletes a download row and returns the removed record if it existed.
    pub async fn delete(
        &self,
        id: impl Into<String>,
    ) -> StorageResult<Option<OfflineDownloadRecord>> {
        let id = id.into();
        self.db
            .with_conn(move |conn| {
                let existing = query_by_id(conn, &id)?;
                if existing.is_some() {
                    conn.execute("DELETE FROM offline_downloads WHERE id = ?1", [&id])?;
                }
                Ok(existing)
            })
            .await
    }
}

fn query_by_id(
    conn: &rusqlite::Connection,
    id: &str,
) -> StorageResult<Option<OfflineDownloadRecord>> {
    conn.query_row(
        "
        SELECT
            id, profile_id, content_id, content_type, video_id, title,
            episode_title, season_number, episode_number, poster, backdrop,
            file_path, file_name, source_kind, source_url, info_hash, file_idx,
            file_must_include, sources_json, headers_json, status,
            bytes_downloaded, total_bytes, error, created_at_ms, updated_at_ms
        FROM offline_downloads
        WHERE id = ?1
        ",
        [id],
        map_row,
    )
    .optional()
    .map_err(Into::into)
}

fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OfflineDownloadRecord> {
    Ok(OfflineDownloadRecord {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        content_id: row.get(2)?,
        content_type: row.get(3)?,
        video_id: row.get(4)?,
        title: row.get(5)?,
        episode_title: row.get(6)?,
        season_number: row.get(7)?,
        episode_number: row.get(8)?,
        poster: row.get(9)?,
        backdrop: row.get(10)?,
        file_path: row.get(11)?,
        file_name: row.get(12)?,
        source_kind: row.get(13)?,
        source_url: row.get(14)?,
        info_hash: row.get(15)?,
        file_idx: row.get(16)?,
        file_must_include: row.get(17)?,
        sources_json: row.get(18)?,
        headers_json: row.get(19)?,
        status: row.get(20)?,
        bytes_downloaded: row.get(21)?,
        total_bytes: row.get(22)?,
        error: row.get(23)?,
        created_at_ms: row.get(24)?,
        updated_at_ms: row.get(25)?,
    })
}
