//! Per-profile installed addon persistence with primary-profile inheritance.

use nuvio_core::addon::normalize_manifest_url;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::StorageDatabase;
use crate::error::{StorageError, StorageResult};
use crate::profiles::PRIMARY_PROFILE_INDEX;

/// Installed addon entry scoped to a profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledAddon {
    pub profile_id: i32,
    pub manifest_url: String,
    pub enabled: bool,
    pub sort_order: i32,
}

/// Input payload to install or update an addon entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledAddonInput {
    pub manifest_url: String,
    pub enabled: bool,
    pub sort_order: i32,
}

/// Cached Stremio addon manifest JSON and its last-updated epoch timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedAddonManifest {
    pub manifest_url: String,
    pub manifest_json: String,
    pub updated_at_epoch_ms: i64,
}

/// Async repository for per-profile installed Stremio addons.
#[derive(Debug, Clone)]
pub struct AddonRepository {
    db: StorageDatabase,
}

impl AddonRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    /// Lists installed addons stored directly on `profile_index` without inheritance fallback.
    pub async fn list_profile_addons_raw(
        &self,
        profile_index: i32,
    ) -> StorageResult<Vec<InstalledAddon>> {
        self.db
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, manifest_url, enabled, sort_order
                    FROM installed_addons
                    WHERE profile_id = ?1
                    ORDER BY sort_order ASC, manifest_url ASC
                    ",
                )?;
                let rows = stmt.query_map([profile_index], |row| {
                    Ok(InstalledAddon {
                        profile_id: row.get(0)?,
                        manifest_url: row.get(1)?,
                        enabled: row.get::<_, i64>(2)? != 0,
                        sort_order: row.get(3)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }

    /// Resolves the effective profile ID for reading addons (`1` when `uses_primary_addons = true`).
    pub async fn effective_profile_id(&self, profile_index: i32) -> StorageResult<i32> {
        self.db
            .with_conn(move |conn| resolve_effective_profile_id(conn, profile_index))
            .await
    }

    /// Lists installed addons ordered by `sort_order ASC, manifest_url ASC`.
    /// When `uses_primary_addons = true` on a secondary profile, reads Profile 1's addons.
    pub async fn list_addons(&self, profile_index: i32) -> StorageResult<Vec<InstalledAddon>> {
        self.db
            .with_conn(move |conn| {
                let effective_id = resolve_effective_profile_id(conn, profile_index)?;
                let mut stmt = conn.prepare(
                    "
                    SELECT profile_id, manifest_url, enabled, sort_order
                    FROM installed_addons
                    WHERE profile_id = ?1
                    ORDER BY sort_order ASC, manifest_url ASC
                    ",
                )?;
                let rows = stmt.query_map([effective_id], |row| {
                    Ok(InstalledAddon {
                        profile_id: row.get(0)?,
                        manifest_url: row.get(1)?,
                        enabled: row.get::<_, i64>(2)? != 0,
                        sort_order: row.get(3)?,
                    })
                })?;
                rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
            })
            .await
    }

    /// Installs or updates an addon URL for `profile_index`, normalizing the manifest URL.
    pub async fn upsert_addon(
        &self,
        profile_index: i32,
        input: InstalledAddonInput,
    ) -> StorageResult<InstalledAddon> {
        let normalized = normalize_manifest_url(&input.manifest_url)
            .map_err(|e| StorageError::InvalidInput(e.to_string()))?
            .to_string();

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO installed_addons (profile_id, manifest_url, enabled, sort_order)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(profile_id, manifest_url) DO UPDATE SET
                        enabled = excluded.enabled,
                        sort_order = excluded.sort_order
                    ",
                    params![
                        profile_index,
                        normalized,
                        input.enabled as i32,
                        input.sort_order
                    ],
                )?;
                Ok(InstalledAddon {
                    profile_id: profile_index,
                    manifest_url: normalized,
                    enabled: input.enabled,
                    sort_order: input.sort_order,
                })
            })
            .await
    }

    pub async fn set_addon_enabled(
        &self,
        profile_index: i32,
        manifest_url: &str,
        enabled: bool,
    ) -> StorageResult<bool> {
        let normalized = normalize_manifest_url(manifest_url)
            .map_err(|e| StorageError::InvalidInput(e.to_string()))?
            .to_string();

        self.db
            .with_conn(move |conn| {
                let changed = conn.execute(
                    "
                    UPDATE installed_addons
                    SET enabled = ?1
                    WHERE profile_id = ?2 AND manifest_url = ?3
                    ",
                    params![enabled as i32, profile_index, normalized],
                )?;
                Ok(changed > 0)
            })
            .await
    }

    pub async fn reorder_addons(
        &self,
        profile_index: i32,
        ordered_urls: &[String],
    ) -> StorageResult<()> {
        let normalized_urls: Vec<String> = ordered_urls
            .iter()
            .map(|u| {
                normalize_manifest_url(u)
                    .map(|parsed| parsed.to_string())
                    .map_err(|e| StorageError::InvalidInput(e.to_string()))
            })
            .collect::<StorageResult<Vec<_>>>()?;

        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                for (idx, url) in normalized_urls.iter().enumerate() {
                    tx.execute(
                        "
                        UPDATE installed_addons
                        SET sort_order = ?1
                        WHERE profile_id = ?2 AND manifest_url = ?3
                        ",
                        params![idx as i32, profile_index, url],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }

    pub async fn remove_addon(
        &self,
        profile_index: i32,
        manifest_url: &str,
    ) -> StorageResult<bool> {
        let normalized = normalize_manifest_url(manifest_url)
            .map_err(|e| StorageError::InvalidInput(e.to_string()))?
            .to_string();

        self.db
            .with_conn(move |conn| {
                let deleted = conn.execute(
                    "
                    DELETE FROM installed_addons
                    WHERE profile_id = ?1 AND manifest_url = ?2
                    ",
                    params![profile_index, normalized],
                )?;
                Ok(deleted > 0)
            })
            .await
    }

    /// Atomically replaces all installed addons directly stored on `profile_index`.
    pub async fn replace_profile_addons(
        &self,
        profile_index: i32,
        addons: &[InstalledAddonInput],
    ) -> StorageResult<()> {
        let mut normalized = Vec::with_capacity(addons.len());
        for (idx, addon) in addons.iter().enumerate() {
            let url = normalize_manifest_url(&addon.manifest_url)
                .map_err(|e| StorageError::InvalidInput(e.to_string()))?
                .to_string();
            normalized.push(InstalledAddonInput {
                manifest_url: url,
                enabled: addon.enabled,
                sort_order: if addon.sort_order >= 0 {
                    addon.sort_order
                } else {
                    idx as i32
                },
            });
        }

        self.db
            .with_conn(move |conn| {
                let tx = conn.transaction()?;
                tx.execute(
                    "DELETE FROM installed_addons WHERE profile_id = ?1",
                    [profile_index],
                )?;
                for addon in normalized {
                    tx.execute(
                        "
                        INSERT INTO installed_addons (profile_id, manifest_url, enabled, sort_order)
                        VALUES (?1, ?2, ?3, ?4)
                        ON CONFLICT(profile_id, manifest_url) DO UPDATE SET
                            enabled = excluded.enabled,
                            sort_order = excluded.sort_order
                        ",
                        params![
                            profile_index,
                            addon.manifest_url,
                            addon.enabled as i32,
                            addon.sort_order
                        ],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await
    }

    /// Retrieves a cached addon manifest JSON payload by normalized manifest URL.
    pub async fn get_cached_manifest(
        &self,
        manifest_url: &str,
    ) -> StorageResult<Option<CachedAddonManifest>> {
        let normalized = normalize_manifest_url(manifest_url)
            .map_err(|e| StorageError::InvalidInput(e.to_string()))?
            .to_string();

        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT manifest_url, manifest_json, updated_at_epoch_ms
                    FROM addon_manifest_cache
                    WHERE manifest_url = ?1
                    ",
                    params![normalized],
                    |row| {
                        Ok(CachedAddonManifest {
                            manifest_url: row.get(0)?,
                            manifest_json: row.get(1)?,
                            updated_at_epoch_ms: row.get(2)?,
                        })
                    },
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    /// Inserts or replaces a cached addon manifest JSON payload in SQLite.
    pub async fn upsert_cached_manifest(
        &self,
        manifest_url: &str,
        manifest_json: &str,
        updated_at_epoch_ms: i64,
    ) -> StorageResult<()> {
        let normalized = normalize_manifest_url(manifest_url)
            .map_err(|e| StorageError::InvalidInput(e.to_string()))?
            .to_string();
        let json = manifest_json.to_string();

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO addon_manifest_cache (
                        manifest_url, manifest_json, updated_at_epoch_ms
                    ) VALUES (?1, ?2, ?3)
                    ON CONFLICT(manifest_url) DO UPDATE SET
                        manifest_json = excluded.manifest_json,
                        updated_at_epoch_ms = excluded.updated_at_epoch_ms
                    ",
                    params![normalized, json, updated_at_epoch_ms],
                )?;
                Ok(())
            })
            .await
    }
}

fn resolve_effective_profile_id(
    conn: &rusqlite::Connection,
    profile_index: i32,
) -> StorageResult<i32> {
    if profile_index == PRIMARY_PROFILE_INDEX {
        return Ok(PRIMARY_PROFILE_INDEX);
    }
    let uses_primary: Option<i64> = conn
        .query_row(
            "SELECT uses_primary_addons FROM profiles WHERE profile_index = ?1",
            [profile_index],
            |row| row.get(0),
        )
        .optional()?;

    match uses_primary {
        Some(1) => Ok(PRIMARY_PROFILE_INDEX),
        Some(_) => Ok(profile_index),
        None => Err(StorageError::NotFound(format!(
            "profile {profile_index} does not exist"
        ))),
    }
}
