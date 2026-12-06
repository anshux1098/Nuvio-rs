//! Local profile CRUD (up to 6 profiles, `profile_index` 1..=6) and active selection.

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};

pub const MAX_PROFILES: i32 = 6;
pub const PRIMARY_PROFILE_INDEX: i32 = 1;

/// Persisted local user profile record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub profile_index: i32,
    pub name: String,
    pub avatar_color_hex: String,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub uses_primary_addons: bool,
    pub pin_enabled: bool,
    pub is_active: bool,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Input for creating a new profile in slots `2..=6`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateProfileInput {
    pub profile_index: Option<i32>,
    pub name: String,
    pub avatar_color_hex: Option<String>,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub uses_primary_addons: bool,
    pub pin_enabled: bool,
}

/// Partial update payload for an existing profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UpdateProfileInput {
    pub name: Option<String>,
    pub avatar_color_hex: Option<String>,
    pub avatar_id: Option<Option<String>>,
    pub avatar_url: Option<Option<String>>,
    pub uses_primary_addons: Option<bool>,
    pub pin_enabled: Option<bool>,
}

fn map_profile_row(row: &Row<'_>) -> rusqlite::Result<ProfileRecord> {
    Ok(ProfileRecord {
        profile_index: row.get(0)?,
        name: row.get(1)?,
        avatar_color_hex: row.get(2)?,
        avatar_id: row.get(3)?,
        avatar_url: row.get(4)?,
        uses_primary_addons: row.get::<_, i64>(5)? != 0,
        pin_enabled: row.get::<_, i64>(6)? != 0,
        is_active: row.get::<_, i64>(7)? != 0,
        created_at_ms: row.get(8)?,
        updated_at_ms: row.get(9)?,
    })
}

/// Async repository for managing local user profiles.
#[derive(Debug, Clone)]
pub struct ProfileRepository {
    db: StorageDatabase,
}

impl ProfileRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    pub async fn list_profiles(&self) -> StorageResult<Vec<ProfileRecord>> {
        self.db
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    ORDER BY profile_index ASC
                    ",
                )?;
                let rows = stmt.query_map([], map_profile_row)?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }

    pub async fn get_profile(&self, profile_index: i32) -> StorageResult<Option<ProfileRecord>> {
        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    WHERE profile_index = ?1
                    ",
                    [profile_index],
                    map_profile_row,
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    pub async fn get_active_profile(&self) -> StorageResult<ProfileRecord> {
        self.db
            .with_conn(|conn| {
                let active = conn
                    .query_row(
                        "
                        SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                               uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                        FROM profiles
                        WHERE is_active = 1
                        ORDER BY profile_index ASC
                        LIMIT 1
                        ",
                        [],
                        map_profile_row,
                    )
                    .optional()?;

                if let Some(profile) = active {
                    return Ok(profile);
                }

                conn.query_row(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    WHERE profile_index = 1
                    ",
                    [],
                    map_profile_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn set_active_profile(&self, profile_index: i32) -> StorageResult<ProfileRecord> {
        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                let exists: Option<i32> = tx
                    .query_row(
                        "SELECT profile_index FROM profiles WHERE profile_index = ?1",
                        [profile_index],
                        |row| row.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Err(StorageError::NotFound(format!(
                        "profile {profile_index} does not exist"
                    )));
                }
                let now = now_epoch_ms();
                tx.execute("UPDATE profiles SET is_active = 0", [])?;
                tx.execute(
                    "UPDATE profiles SET is_active = 1, updated_at_ms = ?1 WHERE profile_index = ?2",
                    params![now, profile_index],
                )?;
                let updated = tx.query_row(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    WHERE profile_index = ?1
                    ",
                    [profile_index],
                    map_profile_row,
                )?;
                tx.commit()?;
                Ok(updated)
            })
            .await
    }

    pub async fn create_profile(&self, input: CreateProfileInput) -> StorageResult<ProfileRecord> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(StorageError::InvalidInput(
                "profile name cannot be empty".into(),
            ));
        }

        self.db
            .with_conn(move |conn| {
                let mut stmt =
                    conn.prepare("SELECT profile_index FROM profiles ORDER BY profile_index ASC")?;
                let existing: Vec<i32> = stmt
                    .query_map([], |row| row.get(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                drop(stmt);

                let target_index = match input.profile_index {
                    Some(idx) => {
                        if !(1..=MAX_PROFILES).contains(&idx) {
                            return Err(StorageError::InvalidInput(format!(
                                "profile_index must be within 1..={MAX_PROFILES}, got {idx}"
                            )));
                        }
                        if existing.contains(&idx) {
                            return Err(StorageError::InvalidInput(format!(
                                "profile {idx} already exists"
                            )));
                        }
                        idx
                    }
                    None => (1..=MAX_PROFILES)
                        .find(|idx| !existing.contains(idx))
                        .ok_or_else(|| {
                            StorageError::InvalidInput(format!(
                                "maximum of {MAX_PROFILES} profiles reached"
                            ))
                        })?,
                };

                let now = now_epoch_ms();
                let color = input
                    .avatar_color_hex
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("#1E88E5")
                    .to_string();
                let uses_primary = if target_index == PRIMARY_PROFILE_INDEX {
                    false
                } else {
                    input.uses_primary_addons
                };

                conn.execute(
                    "
                    INSERT INTO profiles (
                        profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                        uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?8)
                    ",
                    params![
                        target_index,
                        name,
                        color,
                        input.avatar_id,
                        input.avatar_url,
                        uses_primary as i32,
                        input.pin_enabled as i32,
                        now
                    ],
                )?;

                conn.query_row(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    WHERE profile_index = ?1
                    ",
                    [target_index],
                    map_profile_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn update_profile(
        &self,
        profile_index: i32,
        update: UpdateProfileInput,
    ) -> StorageResult<ProfileRecord> {
        self.db
            .with_conn(move |conn| {
                let current = conn
                    .query_row(
                        "
                        SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                               uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                        FROM profiles
                        WHERE profile_index = ?1
                        ",
                        [profile_index],
                        map_profile_row,
                    )
                    .optional()?
                    .ok_or_else(|| {
                        StorageError::NotFound(format!("profile {profile_index} does not exist"))
                    })?;

                let next_name = match update.name {
                    Some(ref n) if n.trim().is_empty() => {
                        return Err(StorageError::InvalidInput(
                            "profile name cannot be empty".into(),
                        ))
                    }
                    Some(n) => n.trim().to_string(),
                    None => current.name,
                };
                let next_color = update
                    .avatar_color_hex
                    .unwrap_or(current.avatar_color_hex);
                let next_avatar_id = update.avatar_id.unwrap_or(current.avatar_id);
                let next_avatar_url = update.avatar_url.unwrap_or(current.avatar_url);
                let next_uses_primary = if profile_index == PRIMARY_PROFILE_INDEX {
                    false
                } else {
                    update
                        .uses_primary_addons
                        .unwrap_or(current.uses_primary_addons)
                };
                let next_pin_enabled = update.pin_enabled.unwrap_or(current.pin_enabled);
                let now = now_epoch_ms();

                conn.execute(
                    "
                    UPDATE profiles
                    SET name = ?1,
                        avatar_color_hex = ?2,
                        avatar_id = ?3,
                        avatar_url = ?4,
                        uses_primary_addons = ?5,
                        pin_enabled = ?6,
                        updated_at_ms = ?7
                    WHERE profile_index = ?8
                    ",
                    params![
                        next_name,
                        next_color,
                        next_avatar_id,
                        next_avatar_url,
                        next_uses_primary as i32,
                        next_pin_enabled as i32,
                        now,
                        profile_index
                    ],
                )?;

                conn.query_row(
                    "
                    SELECT profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                           uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    FROM profiles
                    WHERE profile_index = ?1
                    ",
                    [profile_index],
                    map_profile_row,
                )
                .map_err(Into::into)
            })
            .await
    }

    pub async fn delete_profile(&self, profile_index: i32) -> StorageResult<()> {
        if profile_index == PRIMARY_PROFILE_INDEX {
            return Err(StorageError::InvalidInput(
                "primary profile 1 cannot be deleted".into(),
            ));
        }

        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                let was_active: Option<i64> = tx
                    .query_row(
                        "SELECT is_active FROM profiles WHERE profile_index = ?1",
                        [profile_index],
                        |row| row.get(0),
                    )
                    .optional()?;
                if was_active.is_none() {
                    return Err(StorageError::NotFound(format!(
                        "profile {profile_index} does not exist"
                    )));
                }
                tx.execute(
                    "DELETE FROM local_search_fts WHERE profile_id = ?1",
                    [profile_index],
                )?;
                tx.execute(
                    "DELETE FROM profiles WHERE profile_index = ?1",
                    [profile_index],
                )?;
                if was_active == Some(1) {
                    tx.execute("UPDATE profiles SET is_active = 1 WHERE profile_index = 1", [])?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }
}
