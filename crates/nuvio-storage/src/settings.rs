//! Per-profile JSON settings (`player_settings`, `trakt_account`) and per-content `track_preferences`.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use nuvio_player::{
    clamp_subtitle_delay, AspectMode, GraphicsProfile, HwdecMode, SubtitleStyle,
};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::{now_epoch_ms, StorageDatabase};
use crate::error::{StorageError, StorageResult};

const PLAYER_SETTINGS_NAMESPACE: &str = "player_settings";
pub(crate) const TYPED_PLAYER_SETTINGS_NAMESPACE: &str = "player_settings_typed";
const TRAKT_ACCOUNT_NAMESPACE: &str = "trakt_account";
const DPAPI_V1_PREFIX: &str = "dpapi:v1:";

/// Platform-supplied encryption hook for sensitive credentials persisted in SQLite
/// (e.g., Android Keystore via JNI on Android).
pub trait SecretCipher: Send + Sync {
    /// Encrypts `plaintext` into a self-describing storage string (e.g., with a version prefix).
    fn protect(&self, plaintext: &str) -> StorageResult<String>;
    /// Attempts to decrypt `stored`. Returns `Ok(Some(plaintext))` if this cipher owns the
    /// format, `Ok(None)` if unrecognized (e.g., legacy plaintext to migrate), or `Err` on failure.
    fn unprotect(&self, stored: &str) -> StorageResult<Option<String>>;
}

fn secret_cipher_slot() -> &'static RwLock<Option<Arc<dyn SecretCipher>>> {
    static CIPHER: OnceLock<RwLock<Option<Arc<dyn SecretCipher>>>> = OnceLock::new();
    CIPHER.get_or_init(|| RwLock::new(None))
}

/// Installs a platform-specific [`SecretCipher`] used to protect stored Trakt tokens.
///
/// When unset, Windows defaults to DPAPI (`dpapi:v1:`) and other platforms pass through
/// plaintext so existing callers and tests remain unchanged.
pub fn set_secret_cipher(cipher: Arc<dyn SecretCipher>) {
    if let Ok(mut guard) = secret_cipher_slot().write() {
        *guard = Some(cipher);
    }
}

fn current_secret_cipher() -> Option<Arc<dyn SecretCipher>> {
    secret_cipher_slot()
        .read()
        .ok()
        .and_then(|guard| guard.clone())
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn decode_hex(hex: &str) -> StorageResult<Vec<u8>> {
    let clean = hex.trim();
    if !clean.len().is_multiple_of(2) {
        return Err(StorageError::InvalidInput(
            "invalid DPAPI hex payload length".into(),
        ));
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let pair = std::str::from_utf8(&bytes[i..i + 2])
            .map_err(|e| StorageError::InvalidInput(format!("invalid DPAPI hex UTF-8: {e}")))?;
        let val = u8::from_str_radix(pair, 16)
            .map_err(|e| StorageError::InvalidInput(format!("invalid DPAPI hex byte: {e}")))?;
        out.push(val);
    }
    Ok(out)
}

#[cfg(target_os = "windows")]
mod dpapi {
    use std::ffi::c_void;
    use std::ptr;

    use crate::error::{StorageError, StorageResult};

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[repr(C)]
    struct CryptIntegerBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const CryptIntegerBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const CryptIntegerBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut CryptIntegerBlob,
        ) -> i32;

        fn CryptUnprotectData(
            p_data_in: *const CryptIntegerBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const CryptIntegerBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut CryptIntegerBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    pub(super) fn protect(plaintext: &[u8]) -> StorageResult<Vec<u8>> {
        let len_u32 = u32::try_from(plaintext.len())
            .map_err(|_| StorageError::InvalidInput("secret payload too large".into()))?;
        let data_in = CryptIntegerBlob {
            cb_data: len_u32,
            pb_data: plaintext.as_ptr() as *mut u8,
        };
        let mut data_out = CryptIntegerBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `data_in` points to valid `plaintext` bytes for `len_u32`; `data_out` receives DPAPI buffer freed via `LocalFree`.
        let ok = unsafe {
            CryptProtectData(
                &data_in,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        // SAFETY: `data_out.pb_data` was allocated by `CryptProtectData` with `cb_data` bytes.
        let result = if data_out.pb_data.is_null() {
            Vec::new()
        } else {
            unsafe {
                let slice =
                    std::slice::from_raw_parts(data_out.pb_data, data_out.cb_data as usize);
                let out = slice.to_vec();
                LocalFree(data_out.pb_data.cast());
                out
            }
        };
        Ok(result)
    }

    pub(super) fn unprotect(ciphertext: &[u8]) -> StorageResult<Vec<u8>> {
        let len_u32 = u32::try_from(ciphertext.len())
            .map_err(|_| StorageError::InvalidInput("encrypted payload too large".into()))?;
        let data_in = CryptIntegerBlob {
            cb_data: len_u32,
            pb_data: ciphertext.as_ptr() as *mut u8,
        };
        let mut data_out = CryptIntegerBlob {
            cb_data: 0,
            pb_data: ptr::null_mut(),
        };

        // SAFETY: `data_in` points to valid `ciphertext` bytes; `data_out` receives plaintext buffer freed via `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &data_in,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut data_out,
            )
        };
        if ok == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        // SAFETY: `data_out.pb_data` was allocated by `CryptUnprotectData` with `cb_data` bytes.
        let result = if data_out.pb_data.is_null() {
            Vec::new()
        } else {
            unsafe {
                let slice =
                    std::slice::from_raw_parts(data_out.pb_data, data_out.cb_data as usize);
                let out = slice.to_vec();
                LocalFree(data_out.pb_data.cast());
                out
            }
        };
        Ok(result)
    }
}

fn protect_secret_field_with(
    value: &str,
    cipher: Option<&dyn SecretCipher>,
) -> StorageResult<String> {
    if value.is_empty() || value.starts_with(DPAPI_V1_PREFIX) {
        return Ok(value.to_string());
    }
    if let Some(c) = cipher {
        return c.protect(value);
    }
    #[cfg(target_os = "windows")]
    {
        let encrypted = dpapi::protect(value.as_bytes())?;
        Ok(format!("{DPAPI_V1_PREFIX}{}", encode_hex_lower(&encrypted)))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = encode_hex_lower;
        Ok(value.to_string())
    }
}

fn unprotect_secret_field_with(
    value: &str,
    cipher: Option<&dyn SecretCipher>,
) -> StorageResult<(String, bool)> {
    if value.is_empty() {
        return Ok((String::new(), false));
    }
    if let Some(hex_body) = value.strip_prefix(DPAPI_V1_PREFIX) {
        if hex_body.trim().is_empty() {
            return Ok((String::new(), false));
        }
        let cipher_bytes = decode_hex(hex_body)?;
        #[cfg(target_os = "windows")]
        {
            let plain_bytes = dpapi::unprotect(&cipher_bytes)?;
            let plain = String::from_utf8(plain_bytes).map_err(|e| {
                StorageError::InvalidInput(format!("decrypted DPAPI secret is not UTF-8: {e}"))
            })?;
            return Ok((plain, false));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = cipher_bytes;
            return Err(StorageError::InvalidInput(
                "DPAPI-encrypted secret cannot be decrypted on non-Windows host".into(),
            ));
        }
    }
    if let Some(c) = cipher {
        if let Some(plain) = c.unprotect(value)? {
            return Ok((plain, false));
        }
        // Unrecognized format (e.g., legacy plaintext): return value and flag migration.
        return Ok((value.to_string(), true));
    }
    // Legacy plaintext stored in nuvio.db: return value and flag for transparent DPAPI migration.
    Ok((value.to_string(), cfg!(target_os = "windows")))
}

fn protect_secret_field(value: &str) -> StorageResult<String> {
    let cipher = current_secret_cipher();
    protect_secret_field_with(value, cipher.as_deref())
}

fn unprotect_secret_field(value: &str) -> StorageResult<(String, bool)> {
    let cipher = current_secret_cipher();
    unprotect_secret_field_with(value, cipher.as_deref())
}

fn protect_trakt_account(account: &TraktAccountState) -> StorageResult<TraktAccountState> {
    Ok(TraktAccountState {
        client_id: account.client_id.clone(),
        client_secret: protect_secret_field(&account.client_secret)?,
        access_token: protect_secret_field(&account.access_token)?,
        refresh_token: protect_secret_field(&account.refresh_token)?,
        expires_at_epoch_sec: account.expires_at_epoch_sec,
        connected: account.connected,
    })
}

fn unprotect_trakt_account(account: &TraktAccountState) -> StorageResult<(TraktAccountState, bool)> {
    let (client_secret, m1) = unprotect_secret_field(&account.client_secret)?;
    let (access_token, m2) = unprotect_secret_field(&account.access_token)?;
    let (refresh_token, m3) = unprotect_secret_field(&account.refresh_token)?;
    Ok((
        TraktAccountState {
            client_id: account.client_id.clone(),
            client_secret,
            access_token,
            refresh_token,
            expires_at_epoch_sec: account.expires_at_epoch_sec,
            connected: account.connected,
        },
        m1 || m2 || m3,
    ))
}

/// Typed per-profile playback, subtitle, auto-skip, catalog visibility, GPU, and P2P settings.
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
    pub hidden_home_catalogs: Vec<String>,
    pub custom_home_catalog_order: Vec<String>,
    pub graphics_profile: GraphicsProfile,
    pub hwdec_mode: HwdecMode,
    pub ambient_screensaver_enabled: bool,
    pub blur_unwatched_episodes: bool,
    pub map_dv7_to_hevc: bool,
    pub nvidia_rtx_super_resolution_enabled: bool,
    pub nvidia_rtx_hdr_enabled: bool,
    pub auto_select_enabled: bool,
    pub auto_select_max_resolution: String,
    pub auto_select_prefer_cached: bool,
    pub auto_select_exclude_dv: bool,
    pub auto_select_exclude_hdr: bool,
    pub auto_select_max_size_gb: Option<f64>,
    pub external_player_preset: String,
    pub external_player_path: Option<String>,
    pub discover_last_type: Option<String>,
    pub discover_last_catalog_key: Option<String>,
    pub discover_last_genre: Option<String>,
    pub discord_rpc_enabled: bool,
    pub discord_client_id: Option<String>,
    pub watch_party_relay_url: Option<String>,
    pub watch_party_nickname: Option<String>,
    pub hover_preview_mode: String,
    pub hover_preview_sound: bool,
    pub instant_play_mode: bool,
    pub smart_rewind_subtitles: bool,
    pub ambient_tint_enabled: bool,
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
            hidden_home_catalogs: Vec::new(),
            custom_home_catalog_order: Vec::new(),
            graphics_profile: GraphicsProfile::LowMemory,
            hwdec_mode: HwdecMode::AutoSafe,
            ambient_screensaver_enabled: true,
            blur_unwatched_episodes: false,
            map_dv7_to_hevc: false,
            nvidia_rtx_super_resolution_enabled: false,
            nvidia_rtx_hdr_enabled: false,
            auto_select_enabled: false,
            auto_select_max_resolution: "any".to_string(),
            auto_select_prefer_cached: true,
            auto_select_exclude_dv: false,
            auto_select_exclude_hdr: false,
            auto_select_max_size_gb: None,
            external_player_preset: "none".to_string(),
            external_player_path: None,
            discover_last_type: None,
            discover_last_catalog_key: None,
            discover_last_genre: None,
            discord_rpc_enabled: false,
            discord_client_id: None,
            watch_party_relay_url: None,
            watch_party_nickname: None,
            hover_preview_mode: "fast".to_string(),
            hover_preview_sound: false,
            instant_play_mode: false,
            smart_rewind_subtitles: true,
            ambient_tint_enabled: true,
        }
    }
}

/// Per-show audio & subtitle language preference persisted in `content_track_prefs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentTrackPref {
    pub profile_id: i32,
    pub content_id: String,
    pub audio_lang: Option<String>,
    pub sub_lang: Option<String>,
    pub sub_disabled: bool,
    pub updated_at_epoch_ms: i64,
}

/// Input payload for upserting a per-show audio/subtitle language preference.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UpsertContentTrackPref {
    pub content_id: String,
    pub audio_lang: Option<String>,
    pub sub_lang: Option<String>,
    pub sub_disabled: bool,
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
        self.db
            .with_conn(move |conn| {
                let raw: Option<String> = conn
                    .query_row(
                        "
                        SELECT payload_json
                        FROM profile_settings
                        WHERE profile_id = ?1 AND namespace = ?2
                        ",
                        params![profile_index, TRAKT_ACCOUNT_NAMESPACE],
                        |row| row.get(0),
                    )
                    .optional()?;

                let Some(json) = raw else {
                    return Ok(TraktAccountState::default());
                };

                let stored: TraktAccountState = serde_json::from_str(&json)?;
                let (plain, needs_migration) = unprotect_trakt_account(&stored)?;

                if needs_migration {
                    let protected = protect_trakt_account(&plain)?;
                    let updated_json = serde_json::to_string(&protected)?;
                    let now = now_epoch_ms();
                    conn.execute(
                        "
                        INSERT INTO profile_settings (profile_id, namespace, payload_json, updated_at_ms)
                        VALUES (?1, ?2, ?3, ?4)
                        ON CONFLICT(profile_id, namespace) DO UPDATE SET
                            payload_json = excluded.payload_json,
                            updated_at_ms = excluded.updated_at_ms
                        ",
                        params![profile_index, TRAKT_ACCOUNT_NAMESPACE, updated_json, now],
                    )?;
                }

                Ok(plain)
            })
            .await
    }

    pub async fn save_trakt_account(
        &self,
        profile_index: i32,
        account: &TraktAccountState,
    ) -> StorageResult<()> {
        let account_owned = account.clone();
        self.db
            .with_conn(move |conn| {
                let protected = protect_trakt_account(&account_owned)?;
                let json = serde_json::to_string(&protected)?;
                let now = now_epoch_ms();
                conn.execute(
                    "
                    INSERT INTO profile_settings (profile_id, namespace, payload_json, updated_at_ms)
                    VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT(profile_id, namespace) DO UPDATE SET
                        payload_json = excluded.payload_json,
                        updated_at_ms = excluded.updated_at_ms
                    ",
                    params![profile_index, TRAKT_ACCOUNT_NAMESPACE, json, now],
                )?;
                Ok(())
            })
            .await
    }

    pub async fn clear_trakt_account(&self, profile_index: i32) -> StorageResult<()> {
        let current = match self.get_trakt_account(profile_index).await {
            Ok(acc) => acc,
            Err(err) => {
                tracing::warn!(
                    profile_index,
                    error = %err,
                    "Failed to read existing Trakt account while clearing; resetting credentials"
                );
                TraktAccountState::default()
            }
        };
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

    pub async fn get_content_track_pref(
        &self,
        profile_index: i32,
        content_id: &str,
    ) -> StorageResult<Option<ContentTrackPref>> {
        let cid = content_id.trim().to_string();
        if cid.is_empty() {
            return Ok(None);
        }
        self.db
            .with_conn(move |conn| {
                conn.query_row(
                    "
                    SELECT profile_id, content_id, audio_lang, sub_lang, sub_disabled, updated_at_epoch_ms
                    FROM content_track_prefs
                    WHERE profile_id = ?1 AND content_id = ?2
                    ",
                    params![profile_index, cid],
                    |row| {
                        let sub_disabled_int: i64 = row.get(4)?;
                        Ok(ContentTrackPref {
                            profile_id: row.get(0)?,
                            content_id: row.get(1)?,
                            audio_lang: row.get(2)?,
                            sub_lang: row.get(3)?,
                            sub_disabled: sub_disabled_int != 0,
                            updated_at_epoch_ms: row.get(5)?,
                        })
                    },
                )
                .optional()
                .map_err(Into::into)
            })
            .await
    }

    pub async fn set_content_track_pref(
        &self,
        profile_index: i32,
        input: &UpsertContentTrackPref,
    ) -> StorageResult<ContentTrackPref> {
        let cid = input.content_id.trim().to_string();
        if cid.is_empty() {
            return Err(StorageError::InvalidInput(
                "content_id must not be empty".to_string(),
            ));
        }
        let audio_lang = input
            .audio_lang
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let sub_lang = input
            .sub_lang
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let sub_disabled = input.sub_disabled;
        let now = now_epoch_ms();

        let record = ContentTrackPref {
            profile_id: profile_index,
            content_id: cid.clone(),
            audio_lang: audio_lang.clone(),
            sub_lang: sub_lang.clone(),
            sub_disabled,
            updated_at_epoch_ms: now,
        };

        self.db
            .with_conn(move |conn| {
                conn.execute(
                    "
                    INSERT INTO content_track_prefs (
                        profile_id, content_id, audio_lang, sub_lang, sub_disabled, updated_at_epoch_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT(profile_id, content_id) DO UPDATE SET
                        audio_lang = excluded.audio_lang,
                        sub_lang = excluded.sub_lang,
                        sub_disabled = excluded.sub_disabled,
                        updated_at_epoch_ms = excluded.updated_at_epoch_ms
                    ",
                    params![
                        profile_index,
                        cid,
                        audio_lang,
                        sub_lang,
                        if sub_disabled { 1_i64 } else { 0_i64 },
                        now,
                    ],
                )?;
                Ok(())
            })
            .await?;

        Ok(record)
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

    pub(crate) async fn save_namespaced_json<T>(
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

#[cfg(test)]
mod secret_cipher_tests {
    use super::*;

    struct PrefixTestCipher;

    impl SecretCipher for PrefixTestCipher {
        fn protect(&self, plaintext: &str) -> StorageResult<String> {
            Ok(format!("test:v1:{plaintext}"))
        }

        fn unprotect(&self, stored: &str) -> StorageResult<Option<String>> {
            Ok(stored.strip_prefix("test:v1:").map(ToString::to_string))
        }
    }

    #[test]
    fn custom_secret_cipher_protects_unprotects_and_flags_legacy_migration() {
        let cipher = PrefixTestCipher;
        let protected = protect_secret_field_with("secret-token", Some(&cipher)).unwrap();
        assert_eq!(protected, "test:v1:secret-token");

        let (plain, needs_migration) =
            unprotect_secret_field_with(&protected, Some(&cipher)).unwrap();
        assert_eq!(plain, "secret-token");
        assert!(!needs_migration);

        let (legacy, needs_mig) =
            unprotect_secret_field_with("legacy-plain", Some(&cipher)).unwrap();
        assert_eq!(legacy, "legacy-plain");
        assert!(needs_mig);
    }
}
