//! Per-profile JSON settings (`player_settings`, `trakt_account`) and per-content `track_preferences`.

use std::collections::BTreeMap;

use nuvio_player::{clamp_subtitle_delay, AspectMode, SubtitleStyle};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::StorageResult;

const PLAYER_SETTINGS_NAMESPACE: &str = "player_settings";
const TYPED_PLAYER_SETTINGS_NAMESPACE: &str = "player_settings_typed";
const TRAKT_ACCOUNT_NAMESPACE: &str = "trakt_account";

/// Typed per-profile playback, subtitle, auto-skip, and P2P settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerSettings {
    pub default_aspect_mode: AspectMode,
    pub preferred_audio_lang: Option<String>,
    pub preferred_subtitle_lang: Option<String>,
    pub subtitle_style: SubtitleStyle,
    pub skip_intro_enabled: bool,
    pub auto_skip_types: Vec<String>,
    pub p2p_enabled: bool,
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            default_aspect_mode: AspectMode::Fit,
            preferred_audio_lang: None,
            preferred_subtitle_lang: None,
            subtitle_style: SubtitleStyle::default(),
            skip_intro_enabled: true,
            auto_skip_types: Vec::new(),
            p2p_enabled: true,
        }
    }
}

/// Subtitle source mode remembered per content item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleMode {
    #[default]
    Internal,
    Addon,
    Disabled,
}

/// Typed per-content audio/subtitle track memory and subtitle delay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackPreference {
    pub content_id: String,
    pub audio_track_id: Option<i64>,
    pub audio_lang: Option<String>,
    pub subtitle_mode: SubtitleMode,
    pub subtitle_track_id: Option<i64>,
    pub subtitle_lang: Option<String>,
    pub addon_subtitle_url: Option<String>,
    pub subtitle_delay_sec: f64,
}

impl Default for TrackPreference {
    fn default() -> Self {
        Self {
            content_id: String::new(),
            audio_track_id: None,
            audio_lang: None,
            subtitle_mode: SubtitleMode::Internal,
            subtitle_track_id: None,
            subtitle_lang: None,
            addon_subtitle_url: None,
            subtitle_delay_sec: 0.0,
        }
    }
}

/// Per-profile Trakt OAuth credentials and token state.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TraktAccountState {
    pub client_id: String,
    pub client_secret: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_epoch_sec: i64,
    pub connected: bool,
}

/// Per-profile playback, subtitle, skip-intro, and auto-play settings (raw/extensible).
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

/// Per-content audio/subtitle track memory and delay offsets (raw/extensible).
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

/// Async repository for profile-scoped settings, track preferences, and Trakt tokens.
#[derive(Debug, Clone)]
pub struct SettingsRepository {
    db: StorageDatabase,
}

impl SettingsRepository {
    pub fn new(db: StorageDatabase) -> Self {
        Self { db }
    }

    pub async fn get_typed_player_settings(
        &self,
        profile_index: i32,
    ) -> StorageResult<PlayerSettings> {
        self.get_namespaced_json(profile_index, TYPED_PLAYER_SETTINGS_NAMESPACE)
            .await
            .map(Option::unwrap_or_default)
    }

    pub async fn save_typed_player_settings(
        &self,
        profile_index: i32,
        settings: &PlayerSettings,
    ) -> StorageResult<()> {
        self.save_namespaced_json(profile_index, TYPED_PLAYER_SETTINGS_NAMESPACE, settings)
            .await
    }

    pub async fn get_trakt_account(
        &self,
        profile_index: i32,
    ) -> StorageResult<TraktAccountState> {
        self.get_namespaced_json(profile_index, TRAKT_ACCOUNT_NAMESPACE)
            .await
            .map(Option::unwrap_or_default)
    }

    pub async fn save_trakt_account(
        &self,
        profile_index: i32,
        account: &TraktAccountState,
    ) -> StorageResult<()> {
        self.save_namespaced_json(profile_index, TRAKT_ACCOUNT_NAMESPACE, account)
            .await
    }

    pub async fn clear_trakt_account(&self, profile_index: i32) -> StorageResult<()> {
        let current = self.get_trakt_account(profile_index).await?;
        let cleared = TraktAccountState {
            client_id: current.client_id,
            client_secret: current.client_secret,
            access_token: String::new(),
            refresh_token: String::new(),
            expires_at_epoch_sec: 0,
            connected: false,
        };
        self.save_trakt_account(profile_index, &cleared).await
    }

    pub async fn get_typed_track_preference(
        &self,
        profile_index: i32,
        content_id: &str,
    ) -> StorageResult<Option<TrackPreference>> {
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
                    Some(json) => {
                        let mut pref: TrackPreference = serde_json::from_str(&json)?;
                        if pref.content_id.is_empty() {
                            pref.content_id = cid;
                        }
                        pref.subtitle_delay_sec = clamp_subtitle_delay(pref.subtitle_delay_sec);
                        Ok(Some(pref))
                    }
                    None => Ok(None),
                }
            })
            .await
    }

    pub async fn save_typed_track_preference(
        &self,
        profile_index: i32,
        pref: &TrackPreference,
    ) -> StorageResult<()> {
        let mut normalized = pref.clone();
        normalized.content_id = normalized.content_id.trim().to_string();
        normalized.subtitle_delay_sec = clamp_subtitle_delay(normalized.subtitle_delay_sec);
        let cid = normalized.content_id.clone();
        let json = serde_json::to_string(&normalized)?;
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

    pub async fn get_player_settings(
        &self,
        profile_index: i32,
    ) -> StorageResult<PlayerSettingsPayload> {
        self.get_namespaced_json(profile_index, PLAYER_SETTINGS_NAMESPACE)
            .await
            .map(Option::unwrap_or_default)
    }

    pub async fn save_player_settings(
        &self,
        profile_index: i32,
        settings: &PlayerSettingsPayload,
    ) -> StorageResult<()> {
        self.save_namespaced_json(profile_index, PLAYER_SETTINGS_NAMESPACE, settings)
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

    async fn get_namespaced_json<T>(
        &self,
        profile_index: i32,
        namespace: &'static str,
    ) -> StorageResult<Option<T>>
    where
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        self.db
            .with_conn(move |conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "
                        SELECT payload_json
                        FROM profile_settings
                        WHERE profile_id = ?1 AND namespace = ?2
                        ",
                        params![profile_index, namespace],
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

    async fn save_namespaced_json<T>(
        &self,
        profile_index: i32,
        namespace: &'static str,
        value: &T,
    ) -> StorageResult<()>
    where
        T: Serialize,
    {
        let json = serde_json::to_string(value)?;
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
                    params![profile_index, namespace, json, now],
                )?;
                Ok(())
            })
            .await
    }
}
