//! Per-profile JSON settings (`player_settings`) and per-content `track_preferences`.

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::StorageResult;

const PLAYER_SETTINGS_NAMESPACE: &str = "player_settings";

/// Per-profile playback, subtitle, skip-intro, and auto-play settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSettingsPayload {
    pub resize_mode: String,
    pub preferred_audio_language: Option<String>,
    pub secondary_preferred_audio_language: Option<String>,
    pub preferred_subtitle_language: Option<String>,
    pub secondary_preferred_subtitle_language: Option<String>,
    pub subtitle_font_size_sp: i32,
    pub subtitle_bold: bool,
    pub subtitle_text_color: String,
    pub subtitle_background_color: String,
    pub subtitle_outline_color: String,
    pub subtitle_outline_enabled: bool,
    pub subtitle_bottom_offset: i32,
    pub subtitle_strip_sdh: bool,
    pub skip_intro_enabled: bool,
    pub auto_skip_segment_types: Vec<String>,
    pub stream_auto_play_mode: String,
    pub stream_auto_play_next_episode_enabled: bool,
    pub hold_to_speed_enabled: bool,
    pub hold_to_speed_value: f64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for PlayerSettingsPayload {
    fn default() -> Self {
        Self {
            resize_mode: "Fit".to_string(),
            preferred_audio_language: None,
            secondary_preferred_audio_language: None,
            preferred_subtitle_language: None,
            secondary_preferred_subtitle_language: None,
            subtitle_font_size_sp: 18,
            subtitle_bold: false,
            subtitle_text_color: "#FFFFFFFF".to_string(),
            subtitle_background_color: "#00000000".to_string(),
            subtitle_outline_color: "#FF000000".to_string(),
            subtitle_outline_enabled: true,
            subtitle_bottom_offset: 20,
            subtitle_strip_sdh: false,
            skip_intro_enabled: true,
            auto_skip_segment_types: Vec::new(),
            stream_auto_play_mode: "MANUAL".to_string(),
            stream_auto_play_next_episode_enabled: true,
            hold_to_speed_enabled: true,
            hold_to_speed_value: 2.0,
            extra: BTreeMap::new(),
        }
    }
}

/// Per-content audio/subtitle track memory and delay offsets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackPreferencePayload {
    pub subtitle_type: Option<String>,
    pub subtitle_language: Option<String>,
    pub subtitle_name: Option<String>,
    pub subtitle_track_id: Option<i64>,
    pub addon_subtitle_id: Option<String>,
    pub addon_subtitle_url: Option<String>,
    pub audio_language: Option<String>,
    pub audio_name: Option<String>,
    pub audio_track_id: Option<i64>,
    pub subtitle_delay_ms: i64,
    pub audio_delay_ms: i64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

/// Async repository for profile-scoped player settings and per-content track preferences.
#[derive(Debug, Clone)]
pub struct SettingsRepository {
    db: StorageDatabase,
}

impl SettingsRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    pub async fn get_player_settings(
        &self,
        profile_index: i32,
    ) -> StorageResult<PlayerSettingsPayload> {
        self.db
            .with_conn(move |conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "
                        SELECT payload_json
                        FROM profile_settings
                        WHERE profile_id = ?1 AND namespace = ?2
                        ",
                        params![profile_index, PLAYER_SETTINGS_NAMESPACE],
                        |row| row.get(0),
                    )
                    .optional()?;

                match raw {
                    Some(json) => Ok(serde_json::from_str(&json)?),
                    None => Ok(PlayerSettingsPayload::default()),
                }
            })
            .await
    }

    pub async fn save_player_settings(
        &self,
        profile_index: i32,
        settings: &PlayerSettingsPayload,
    ) -> StorageResult<()> {
        let json = serde_json::to_string(settings)?;
        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO profile_settings (profile_id, namespace, payload_json, updated_at_ms)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(profile_id, namespace) DO UPDATE SET
                        payload_json = excluded.payload_json,
                        updated_at_ms = excluded.updated_at_ms
                    ",
                    params![profile_index, PLAYER_SETTINGS_NAMESPACE, json, now],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn get_track_preference(
        &self,
        profile_index: i32,
        content_id: &str,
    ) -> StorageResult<Option<TrackPreferencePayload>> {
        let cid = content_id.trim().to_string();
        self.db
            .with_conn(move |conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "
                        SELECT payload_json
                        FROM track_preferences
                        WHERE profile_id = ?1 AND content_id = ?2
                        ",
                        params![profile_index, cid],
                        |row| row.get(0),
                    )
                    .optional()?;

                match raw {
                    Some(json) => Ok(Some(serde_json::from_str(&json)?)),
                    None => Ok(None),
                }
            })
            .await
    }

    pub async fn save_track_preference(
        &self,
        profile_index: i32,
        content_id: &str,
        pref: &TrackPreferencePayload,
    ) -> StorageResult<()> {
        let cid = content_id.trim().to_string();
        let json = serde_json::to_string(pref)?;
        let now = now_epoch_ms();
        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO track_preferences (profile_id, content_id, payload_json, updated_at_ms)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(profile_id, content_id) DO UPDATE SET
                        payload_json = excluded.payload_json,
                        updated_at_ms = excluded.updated_at_ms
                    ",
                    params![profile_index, cid, json, now],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn delete_track_preference(
        &self,
        profile_index: i32,
        content_id: &str,
    ) -> StorageResult<bool> {
        let cid = content_id.trim().to_string();
        self.db
            .with_conn(move |conn| {
                let deleted = conn.execute(
                    "DELETE FROM track_preferences WHERE profile_id = ?1 AND content_id = ?2",
                    params![profile_index, cid],
                )?;
                Ok(deleted > 0)
            })
            .await
    }
}
