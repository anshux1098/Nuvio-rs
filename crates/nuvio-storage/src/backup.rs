//! Versioned JSON backup export/import for profiles, addons, catalog preferences, and settings.
//!
//! Security guardrail: DPAPI-encrypted Trakt credentials/tokens are NEVER exported or overwritten.

use serde::{Deserialize, Serialize};

use crate::addons::{AddonRepository, InstalledAddonInput};
use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};
use crate::profiles::{
    CreateProfileInput, ProfileRepository, UpdateProfileInput, MAX_PROFILES, PRIMARY_PROFILE_INDEX,
};
use crate::settings::{PlayerSettings, SettingsRepository};

pub const NUVIO_BACKUP_VERSION: u32 = 1;

/// Non-secret profile backup entry including owned addons and non-secret player/catalog settings.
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
}

/// Top-level versioned backup JSON document (strictly excludes Trakt secrets/tokens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NuvioBackupPayload {
    pub version: u32,
    pub exported_at_epoch_ms: i64,
    pub profiles: Vec<BackupProfileEntry>,
}

/// Exports profiles, installed addons (with `sort_order`), catalog visibility/order preferences,
/// and non-secret playback/subtitle settings. Explicitly excludes Trakt tokens and secrets.
pub async fn export_backup(db: &StorageDatabase) -> StorageResult<NuvioBackupPayload> {
    let profile_repo = ProfileRepository::new(db.clone());
    let addon_repo = AddonRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());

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

    for entry in &payload.profiles {
        if !(PRIMARY_PROFILE_INDEX..=MAX_PROFILES).contains(&entry.profile_index) {
            return Err(StorageError::InvalidInput(format!(
                "invalid backup profile_index {} (must be 1..={MAX_PROFILES})",
                entry.profile_index
            )));
        }
        if entry.name.trim().is_empty() {
            return Err(StorageError::InvalidInput(format!(
                "profile {} in backup has empty name",
                entry.profile_index
            )));
        }
    }

    let profile_repo = ProfileRepository::new(db.clone());
    let addon_repo = AddonRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());

    let mut active_profile_idx = PRIMARY_PROFILE_INDEX;
    let mut restored_count = 0usize;

    for entry in &payload.profiles {
        if entry.is_active {
            active_profile_idx = entry.profile_index;
        }

        if profile_repo
            .get_profile(entry.profile_index)
            .await?
            .is_some()
        {
            profile_repo
                .update_profile(
                    entry.profile_index,
                    UpdateProfileInput {
                        name: Some(entry.name.clone()),
                        avatar_color_hex: Some(entry.avatar_color_hex.clone()),
                        avatar_id: Some(entry.avatar_id.clone()),
                        avatar_url: Some(entry.avatar_url.clone()),
                        uses_primary_addons: Some(entry.uses_primary_addons),
                        pin_enabled: Some(entry.pin_enabled),
                    },
                )
                .await?;
        } else {
            profile_repo
                .create_profile(CreateProfileInput {
                    profile_index: Some(entry.profile_index),
                    name: entry.name.clone(),
                    avatar_color_hex: Some(entry.avatar_color_hex.clone()),
                    avatar_id: entry.avatar_id.clone(),
                    avatar_url: entry.avatar_url.clone(),
                    uses_primary_addons: entry.uses_primary_addons,
                    pin_enabled: entry.pin_enabled,
                })
                .await?;
        }

        addon_repo
            .replace_profile_addons(entry.profile_index, &entry.addons)
            .await?;
        settings_repo
            .save_typed_player_settings(entry.profile_index, &entry.settings)
            .await?;
        restored_count += 1;
    }

    if profile_repo
        .get_profile(active_profile_idx)
        .await?
        .is_some()
    {
        profile_repo.set_active_profile(active_profile_idx).await?;
    }

    Ok(restored_count)
}
