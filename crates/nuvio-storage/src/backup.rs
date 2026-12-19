//! Versioned JSON backup export/import for profiles, addons, catalog preferences, and settings.
//!
//! Security guardrail: DPAPI-encrypted Trakt credentials/tokens are NEVER exported or overwritten.

use std::collections::HashSet;

use nuvio_core::addon::normalize_manifest_url;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::addons::{AddonRepository, InstalledAddonInput};
use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};
use crate::library::{build_library_key, LibraryItem, LibraryRepository};
use crate::profiles::{ProfileRepository, MAX_PROFILES, PRIMARY_PROFILE_INDEX};
use crate::settings::{PlayerSettings, SettingsRepository, TYPED_PLAYER_SETTINGS_NAMESPACE};
use crate::watch_progress::{build_progress_key, WatchProgressEntry, WatchProgressRepository};

pub const NUVIO_BACKUP_VERSION: u32 = 1;

/// Non-secret profile backup entry including owned addons, non-secret settings, library, and watch progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupProfileEntry {
    pub profile_index: i32,
    pub name: String,
    pub avatar_color_hex: String,
    pub avatar_id: Option<String>,
    pub avatar_url: Option<String>,
    pub uses_primary_addons: bool,
    pub pin_enabled: bool,
    pub is_active: bool,
    #[serde(default)]
    pub addons: Vec<InstalledAddonInput>,
    #[serde(default)]
    pub settings: PlayerSettings,
    #[serde(default)]
    pub library_items: Vec<LibraryItem>,
    #[serde(default)]
    pub watch_progress: Vec<WatchProgressEntry>,
}

/// Top-level versioned backup JSON document (strictly excludes Trakt secrets/tokens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NuvioBackupPayload {
    pub version: u32,
    pub exported_at_epoch_ms: i64,
    pub profiles: Vec<BackupProfileEntry>,
}

/// Exports profiles, installed addons (with `sort_order`), catalog visibility/order preferences,
/// non-secret playback/subtitle settings, saved library items, and watch progress history.
/// Explicitly excludes Trakt tokens and secrets.
pub async fn export_backup(db: &StorageDatabase) -> StorageResult<NuvioBackupPayload> {
    let profile_repo = ProfileRepository::new(db.clone());
    let addon_repo = AddonRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());
    let library_repo = LibraryRepository::new(db.clone());
    let wp_repo = WatchProgressRepository::new(db.clone());

    let profiles = profile_repo.list_profiles().await?;
    let mut entries = Vec::with_capacity(profiles.len());

    for profile in profiles {
        let addons = addon_repo
            .list_profile_addons_raw(profile.profile_index)
            .await?
            .into_iter()
            .map(|a| InstalledAddonInput {
                manifest_url: a.manifest_url,
                enabled: a.enabled,
                sort_order: a.sort_order,
            })
            .collect();
        let settings = settings_repo
            .get_typed_player_settings(profile.profile_index)
            .await?;
        let library_items = library_repo.list_items(profile.profile_index).await?;
        let watch_progress = wp_repo.list_all_progress(profile.profile_index).await?;

        entries.push(BackupProfileEntry {
            profile_index: profile.profile_index,
            name: profile.name,
            avatar_color_hex: profile.avatar_color_hex,
            avatar_id: profile.avatar_id,
            avatar_url: profile.avatar_url,
            uses_primary_addons: profile.uses_primary_addons,
            pin_enabled: profile.pin_enabled,
            is_active: profile.is_active,
            addons,
            settings,
            library_items,
            watch_progress,
        });
    }

    Ok(NuvioBackupPayload {
        version: NUVIO_BACKUP_VERSION,
        exported_at_epoch_ms: now_epoch_ms(),
        profiles: entries,
    })
}

/// Validates and restores a versioned JSON backup into local storage without touching Trakt secrets.
pub async fn import_backup(
    db: &StorageDatabase,
    payload: &NuvioBackupPayload,
) -> StorageResult<usize> {
    if payload.version != NUVIO_BACKUP_VERSION {
        return Err(StorageError::InvalidInput(format!(
            "unsupported backup version {} (expected {})",
            payload.version, NUVIO_BACKUP_VERSION
        )));
    }
    if payload.profiles.is_empty() {
        return Err(StorageError::InvalidInput(
            "backup contains zero profiles".into(),
        ));
    }
    if payload.profiles.len() > MAX_PROFILES as usize {
        return Err(StorageError::InvalidInput(format!(
            "backup exceeds maximum of {MAX_PROFILES} profiles"
        )));
    }

    let mut seen_indices = HashSet::with_capacity(payload.profiles.len());
    struct PreparedProfile {
        profile_index: i32,
        name: String,
        avatar_color_hex: String,
        avatar_id: Option<String>,
        avatar_url: Option<String>,
        uses_primary_addons: bool,
        pin_enabled: bool,
        addons: Vec<InstalledAddonInput>,
        settings_json: String,
        library_items: Vec<(LibraryItem, String)>,
        watch_progress: Vec<WatchProgressEntry>,
    }

    let mut prepared = Vec::with_capacity(payload.profiles.len());
    let mut active_profile_idx = PRIMARY_PROFILE_INDEX;

    for entry in &payload.profiles {
        if !(PRIMARY_PROFILE_INDEX..=MAX_PROFILES).contains(&entry.profile_index) {
            return Err(StorageError::InvalidInput(format!(
                "invalid backup profile_index {} (must be 1..={MAX_PROFILES})",
                entry.profile_index
            )));
        }
        if !seen_indices.insert(entry.profile_index) {
            return Err(StorageError::InvalidInput(format!(
                "duplicate profile_index {} in backup",
                entry.profile_index
            )));
        }
        let name = entry.name.trim().to_string();
        if name.is_empty() {
            return Err(StorageError::InvalidInput(format!(
                "profile {} in backup has empty name",
                entry.profile_index
            )));
        }

        let mut normalized_addons = Vec::with_capacity(entry.addons.len());
        for (idx, addon) in entry.addons.iter().enumerate() {
            let url = normalize_manifest_url(&addon.manifest_url)
                .map_err(|e| StorageError::InvalidInput(e.to_string()))?
                .to_string();
            normalized_addons.push(InstalledAddonInput {
                manifest_url: url,
                enabled: addon.enabled,
                sort_order: if addon.sort_order >= 0 {
                    addon.sort_order
                } else {
                    idx as i32
                },
            });
        }

        let settings_json = serde_json::to_string(&entry.settings)?;
        let avatar_color_hex = {
            let trimmed = entry.avatar_color_hex.trim();
            if trimmed.is_empty() {
                "#1E88E5".to_string()
            } else {
                trimmed.to_string()
            }
        };
        let uses_primary_addons = if entry.profile_index == PRIMARY_PROFILE_INDEX {
            false
        } else {
            entry.uses_primary_addons
        };
        if entry.is_active {
            active_profile_idx = entry.profile_index;
        }

        let mut prepared_library = Vec::with_capacity(entry.library_items.len());
        for item in &entry.library_items {
            if item.content_id.trim().is_empty() {
                continue;
            }
            let genres_json = serde_json::to_string(&item.genres)?;
            prepared_library.push((item.clone(), genres_json));
        }

        let prepared_progress: Vec<WatchProgressEntry> = entry
            .watch_progress
            .iter()
            .filter(|wp| !wp.content_id.trim().is_empty() && !wp.video_id.trim().is_empty())
            .cloned()
            .collect();

        prepared.push(PreparedProfile {
            profile_index: entry.profile_index,
            name,
            avatar_color_hex,
            avatar_id: entry.avatar_id.clone(),
            avatar_url: entry.avatar_url.clone(),
            uses_primary_addons,
            pin_enabled: entry.pin_enabled,
            addons: normalized_addons,
            settings_json,
            library_items: prepared_library,
            watch_progress: prepared_progress,
        });
    }

    db.with_conn(move |conn| {
        let tx = conn.transaction()?;
        let now = now_epoch_ms();
        let mut restored_count = 0usize;

        for entry in &prepared {
            let exists: Option<i32> = tx
                .query_row(
                    "SELECT profile_index FROM profiles WHERE profile_index = ?1",
                    [entry.profile_index],
                    |row| row.get(0),
                )
                .optional()?;

            if exists.is_some() {
                tx.execute(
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
                        entry.name,
                        entry.avatar_color_hex,
                        entry.avatar_id,
                        entry.avatar_url,
                        entry.uses_primary_addons as i32,
                        entry.pin_enabled as i32,
                        now,
                        entry.profile_index,
                    ],
                )?;
            } else {
                tx.execute(
                    "
                    INSERT INTO profiles (
                        profile_index, name, avatar_color_hex, avatar_id, avatar_url,
                        uses_primary_addons, pin_enabled, is_active, created_at_ms, updated_at_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8, ?8)
                    ",
                    params![
                        entry.profile_index,
                        entry.name,
                        entry.avatar_color_hex,
                        entry.avatar_id,
                        entry.avatar_url,
                        entry.uses_primary_addons as i32,
                        entry.pin_enabled as i32,
                        now,
                    ],
                )?;
            }

            tx.execute(
                "DELETE FROM installed_addons WHERE profile_id = ?1",
                [entry.profile_index],
            )?;
            for addon in &entry.addons {
                tx.execute(
                    "
                    INSERT INTO installed_addons (profile_id, manifest_url, enabled, sort_order)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(profile_id, manifest_url) DO UPDATE SET
                        enabled = excluded.enabled,
                        sort_order = excluded.sort_order
                    ",
                    params![
                        entry.profile_index,
                        addon.manifest_url,
                        addon.enabled as i32,
                        addon.sort_order,
                    ],
                )?;
            }

            tx.execute(
                "
                INSERT INTO profile_settings (profile_id, namespace, payload_json, updated_at_ms)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(profile_id, namespace) DO UPDATE SET
                    payload_json = excluded.payload_json,
                    updated_at_ms = excluded.updated_at_ms
                ",
                params![
                    entry.profile_index,
                    TYPED_PLAYER_SETTINGS_NAMESPACE,
                    entry.settings_json,
                    now,
                ],
            )?;

            for (item, genres_json) in &entry.library_items {
                let content_type = item.content_type.trim().to_lowercase();
                let content_id = item.content_id.trim();
                let item_key = build_library_key(&content_type, content_id);
                let saved_at = if item.saved_at_epoch_ms > 0 {
                    item.saved_at_epoch_ms
                } else {
                    now
                };
                tx.execute(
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
                        entry.profile_index,
                        item_key,
                        content_id,
                        content_type,
                        item.name,
                        item.poster,
                        item.banner,
                        item.logo,
                        item.description,
                        item.release_info,
                        item.imdb_rating,
                        genres_json,
                        item.addon_base_url,
                        saved_at,
                    ],
                )?;
            }

            for wp in &entry.watch_progress {
                let progress_key =
                    build_progress_key(&wp.content_id, wp.season_number, wp.episode_number);
                let updated_at = if wp.last_updated_epoch_ms > 0 {
                    wp.last_updated_epoch_ms
                } else {
                    now
                };
                tx.execute(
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
                        poster = excluded.poster,
                        backdrop = excluded.backdrop,
                        episode_title = excluded.episode_title,
                        position_ms = excluded.position_ms,
                        duration_ms = excluded.duration_ms,
                        progress_percent = excluded.progress_percent,
                        is_completed = excluded.is_completed,
                        last_updated_epoch_ms = excluded.last_updated_epoch_ms
                    ",
                    params![
                        entry.profile_index,
                        progress_key,
                        wp.content_id,
                        wp.content_type,
                        wp.video_id,
                        wp.title,
                        wp.poster,
                        wp.backdrop,
                        wp.season_number,
                        wp.episode_number,
                        wp.episode_title,
                        wp.position_ms,
                        wp.duration_ms,
                        wp.progress_percent,
                        wp.is_completed as i32,
                        updated_at,
                    ],
                )?;
            }

            restored_count += 1;
        }

        let active_exists: Option<i32> = tx
            .query_row(
                "SELECT profile_index FROM profiles WHERE profile_index = ?1",
                [active_profile_idx],
                |row| row.get(0),
            )
            .optional()?;
        if active_exists.is_some() {
            tx.execute("UPDATE profiles SET is_active = 0", [])?;
            tx.execute(
                "UPDATE profiles SET is_active = 1, updated_at_ms = ?1 WHERE profile_index = ?2",
                params![now, active_profile_idx],
            )?;
        }

        tx.commit()?;
        Ok(restored_count)
    })
    .await
}
