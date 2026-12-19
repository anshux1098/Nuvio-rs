//! Per-profile saved library items keyed by `"{type}:{id}"`.

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::StorageResult;

/// Saved library item belonging to a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryItem {
    pub profile_id: i32,
    pub item_key: String,
    pub content_id: String,
    pub content_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub banner: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub addon_base_url: Option<String>,
    pub saved_at_epoch_ms: i64,
}

/// Input payload for adding/updating a library item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryItemInput {
    pub content_id: String,
    pub content_type: String,
    pub name: String,
    pub poster: Option<String>,
    pub banner: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub addon_base_url: Option<String>,
    pub saved_at_epoch_ms: Option<i64>,
}

/// Builds the canonical library key (`"{type}:{id}"`).
pub fn build_library_key(content_type: &str, content_id: &str) -> String {
    format!(
        "{}:{}",
        content_type.trim().to_lowercase(),
        content_id.trim()
    )
}

fn map_library_row(row: &Row<'_>) -> rusqlite::Result<LibraryItem> {
    let genres_json: String = row.get(11)?;
    let genres = serde_json::from_str(&genres_json).unwrap_or_default();
    Ok(LibraryItem {
        profile_id: row.get(0)?,
        item_key: row.get(1)?,
        content_id: row.get(2)?,
        content_type: row.get(3)?,
        name: row.get(4)?,
        poster: row.get(5)?,
        banner: row.get(6)?,
        logo: row.get(7)?,
        description: row.get(8)?,
        release_info: row.get(9)?,
        imdb_rating: row.get(10)?,
        genres,
        addon_base_url: row.get(12)?,
        saved_at_epoch_ms: row.get(13)?,
    })
}

/// Async repository for per-profile saved library items.
#[derive(Debug, Clone)]
pub struct LibraryRepository {
    db: StorageDatabase,
}

impl LibraryRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    pub async fn upsert_item(
        &self,
        profile_index: i32,
        input: LibraryItemInput,
    ) -> StorageResult<LibraryItem> {
        let content_type = input.content_type.trim().to_lowercase();
        let content_id = input.content_id.trim().to_string();
        let item_key = build_library_key(&content_type, &content_id);
        let genres_json = serde_json::to_string(&input.genres)?;
        let saved_at = input.saved_at_epoch_ms.unwrap_or_else(now_epoch_ms);

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO library_items (
                        profile_id, item_key, content_id, content_type, name,
                        poster, banner, logo, description, release_info, imdb_rating,
                        genres_json, addon_base_url, saved_at_epoch_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                    ON CONFLICT(profile_id, item_key) DO UPDATE SET
                        name = excluded.name,
                        poster = excluded.poster,
                        banner = excluded.banner,
                        logo = excluded.logo,
                        description = excluded.description,
                        release_info = excluded.release_info,
                        imdb_rating = excluded.imdb_rating,
                        genres_json = excluded.genres_json,
                        addon_base_url = excluded.addon_base_url,
                        saved_at_epoch_ms = excluded.saved_at_epoch_ms
                    ",
                    params![
                        profile_index,
                        item_key,
                        content_id,
                        content_type,
                        input.name,
                        input.poster,
                        input.banner,
                        input.logo,
                        input.description,
                        input.release_info,
                        input.imdb_rating,
                        genres_json,
                        input.addon_base_url,
                        saved_at
                    ],
                )?;

                Ok(LibraryItem {
                    profile_id: profile_index,
                    item_key,
                    content_id,
                    content_type,
                    name: input.name,
                    poster: input.poster,
                    banner: input.banner,
                    logo: input.logo,
                    description: input.description,
                    release_info: input.release_info,
                    imdb_rating: input.imdb_rating,
                    genres: input.genres,
                    addon_base_url: input.addon_base_url,
                    saved_at_epoch_ms: saved_at,
                })
            })
            .await
    }

    /// Upserts a batch of library items inside a single SQLite transaction.
    /// Returns the number of entries written.
    pub async fn upsert_items_batch(
        &self,
        profile_index: i32,
        inputs: Vec<LibraryItemInput>,
    ) -> StorageResult<usize> {
        if inputs.is_empty() {
            return Ok(0);
        }
        let default_saved_at = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                let mut count = 0usize;
                {
                    let mut stmt = tx.prepare(
                        "
                        INSERT INTO library_items (
                            profile_id, item_key, content_id, content_type, name,
                            poster, banner, logo, description, release_info, imdb_rating,
                            genres_json, addon_base_url, saved_at_epoch_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                        ON CONFLICT(profile_id, item_key) DO UPDATE SET
                            name = excluded.name,
                            poster = excluded.poster,
                            banner = excluded.banner,
                            logo = excluded.logo,
                            description = excluded.description,
                            release_info = excluded.release_info,
                            imdb_rating = excluded.imdb_rating,
                            genres_json = excluded.genres_json,
                            addon_base_url = excluded.addon_base_url,
                            saved_at_epoch_ms = excluded.saved_at_epoch_ms
                        ",
                    )?;
                    for input in inputs {
                        let content_type = input.content_type.trim().to_lowercase();
                        let content_id = input.content_id.trim().to_string();
                        let item_key = build_library_key(&content_type, &content_id);
                        let genres_json = serde_json::to_string(&input.genres)?;
                        let saved_at = input.saved_at_epoch_ms.unwrap_or(default_saved_at);
                        stmt.execute(params![
                            profile_index,
                            item_key,
                            content_id,
                            content_type,
                            input.name,
                            input.poster,
                            input.banner,
                            input.logo,
                            input.description,
                            input.release_info,
                            input.imdb_rating,
                            genres_json,
                            input.addon_base_url,
                            saved_at
                        ])?;
                        count += 1;
                    }
                }
                tx.commit()?;
                Ok(count)
            })
            .await
    }

    pub async fn remove_item(
        &self,
        profile_index: i32,
        content_type: &str,
        content_id: &str,
    ) -> StorageResult<bool> {
        let item_key = build_library_key(content_type, content_id);
        self.db
            .with_conn(move |conn| {
                let deleted = conn.execute(
                    "DELETE FROM library_items WHERE profile_id = ?1 AND item_key = ?2",
                    params![profile_index, item_key],
                )?;
                Ok(deleted > 0)
            })
            .await
    }

    pub async fn get_item(
        &self,
        profile_index: i32,
        content_type: &str,
        content_id: &str,
    ) -> StorageResult<Option<LibraryItem>> {
        let item_key = build_library_key(content_type, content_id);
        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT profile_id, item_key, content_id, content_type, name,
                           poster, banner, logo, description, release_info, imdb_rating,
                           genres_json, addon_base_url, saved_at_epoch_ms
                    FROM library_items
                    WHERE profile_id = ?1 AND item_key = ?2
                    ",
                    params![profile_index, item_key],
                    map_library_row,
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    pub async fn list_items(&self, profile_index: i32) -> StorageResult<Vec<LibraryItem>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, item_key, content_id, content_type, name,
                           poster, banner, logo, description, release_info, imdb_rating,
                           genres_json, addon_base_url, saved_at_epoch_ms
                    FROM library_items
                    WHERE profile_id = ?1
                    ORDER BY saved_at_epoch_ms DESC
                    ",
                )?;
                let rows = stmt.query_map([profile_index], map_library_row)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }
}
