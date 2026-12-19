//! SQLite database handle, WAL setup, and `PRAGMA user_version` migrations.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::{StorageError, StorageResult};

pub const CURRENT_SCHEMA_VERSION: i32 = 5;

pub(crate) fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Async handle to the local SQLite database.
///
/// All blocking SQLite operations execute inside `tokio::task::spawn_blocking`.
#[derive(Clone)]
pub struct StorageDatabase {
    conn: Arc<Mutex<Connection>>,
    db_path: Option<Arc<PathBuf>>,
}

impl std::fmt::Debug for StorageDatabase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageDatabase")
            .field("db_path", &self.db_path)
            .finish()
    }
}

impl StorageDatabase {
    /// Opens (or creates) a file-backed SQLite database and runs pending migrations.
    pub async fn open(path: impl AsRef<Path>) -> StorageResult<Self> {
        let path_buf = path.as_ref().to_path_buf();
        let path_for_init = path_buf.clone();

        let conn = tokio::task::spawn_blocking(move || -> StorageResult<Connection> {
            if let Some(parent) = path_for_init.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent)?;
                }
            }
            let mut conn = Connection::open(&path_for_init)?;
            configure_and_migrate(&mut conn, true)?;
            Ok(conn)
        })
        .await??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: Some(Arc::new(path_buf)),
        })
    }

    /// Opens an isolated `:memory:` SQLite database for tests and runs migrations.
    pub async fn open_in_memory() -> StorageResult<Self> {
        let conn = tokio::task::spawn_blocking(|| -> StorageResult<Connection> {
            let mut conn = Connection::open_in_memory()?;
            configure_and_migrate(&mut conn, false)?;
            Ok(conn)
        })
        .await??;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path: None,
        })
    }

    /// Returns the filesystem path backing this database, or `None` for `:memory:`.
    pub fn path(&self) -> Option<&Path> {
        self.db_path.as_deref().map(PathBuf::as_path)
    }

    /// Executes a blocking SQLite operation on Tokio's blocking thread pool.
    pub(crate) async fn with_conn<F, T>(&self, op: F) -> StorageResult<T>
    where
        F: FnOnce(&mut Connection) -> StorageResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let conn_arc = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn_arc.lock().map_err(|_| {
                StorageError::InvalidInput("SQLite connection mutex poisoned".to_string())
            })?;
            op(&mut guard)
        })
        .await?
    }
}

fn configure_and_migrate(conn: &mut Connection, enable_wal: bool) -> StorageResult<()> {
    if enable_wal {
        conn.execute_batch("PRAGMA journal_mode = WAL;")?;
    }
    conn.execute_batch(
        "
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
        ",
    )?;

    let version: i32 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
    if version < 1 {
        migrate_v1(conn)?;
    }
    if version < 2 {
        migrate_v2(conn)?;
    }
    if version < 3 {
        migrate_v3(conn)?;
    }
    if version < 4 {
        migrate_v4(conn)?;
    }
    if version < 5 {
        migrate_v5(conn)?;
    }

    // Idempotent addon manifest cache table for stale-while-revalidate cold-start bootstrap.
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS addon_manifest_cache (
            manifest_url TEXT PRIMARY KEY,
            manifest_json TEXT NOT NULL,
            updated_at_epoch_ms INTEGER NOT NULL
        );
        ",
    )?;

    Ok(())
}

fn migrate_v5(conn: &mut Connection) -> StorageResult<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS offline_downloads (
            id TEXT PRIMARY KEY,
            profile_id INTEGER NOT NULL,
            content_id TEXT NOT NULL,
            content_type TEXT NOT NULL,
            video_id TEXT NOT NULL,
            title TEXT NOT NULL,
            episode_title TEXT,
            season_number INTEGER,
            episode_number INTEGER,
            poster TEXT,
            backdrop TEXT,
            file_path TEXT NOT NULL,
            file_name TEXT NOT NULL,
            source_kind TEXT NOT NULL,
            source_url TEXT,
            info_hash TEXT,
            file_idx INTEGER,
            file_must_include TEXT,
            sources_json TEXT NOT NULL DEFAULT '[]',
            headers_json TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'queued',
            bytes_downloaded INTEGER NOT NULL DEFAULT 0,
            total_bytes INTEGER,
            error TEXT,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_offline_downloads_profile
            ON offline_downloads(profile_id, created_at_ms DESC);
        ",
    )?;
    tx.pragma_update(None, "user_version", 5)?;
    tx.commit()?;
    Ok(())
}

fn migrate_v4(conn: &mut Connection) -> StorageResult<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS stream_link_cache (
            profile_id INTEGER NOT NULL,
            cache_key TEXT NOT NULL,
            url TEXT NOT NULL,
            headers_json TEXT NOT NULL DEFAULT '{}',
            p2p_info_hash TEXT,
            resolution TEXT,
            updated_at_epoch_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, cache_key),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS local_search_fts USING fts5(
            item_key UNINDEXED,
            profile_id UNINDEXED,
            media_type UNINDEXED,
            content_id UNINDEXED,
            name,
            poster UNINDEXED,
            release_info UNINDEXED,
            source_kind UNINDEXED
        );
        ",
    )?;
    tx.pragma_update(None, "user_version", 4)?;
    tx.commit()?;
    Ok(())
}

fn migrate_v3(conn: &mut Connection) -> StorageResult<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS content_track_prefs (
            profile_id INTEGER NOT NULL,
            content_id TEXT NOT NULL,
            audio_lang TEXT,
            sub_lang TEXT,
            sub_disabled INTEGER NOT NULL DEFAULT 0,
            updated_at_epoch_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, content_id),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );
        ",
    )?;
    tx.pragma_update(None, "user_version", 3)?;
    tx.commit()?;
    Ok(())
}

fn migrate_v2(conn: &mut Connection) -> StorageResult<()> {
    let tx = conn.transaction()?;
    // Safely add `backdrop` column for existing v1 databases; ignore duplicate column error if already present.
    if let Err(err) = tx.execute("ALTER TABLE watch_progress ADD COLUMN backdrop TEXT", []) {
        let msg = err.to_string().to_ascii_lowercase();
        if !msg.contains("duplicate column") {
            return Err(err.into());
        }
    }
    tx.pragma_update(None, "user_version", 2)?;
    tx.commit()?;
    Ok(())
}

fn migrate_v1(conn: &mut Connection) -> StorageResult<()> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS profiles (
            profile_index INTEGER PRIMARY KEY CHECK(profile_index BETWEEN 1 AND 6),
            name TEXT NOT NULL,
            avatar_color_hex TEXT NOT NULL DEFAULT '#1E88E5',
            avatar_id TEXT,
            avatar_url TEXT,
            uses_primary_addons INTEGER NOT NULL DEFAULT 0,
            pin_enabled INTEGER NOT NULL DEFAULT 0,
            is_active INTEGER NOT NULL DEFAULT 0,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS installed_addons (
            profile_id INTEGER NOT NULL,
            manifest_url TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            sort_order INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (profile_id, manifest_url),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS watch_progress (
            profile_id INTEGER NOT NULL,
            progress_key TEXT NOT NULL,
            content_id TEXT NOT NULL,
            content_type TEXT NOT NULL,
            video_id TEXT NOT NULL,
            title TEXT NOT NULL,
            poster TEXT,
            season_number INTEGER,
            episode_number INTEGER,
            episode_title TEXT,
            position_ms INTEGER NOT NULL,
            duration_ms INTEGER NOT NULL,
            progress_percent REAL NOT NULL,
            is_completed INTEGER NOT NULL DEFAULT 0,
            last_updated_epoch_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, progress_key),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_watch_progress_cw
            ON watch_progress(profile_id, is_completed, last_updated_epoch_ms DESC);

        CREATE TABLE IF NOT EXISTS library_items (
            profile_id INTEGER NOT NULL,
            item_key TEXT NOT NULL,
            content_id TEXT NOT NULL,
            content_type TEXT NOT NULL,
            name TEXT NOT NULL,
            poster TEXT,
            banner TEXT,
            logo TEXT,
            description TEXT,
            release_info TEXT,
            imdb_rating TEXT,
            genres_json TEXT NOT NULL DEFAULT '[]',
            addon_base_url TEXT,
            saved_at_epoch_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, item_key),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS profile_settings (
            profile_id INTEGER NOT NULL,
            namespace TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, namespace),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS track_preferences (
            profile_id INTEGER NOT NULL,
            content_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            PRIMARY KEY (profile_id, content_id),
            FOREIGN KEY (profile_id) REFERENCES profiles(profile_index) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS image_cache (
            url TEXT PRIMARY KEY,
            file_path TEXT NOT NULL,
            size_bytes INTEGER NOT NULL,
            last_accessed_epoch_ms INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_image_cache_lru
            ON image_cache(last_accessed_epoch_ms ASC);
        ",
    )?;

    let now = now_epoch_ms();
    tx.execute(
        "
        INSERT OR IGNORE INTO profiles (
            profile_index, name, avatar_color_hex, uses_primary_addons,
            pin_enabled, is_active, created_at_ms, updated_at_ms
        ) VALUES (1, 'Default', '#1E88E5', 0, 0, 1, ?1, ?1)
        ",
        [now],
    )?;

    tx.pragma_update(None, "user_version", 1)?;
    tx.commit()?;
    Ok(())
}
