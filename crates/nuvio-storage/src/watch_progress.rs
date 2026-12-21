//! Per-profile watch progress persistence enforcing threshold and completion rules.

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::StorageResult;

pub const MIN_STORED_POSITION_MS: i64 = 1_000;
pub const PLACEHOLDER_MIN_DURATION_MS: i64 = 1;
pub const PLACEHOLDER_MAX_DURATION_MS: i64 = 120_999;
pub const COMPLETION_PERCENT_THRESHOLD: f64 = 90.0;

/// Stored playback resume entry for a movie or episode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchProgressEntry {
    pub profile_id: i32,
    pub progress_key: String,
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub poster: Option<String>,
    #[serde(default)]
    pub backdrop: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub progress_percent: f64,
    pub is_completed: bool,
    pub last_updated_epoch_ms: i64,
}

/// Input payload for recording playback progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpsertWatchProgress {
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub poster: Option<String>,
    #[serde(default)]
    pub backdrop: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub is_ended: bool,
    pub last_updated_epoch_ms: Option<i64>,
}

/// Input payload for explicitly marking a movie or episode as watched (`100%`, completed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MarkWatchedInput {
    pub content_id: String,
    pub content_type: String,
    pub video_id: String,
    pub title: String,
    pub poster: Option<String>,
    #[serde(default)]
    pub backdrop: Option<String>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub episode_title: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
}

/// Builds the canonical progress key (`"{content_id}_s{s}e{e}"` or `"{content_id}"`).
pub fn build_progress_key(
    content_id: &str,
    season_number: Option<i32>,
    episode_number: Option<i32>,
) -> String {
    match (season_number, episode_number) {
        (Some(s), Some(e)) => format!("{content_id}_s{s}e{e}"),
        _ => content_id.to_string(),
    }
}

/// Returns true if duration is not a short placeholder (`1..=120_999` ms).
pub const fn is_short_placeholder_duration(duration_ms: i64) -> bool {
    duration_ms >= PLACEHOLDER_MIN_DURATION_MS && duration_ms <= PLACEHOLDER_MAX_DURATION_MS
}

/// Returns true if progress meets Nuvio's storage threshold (`>= 1_000` ms and non-placeholder).
pub const fn should_store_progress(position_ms: i64, duration_ms: i64) -> bool {
    position_ms >= MIN_STORED_POSITION_MS && !is_short_placeholder_duration(duration_ms)
}

/// Computes normalized progress percentage (`0.0..=100.0`) and completion status (`>= 90%`).
pub fn compute_completion(position_ms: i64, duration_ms: i64, is_ended: bool) -> (f64, bool) {
    let pct = if duration_ms > 0 {
        ((position_ms as f64 / duration_ms as f64) * 100.0).clamp(0.0, 100.0)
    } else if is_ended {
        100.0
    } else {
        0.0
    };
    let completed = !is_short_placeholder_duration(duration_ms)
        && (is_ended || pct >= COMPLETION_PERCENT_THRESHOLD);
    (pct, completed)
}

fn map_progress_row(row: &Row<'_>) -> rusqlite::Result<WatchProgressEntry> {
    Ok(WatchProgressEntry {
        profile_id: row.get(0)?,
        progress_key: row.get(1)?,
        content_id: row.get(2)?,
        content_type: row.get(3)?,
        video_id: row.get(4)?,
        title: row.get(5)?,
        poster: row.get(6)?,
        backdrop: row.get(7)?,
        season_number: row.get(8)?,
        episode_number: row.get(9)?,
        episode_title: row.get(10)?,
        position_ms: row.get(11)?,
        duration_ms: row.get(12)?,
        progress_percent: row.get(13)?,
        is_completed: row.get::<_, i64>(14)? != 0,
        last_updated_epoch_ms: row.get(15)?,
    })
}

/// Async repository for per-profile watch progress and Continue Watching queries.
#[derive(Debug, Clone)]
pub struct WatchProgressRepository {
    db: StorageDatabase,
}

impl WatchProgressRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Upserts playback progress if it satisfies storage thresholds; `position_ms == 0` resets
    /// progress for non-placeholder durations. Returns `Ok(None)` if ignored.
    pub async fn upsert_progress(
        &self,
        profile_index: i32,
        input: UpsertWatchProgress,
    ) -> StorageResult<Option<WatchProgressEntry>> {
        if input.position_ms == 0 {
            if is_short_placeholder_duration(input.duration_ms) {
                return Ok(None);
            }
        } else if !should_store_progress(input.position_ms, input.duration_ms) {
            return Ok(None);
        }

        let progress_key = build_progress_key(
            &input.content_id,
            input.season_number,
            input.episode_number,
        );
        let (progress_percent, is_completed) =
            compute_completion(input.position_ms, input.duration_ms, input.is_ended);
        let updated_at = input.last_updated_epoch_ms.unwrap_or_else(now_epoch_ms);

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO watch_progress (
                        profile_id, progress_key, content_id, content_type, video_id,
                        title, poster, backdrop, season_number, episode_number, episode_title,
                        position_ms, duration_ms, progress_percent, is_completed,
                        last_updated_epoch_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                    ON CONFLICT(profile_id, progress_key) DO UPDATE SET
                        video_id = excluded.video_id,
                        title = excluded.title,
                        poster = COALESCE(excluded.poster, watch_progress.poster),
                        backdrop = COALESCE(excluded.backdrop, watch_progress.backdrop),
                        episode_title = excluded.episode_title,
                        position_ms = excluded.position_ms,
                        duration_ms = excluded.duration_ms,
                        progress_percent = excluded.progress_percent,
                        is_completed = excluded.is_completed,
                        last_updated_epoch_ms = excluded.last_updated_epoch_ms
                    ",
                    params![
                        profile_index,
                        progress_key,
                        input.content_id,
                        input.content_type,
                        input.video_id,
                        input.title,
                        input.poster,
                        input.backdrop,
                        input.season_number,
                        input.episode_number,
                        input.episode_title,
                        input.position_ms,
                        input.duration_ms,
                        progress_percent,
                        is_completed as i32,
                        updated_at
                    ],
                )?;

                // Auto-add completed titles (>= 90% or ended) into Library so they appear under Library -> Watched.
                if is_completed && !input.content_id.trim().is_empty() {
                    let lib_name = if input.title.trim().is_empty() {
                        input.content_id.clone()
                    } else {
                        input.title.clone()
                    };
                    let _ = conn.execute(
                        "
                        INSERT INTO library_items (
                            profile_id, content_id, content_type, name, poster, banner, logo,
                            description, release_info, imdb_rating, genres_json, addon_base_url,
                            saved_at_epoch_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL, NULL, NULL, '[]', NULL, ?7)
                        ON CONFLICT(profile_id, content_type, content_id) DO UPDATE SET
                            name = CASE
                                WHEN TRIM(library_items.name) = '' THEN excluded.name
                                ELSE library_items.name
                            END,
                            poster = COALESCE(library_items.poster, excluded.poster),
                            banner = COALESCE(library_items.banner, excluded.banner)
                        ",
                        params![
                            profile_index,
                            input.content_id,
                            input.content_type,
                            lib_name,
                            input.poster,
                            input.backdrop,
                            updated_at
                        ],
                    );
                }

                Ok(Some(WatchProgressEntry {
                    profile_id: profile_index,
                    progress_key,
                    content_id: input.content_id,
                    content_type: input.content_type,
                    video_id: input.video_id,
                    title: input.title,
                    poster: input.poster,
                    backdrop: input.backdrop,
                    season_number: input.season_number,
                    episode_number: input.episode_number,
                    episode_title: input.episode_title,
                    position_ms: input.position_ms,
                    duration_ms: input.duration_ms,
                    progress_percent,
                    is_completed,
                    last_updated_epoch_ms: updated_at,
                }))
            })
            .await
    }

    pub async fn get_progress(
        &self,
        profile_index: i32,
        progress_key: &str,
    ) -> StorageResult<Option<WatchProgressEntry>> {
        let key = progress_key.to_string();
        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT profile_id, progress_key, content_id, content_type, video_id,
                           title, poster, backdrop, season_number, episode_number, episode_title,
                           position_ms, duration_ms, progress_percent, is_completed,
                           last_updated_epoch_ms
                    FROM watch_progress
                    WHERE profile_id = ?1 AND progress_key = ?2
                    ",
                    params![profile_index, key],
                    map_progress_row,
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    /// Lists incomplete, resumable items ordered most-recently-watched first,
    /// deduplicated to at most one (most recent) entry per `content_id`.
    pub async fn list_continue_watching(
        &self,
        profile_index: i32,
    ) -> StorageResult<Vec<WatchProgressEntry>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, progress_key, content_id, content_type, video_id,
                           title, poster, backdrop, season_number, episode_number, episode_title,
                           position_ms, duration_ms, progress_percent, is_completed,
                           last_updated_epoch_ms
                    FROM watch_progress
                    WHERE profile_id = ?1 AND is_completed = 0 AND position_ms > 0
                    ORDER BY last_updated_epoch_ms DESC
                    ",
                )?;
                let rows = stmt.query_map([profile_index], map_progress_row)?;
                let all = rows.collect::<Result<Vec<_>, _>>()?;
                let mut seen = std::collections::HashSet::new();
                let mut deduped = Vec::with_capacity(all.len());
                for entry in all {
                    if seen.insert(entry.content_id.clone()) {
                        deduped.push(entry);
                    }
                }
                Ok(deduped)
            })
            .await
    }

    /// Lists completed (`is_completed = 1`) titles ordered most-recently-watched first,
    /// deduplicated to one entry per `content_id`.
    pub async fn list_watched_items(
        &self,
        profile_index: i32,
    ) -> StorageResult<Vec<WatchProgressEntry>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, progress_key, content_id, content_type, video_id,
                           title, poster, backdrop, season_number, episode_number, episode_title,
                           position_ms, duration_ms, progress_percent, is_completed,
                           last_updated_epoch_ms
                    FROM watch_progress
                    WHERE profile_id = ?1 AND is_completed = 1
                    ORDER BY last_updated_epoch_ms DESC
                    ",
                )?;
                let rows = stmt.query_map([profile_index], map_progress_row)?;
                let all = rows.collect::<Result<Vec<_>, _>>()?;
                let mut seen = std::collections::HashSet::new();
                let mut deduped = Vec::with_capacity(all.len());
                for entry in all {
                    if seen.insert(entry.content_id.clone()) {
                        deduped.push(entry);
                    }
                }
                Ok(deduped)
            })
            .await
    }

    pub async fn list_all_progress(
        &self,
        profile_index: i32,
    ) -> StorageResult<Vec<WatchProgressEntry>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, progress_key, content_id, content_type, video_id,
                           title, poster, backdrop, season_number, episode_number, episode_title,
                           position_ms, duration_ms, progress_percent, is_completed,
                           last_updated_epoch_ms
                    FROM watch_progress
                    WHERE profile_id = ?1
                    ORDER BY last_updated_epoch_ms DESC
                    ",
                )?;
                let rows = stmt.query_map([profile_index], map_progress_row)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }

    pub async fn remove_progress(
        &self,
        profile_index: i32,
        progress_key: &str,
    ) -> StorageResult<bool> {
        let key = progress_key.to_string();
        self.db
            .with_conn(move |conn| {
                let deleted = conn.execute(
                    "DELETE FROM watch_progress WHERE profile_id = ?1 AND progress_key = ?2",
                    params![profile_index, key],
                )?;
                Ok(deleted > 0)
            })
            .await
    }

    /// Marks an item as completed (`100%`, `is_completed = 1`) so it leaves Continue Watching
    /// while remaining recorded in watch history.
    pub async fn mark_watched(
        &self,
        profile_index: i32,
        input: MarkWatchedInput,
    ) -> StorageResult<WatchProgressEntry> {
        let progress_key = build_progress_key(
            &input.content_id,
            input.season_number,
            input.episode_number,
        );
        let duration_ms = input.duration_ms.filter(|d| *d > 0).unwrap_or(1_800_000);
        let updated_at = now_epoch_ms();

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO watch_progress (
                        profile_id, progress_key, content_id, content_type, video_id,
                        title, poster, backdrop, season_number, episode_number, episode_title,
                        position_ms, duration_ms, progress_percent, is_completed,
                        last_updated_epoch_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, 100.0, 1, ?13)
                    ON CONFLICT(profile_id, progress_key) DO UPDATE SET
                        video_id = excluded.video_id,
                        title = excluded.title,
                        poster = COALESCE(excluded.poster, watch_progress.poster),
                        backdrop = COALESCE(excluded.backdrop, watch_progress.backdrop),
                        episode_title = COALESCE(excluded.episode_title, watch_progress.episode_title),
                        duration_ms = CASE
                            WHEN watch_progress.duration_ms > 0 THEN watch_progress.duration_ms
                            ELSE excluded.duration_ms
                        END,
                        position_ms = CASE
                            WHEN watch_progress.duration_ms > 0 THEN watch_progress.duration_ms
                            ELSE excluded.duration_ms
                        END,
                        progress_percent = 100.0,
                        is_completed = 1,
                        last_updated_epoch_ms = excluded.last_updated_epoch_ms
                    ",
                    params![
                        profile_index,
                        progress_key,
                        input.content_id,
                        input.content_type,
                        input.video_id,
                        input.title,
                        input.poster,
                        input.backdrop,
                        input.season_number,
                        input.episode_number,
                        input.episode_title,
                        duration_ms,
                        updated_at
                    ],
                )?;

                let row = conn.query_row(
                    "
                    SELECT profile_id, progress_key, content_id, content_type, video_id,
                           title, poster, backdrop, season_number, episode_number, episode_title,
                           position_ms, duration_ms, progress_percent, is_completed,
                           last_updated_epoch_ms
                    FROM watch_progress
                    WHERE profile_id = ?1 AND progress_key = ?2
                    ",
                    params![profile_index, progress_key],
                    map_progress_row,
                )?;

                // Auto-add manually marked watched titles into Library so they appear under Library -> Watched.
                if !row.content_id.trim().is_empty() {
                    let lib_name = if row.title.trim().is_empty() {
                        row.content_id.clone()
                    } else {
                        row.title.clone()
                    };
                    let _ = conn.execute(
                        "
                        INSERT INTO library_items (
                            profile_id, content_id, content_type, name, poster, banner, logo,
                            description, release_info, imdb_rating, genres_json, addon_base_url,
                            saved_at_epoch_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL, NULL, NULL, '[]', NULL, ?7)
                        ON CONFLICT(profile_id, content_type, content_id) DO UPDATE SET
                            name = CASE
                                WHEN TRIM(library_items.name) = '' THEN excluded.name
                                ELSE library_items.name
                            END,
                            poster = COALESCE(library_items.poster, excluded.poster),
                            banner = COALESCE(library_items.banner, excluded.banner)
                        ",
                        params![
                            profile_index,
                            row.content_id,
                            row.content_type,
                            lib_name,
                            row.poster,
                            row.backdrop,
                            updated_at
                        ],
                    );
                }

                Ok(row)
            })
            .await
    }

    /// Marks a batch of items as completed (`100%`, `is_completed = 1`) inside a single
    /// SQLite transaction. Returns the number of entries written.
    pub async fn mark_watched_batch(
        &self,
        profile_index: i32,
        inputs: Vec<MarkWatchedInput>,
    ) -> StorageResult<usize> {
        if inputs.is_empty() {
            return Ok(0);
        }
        let updated_at = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                let mut count = 0usize;
                {
                    let mut stmt = tx.prepare(
                        "
                        INSERT INTO watch_progress (
                            profile_id, progress_key, content_id, content_type, video_id,
                            title, poster, backdrop, season_number, episode_number, episode_title,
                            position_ms, duration_ms, progress_percent, is_completed,
                            last_updated_epoch_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, 100.0, 1, ?13)
                        ON CONFLICT(profile_id, progress_key) DO UPDATE SET
                            video_id = excluded.video_id,
                            title = excluded.title,
                            poster = COALESCE(excluded.poster, watch_progress.poster),
                            backdrop = COALESCE(excluded.backdrop, watch_progress.backdrop),
                            episode_title = COALESCE(excluded.episode_title, watch_progress.episode_title),
                            duration_ms = CASE
                                WHEN watch_progress.duration_ms > 0 THEN watch_progress.duration_ms
                                ELSE excluded.duration_ms
                            END,
                            position_ms = CASE
                                WHEN watch_progress.duration_ms > 0 THEN watch_progress.duration_ms
                                ELSE excluded.duration_ms
                            END,
                            progress_percent = 100.0,
                            is_completed = 1,
                            last_updated_epoch_ms = excluded.last_updated_epoch_ms
                        ",
                    )?;
                    for input in inputs {
                        let progress_key = build_progress_key(
                            &input.content_id,
                            input.season_number,
                            input.episode_number,
                        );
                        let duration_ms = input.duration_ms.filter(|d| *d > 0).unwrap_or(1_800_000);
                        stmt.execute(params![
                            profile_index,
                            progress_key,
                            input.content_id,
                            input.content_type,
                            input.video_id,
                            input.title,
                            input.poster,
                            input.backdrop,
                            input.season_number,
                            input.episode_number,
                            input.episode_title,
                            duration_ms,
                            updated_at
                        ])?;
                        count += 1;
                    }
                }
                tx.commit()?;
                Ok(count)
            })
            .await
    }

    /// Lists canonical `progress_key` values marked completed for `profile_index`.
    pub async fn list_watched_keys(&self, profile_index: i32) -> StorageResult<Vec<String>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT progress_key
                    FROM watch_progress
                    WHERE profile_id = ?1 AND is_completed = 1
                    ",
                )?;
                let rows = stmt.query_map([profile_index], |row| row.get(0))?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }
}
