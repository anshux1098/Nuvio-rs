//! Persistent local SQLite storage for profiles, addons, watch progress, library, settings, and image cache.
//!
//! All database operations run off caller threads via Tokio `spawn_blocking`.

pub mod addons;
pub mod backup;
pub mod cache_index;
pub mod db;
pub mod downloads;
pub mod error;
pub mod image_cache;
pub mod library;
pub mod profiles;
pub mod settings;
pub mod watch_progress;

#[cfg(test)]
mod tests;

pub use addons::{AddonRepository, CachedAddonManifest, InstalledAddon, InstalledAddonInput};
pub use backup::{
    export_backup, import_backup, BackupProfileEntry, NuvioBackupPayload, NUVIO_BACKUP_VERSION,
};
pub use cache_index::{
    CachedStreamLink, LocalSearchEntry, LocalSearchRepository, StreamLinkCacheRepository,
    UpsertCachedStreamLink, STREAM_LINK_CACHE_TTL_MS,
};
pub use db::{StorageDatabase, CURRENT_SCHEMA_VERSION};
pub use downloads::{
    CreateOfflineDownloadInput, DownloadsRepository, OfflineDownloadRecord,
    DOWNLOAD_STATUS_COMPLETED, DOWNLOAD_STATUS_DOWNLOADING, DOWNLOAD_STATUS_FAILED,
    DOWNLOAD_STATUS_PAUSED, DOWNLOAD_STATUS_QUEUED,
};
pub use error::{StorageError, StorageResult};
pub use image_cache::{CachedImageEntry, ImageCacheEntryInput, ImageCacheRepository};
pub use library::{build_library_key, LibraryItem, LibraryItemInput, LibraryRepository};
pub use profiles::{
    CreateProfileInput, ProfileRecord, ProfileRepository, UpdateProfileInput, MAX_PROFILES,
    PRIMARY_PROFILE_INDEX,
};
pub use settings::{
    set_secret_cipher, ContentTrackPref, PlayerSettings, PlayerSettingsPayload, SecretCipher,
    SettingsRepository, SubtitleMode, TrackPreference, TrackPreferencePayload, TraktAccountState,
    UpsertContentTrackPref,
};
pub use watch_progress::{
    build_progress_key, compute_completion, should_store_progress, MarkWatchedInput,
    UpsertWatchProgress, WatchProgressEntry, WatchProgressRepository, COMPLETION_PERCENT_THRESHOLD,
    MIN_STORED_POSITION_MS, PLACEHOLDER_MAX_DURATION_MS,
};
