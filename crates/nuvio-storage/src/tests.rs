use crate::{
    AddonRepository, CreateProfileInput, ImageCacheEntryInput, ImageCacheRepository,
    InstalledAddonInput, LibraryItemInput, LibraryRepository, PlayerSettings,
    PlayerSettingsPayload, ProfileRepository, SettingsRepository, StorageDatabase, SubtitleMode,
    TrackPreference, TrackPreferencePayload, TraktAccountState, UpsertContentTrackPref,
    UpsertWatchProgress, WatchProgressRepository,
};
use nuvio_player::{AspectMode, AssOverrideMode, GraphicsProfile, HwdecMode, SubtitleStyle};

#[tokio::test]
async fn seeds_primary_profile_and_enforces_max_six_profiles() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let profiles = ProfileRepository::new(db);

    let list = profiles.list_profiles().await.expect("list profiles");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].profile_index, 1);
    assert_eq!(list[0].name, "Default");
    assert!(list[0].is_active);

    for idx in 2..=6 {
        let created = profiles
            .create_profile(CreateProfileInput {
                profile_index: None,
                name: format!("User {idx}"),
                avatar_color_hex: None,
                avatar_id: None,
                avatar_url: None,
                uses_primary_addons: idx == 2,
                pin_enabled: false,
            })
            .await
            .expect("create profile");
        assert_eq!(created.profile_index, idx);
    }

    let overflow = profiles
        .create_profile(CreateProfileInput {
            profile_index: None,
            name: "User 7".into(),
            avatar_color_hex: None,
            avatar_id: None,
            avatar_url: None,
            uses_primary_addons: false,
            pin_enabled: false,
        })
        .await;
    assert!(overflow.is_err());

    let switched = profiles.set_active_profile(2).await.expect("switch profile");
    assert!(switched.is_active);
    assert_eq!(profiles.get_active_profile().await.unwrap().profile_index, 2);

    assert!(profiles.delete_profile(1).await.is_err());
    profiles.delete_profile(2).await.expect("delete profile 2");
    assert_eq!(profiles.get_active_profile().await.unwrap().profile_index, 1);
}

#[tokio::test]
async fn inherits_primary_addons_when_uses_primary_addons_enabled() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let profiles = ProfileRepository::new(db.clone());
    let addons = AddonRepository::new(db);

    profiles
        .create_profile(CreateProfileInput {
            profile_index: Some(2),
            name: "Kids".into(),
            avatar_color_hex: None,
            avatar_id: None,
            avatar_url: None,
            uses_primary_addons: true,
            pin_enabled: false,
        })
        .await
        .expect("create profile 2");

    profiles
        .create_profile(CreateProfileInput {
            profile_index: Some(3),
            name: "Custom".into(),
            avatar_color_hex: None,
            avatar_id: None,
            avatar_url: None,
            uses_primary_addons: false,
            pin_enabled: false,
        })
        .await
        .expect("create profile 3");

    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "stremio://v3-cinemeta.strem.io".into(),
                enabled: true,
                sort_order: 1,
            },
        )
        .await
        .unwrap();
    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "https://addon-a.test/manifest.json".into(),
                enabled: false,
                sort_order: 0,
            },
        )
        .await
        .unwrap();

    let p2_addons = addons.list_addons(2).await.unwrap();
    assert_eq!(p2_addons.len(), 2);
    assert_eq!(p2_addons[0].manifest_url, "https://addon-a.test/manifest.json");
    assert_eq!(
        p2_addons[1].manifest_url,
        "https://v3-cinemeta.strem.io/manifest.json"
    );

    let p3_addons = addons.list_addons(3).await.unwrap();
    assert!(p3_addons.is_empty());
}

#[tokio::test]
async fn watch_progress_enforces_thresholds_and_completion() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let wp = WatchProgressRepository::new(db);

    // Below 1_000 ms position -> ignored
    let too_short_pos = wp
        .upsert_progress(
            1,
            UpsertWatchProgress {
                content_id: "tt1".into(),
                content_type: "movie".into(),
                video_id: "tt1".into(),
                title: "Movie".into(),
                poster: None,
                backdrop: None,
                season_number: None,
                episode_number: None,
                episode_title: None,
                position_ms: 999,
                duration_ms: 5_000_000,
                is_ended: false,
                last_updated_epoch_ms: Some(100),
            },
        )
        .await
        .unwrap();
    assert!(too_short_pos.is_none());

    // Placeholder duration 1..=120_999 ms -> ignored
    let placeholder = wp
        .upsert_progress(
            1,
            UpsertWatchProgress {
                content_id: "tt2".into(),
                content_type: "movie".into(),
                video_id: "tt2".into(),
                title: "Placeholder".into(),
                poster: None,
                backdrop: None,
                season_number: None,
                episode_number: None,
                episode_title: None,
                position_ms: 15_000,
                duration_ms: 120_999,
                is_ended: false,
                last_updated_epoch_ms: Some(200),
            },
        )
        .await
        .unwrap();
    assert!(placeholder.is_none());

    // Valid in-progress episode -> stored and appears in Continue Watching
    let ep = wp
        .upsert_progress(
            1,
            UpsertWatchProgress {
                content_id: "tt0944947".into(),
                content_type: "series".into(),
                video_id: "tt0944947:1:2".into(),
                title: "Show".into(),
                poster: None,
                backdrop: Some("https://img.example/ep2-still.jpg".into()),
                season_number: Some(1),
                episode_number: Some(2),
                episode_title: Some("Ep 2".into()),
                position_ms: 600_000,
                duration_ms: 3_000_000,
                is_ended: false,
                last_updated_epoch_ms: Some(300),
            },
        )
        .await
        .unwrap()
        .expect("stored");
    assert_eq!(ep.progress_key, "tt0944947_s1e2");
    assert_eq!(
        ep.backdrop.as_deref(),
        Some("https://img.example/ep2-still.jpg")
    );
    assert!(!ep.is_completed);
    let cw = wp.list_continue_watching(1).await.unwrap();
    assert_eq!(cw.len(), 1);
    assert_eq!(
        cw[0].backdrop.as_deref(),
        Some("https://img.example/ep2-still.jpg")
    );

    // >= 90% -> auto-completed and excluded from Continue Watching
    let finished = wp
        .upsert_progress(
            1,
            UpsertWatchProgress {
                content_id: "tt0944947".into(),
                content_type: "series".into(),
                video_id: "tt0944947:1:2".into(),
                title: "Show".into(),
                poster: None,
                backdrop: None,
                season_number: Some(1),
                episode_number: Some(2),
                episode_title: Some("Ep 2".into()),
                position_ms: 2_700_000,
                duration_ms: 3_000_000,
                is_ended: false,
                last_updated_epoch_ms: Some(400),
            },
        )
        .await
        .unwrap()
        .expect("updated");
    assert!(finished.is_completed);
    assert!(wp.list_continue_watching(1).await.unwrap().is_empty());
}

#[tokio::test]
async fn library_and_settings_crud_work_per_profile() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let lib = LibraryRepository::new(db.clone());
    let settings = SettingsRepository::new(db);

    let saved = lib
        .upsert_item(
            1,
            LibraryItemInput {
                content_id: "tt0133093".into(),
                content_type: "Movie".into(),
                name: "The Matrix".into(),
                poster: Some("https://img/poster.jpg".into()),
                banner: None,
                logo: None,
                description: None,
                release_info: Some("1999".into()),
                imdb_rating: Some("8.7".into()),
                genres: vec!["Action".into(), "Sci-Fi".into()],
                addon_base_url: None,
                saved_at_epoch_ms: Some(1000),
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.item_key, "movie:tt0133093");
    assert_eq!(lib.list_items(1).await.unwrap().len(), 1);
    assert!(lib.get_item(1, "movie", "tt0133093").await.unwrap().is_some());
    assert!(lib.remove_item(1, "movie", "tt0133093").await.unwrap());
    assert!(lib.list_items(1).await.unwrap().is_empty());

    let ps = PlayerSettingsPayload {
        resize_mode: "Zoom".into(),
        subtitle_font_size_sp: 24,
        ..Default::default()
    };
    settings.save_player_settings(1, &ps).await.unwrap();
    let loaded_ps = settings.get_player_settings(1).await.unwrap();
    assert_eq!(loaded_ps.resize_mode, "Zoom");
    assert_eq!(loaded_ps.subtitle_font_size_sp, 24);

    let tp = TrackPreferencePayload {
        subtitle_type: Some("ADDON".into()),
        subtitle_language: Some("eng".into()),
        subtitle_delay_ms: -300,
        ..Default::default()
    };
    settings
        .save_track_preference(1, "tt0133093", &tp)
        .await
        .unwrap();
    let loaded_tp = settings
        .get_track_preference(1, "tt0133093")
        .await
        .unwrap()
        .expect("track pref");
    assert_eq!(loaded_tp.subtitle_delay_ms, -300);
}

#[tokio::test]
async fn image_cache_evicts_lru_entries_over_byte_budget() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let cache = ImageCacheRepository::new(db);

    let temp_dir = std::env::temp_dir().join(format!("nuvio-img-lru-{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let p1 = temp_dir.join("1.jpg");
    let p2 = temp_dir.join("2.jpg");
    let p3 = temp_dir.join("3.jpg");
    std::fs::write(&p1, b"aaaa").unwrap();
    std::fs::write(&p2, b"bbbb").unwrap();
    std::fs::write(&p3, b"cccc").unwrap();

    cache
        .record_access(
            ImageCacheEntryInput {
                url: "https://img/1.jpg".into(),
                file_path: p1.to_string_lossy().into_owned(),
                size_bytes: 500,
                last_accessed_epoch_ms: Some(10),
            },
            1_000,
        )
        .await
        .unwrap();
    cache
        .record_access(
            ImageCacheEntryInput {
                url: "https://img/2.jpg".into(),
                file_path: p2.to_string_lossy().into_owned(),
                size_bytes: 400,
                last_accessed_epoch_ms: Some(20),
            },
            1_000,
        )
        .await
        .unwrap();

    assert!(cache.touch("https://img/1.jpg", Some(30)).await.unwrap());

    let evicted = cache
        .record_access(
            ImageCacheEntryInput {
                url: "https://img/3.jpg".into(),
                file_path: p3.to_string_lossy().into_owned(),
                size_bytes: 400,
                last_accessed_epoch_ms: Some(40),
            },
            1_000,
        )
        .await
        .unwrap();

    assert_eq!(evicted, vec!["https://img/2.jpg"]);
    assert!(!p2.exists());
    assert!(p1.exists());
    assert!(p3.exists());
    assert_eq!(cache.total_bytes().await.unwrap(), 900);
    assert!(cache.get_entry("https://img/2.jpg").await.unwrap().is_none());

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn typed_player_settings_track_pref_and_trakt_roundtrip_in_memory() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let repo = SettingsRepository::new(db);

    let typed_settings = PlayerSettings {
        default_aspect_mode: AspectMode::Zoom,
        preferred_audio_lang: Some("jpn".into()),
        preferred_subtitle_lang: Some("eng".into()),
        subtitle_style: SubtitleStyle {
            font_size: 26,
            bold: true,
            text_color: "#FFFFD700".into(),
            background_color: "#80000000".into(),
            outline_color: "#FF000000".into(),
            outline_width: 3.0,
            bottom_offset: 18,
            strip_sdh: true,
            ass_override: AssOverrideMode::Force,
        },
        skip_intro_enabled: true,
        auto_skip_types: vec!["intro".into(), "recap".into()],
        p2p_enabled: false,
        hidden_home_catalogs: vec!["com.linvo.cinemeta:movie:year".into()],
        custom_home_catalog_order: vec!["com.linvo.cinemeta:movie:top".into()],
        graphics_profile: GraphicsProfile::Balanced,
        hwdec_mode: HwdecMode::Software,
        ambient_screensaver_enabled: false,
        blur_unwatched_episodes: true,
        map_dv7_to_hevc: true,
        nvidia_rtx_super_resolution_enabled: true,
        nvidia_rtx_hdr_enabled: false,
        auto_select_enabled: true,
        auto_select_max_resolution: "1080p".into(),
        external_player_preset: "vlc".into(),
        discover_last_type: Some("series".into()),
        ..PlayerSettings::default()
    };
    repo.save_typed_player_settings(1, &typed_settings)
        .await
        .unwrap();
    let loaded_settings = repo.get_typed_player_settings(1).await.unwrap();
    assert_eq!(loaded_settings, typed_settings);

    // Verify legacy JSON without Phase 6D/7A-2 fields migrates seamlessly to defaults.
    repo.save_namespaced_json(
        1,
        "player_settings_typed",
        &serde_json::json!({ "skip_intro_enabled": false }),
    )
    .await
    .unwrap();
    let default_migrated = repo.get_typed_player_settings(1).await.unwrap();
    assert!(!default_migrated.skip_intro_enabled);
    assert_eq!(default_migrated.graphics_profile, GraphicsProfile::LowMemory);
    assert_eq!(default_migrated.hwdec_mode, HwdecMode::AutoSafe);
    assert!(default_migrated.ambient_screensaver_enabled);

    let track_pref = TrackPreference {
        content_id: "tt0944947:1:1".into(),
        audio_track_id: Some(2),
        audio_lang: Some("jpn".into()),
        subtitle_mode: SubtitleMode::Addon,
        subtitle_track_id: None,
        subtitle_lang: Some("eng".into()),
        addon_subtitle_url: Some("https://subs.test/1.srt".into()),
        subtitle_delay_sec: -0.4,
    };
    repo.save_typed_track_preference(1, &track_pref)
        .await
        .unwrap();
    let loaded_pref = repo
        .get_typed_track_preference(1, "tt0944947:1:1")
        .await
        .unwrap()
        .expect("saved track pref");
    assert_eq!(loaded_pref, track_pref);

    let trakt = TraktAccountState {
        client_id: "cid".into(),
        client_secret: "csec".into(),
        access_token: "acc".into(),
        refresh_token: "ref".into(),
        expires_at_epoch_sec: 1_900_000_000,
        connected: true,
    };
    repo.save_trakt_account(1, &trakt).await.unwrap();
    assert_eq!(repo.get_trakt_account(1).await.unwrap(), trakt);

    repo.clear_trakt_account(1).await.unwrap();
    let cleared = repo.get_trakt_account(1).await.unwrap();
    assert!(!cleared.connected);
    assert!(cleared.access_token.is_empty());
    assert_eq!(cleared.client_id, "cid");
}

#[cfg(target_os = "windows")]
#[tokio::test]
async fn trakt_secrets_encrypt_with_dpapi_and_migrate_plaintext() {
    use rusqlite::params;

    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let repo = SettingsRepository::new(db.clone());

    let account = TraktAccountState {
        client_id: "cid_dpapi".into(),
        client_secret: "super_secret_client_value".into(),
        access_token: "access_tok_value".into(),
        refresh_token: "refresh_tok_value".into(),
        expires_at_epoch_sec: 1_900_000_000,
        connected: true,
    };
    repo.save_trakt_account(1, &account).await.unwrap();

    // Verify stored JSON in SQLite is encrypted with DPAPI (no plaintext secrets on disk).
    let raw_saved: String = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT payload_json FROM profile_settings WHERE profile_id = 1 AND namespace = 'trakt_account'",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
        })
        .await
        .unwrap();
    assert!(!raw_saved.contains("super_secret_client_value"));
    assert!(!raw_saved.contains("access_tok_value"));
    assert!(!raw_saved.contains("refresh_tok_value"));
    let stored_dto: TraktAccountState = serde_json::from_str(&raw_saved).unwrap();
    assert!(stored_dto.client_secret.starts_with("dpapi:v1:"));
    assert!(stored_dto.access_token.starts_with("dpapi:v1:"));
    assert!(stored_dto.refresh_token.starts_with("dpapi:v1:"));

    // Reading decrypts transparently.
    assert_eq!(repo.get_trakt_account(1).await.unwrap(), account);

    // Simulate a legacy plaintext row in SQLite and verify transparent migration to DPAPI on read.
    let legacy_plaintext = serde_json::to_string(&TraktAccountState {
        client_id: "legacy_cid".into(),
        client_secret: "legacy_plain_secret".into(),
        access_token: "legacy_plain_access".into(),
        refresh_token: "legacy_plain_refresh".into(),
        expires_at_epoch_sec: 1_950_000_000,
        connected: true,
    })
    .unwrap();
    db.with_conn(move |conn| {
        conn.execute(
            "UPDATE profile_settings SET payload_json = ?1 WHERE profile_id = 1 AND namespace = 'trakt_account'",
            params![legacy_plaintext],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let migrated_read = repo.get_trakt_account(1).await.unwrap();
    assert_eq!(migrated_read.client_secret, "legacy_plain_secret");
    assert_eq!(migrated_read.access_token, "legacy_plain_access");
    assert_eq!(migrated_read.refresh_token, "legacy_plain_refresh");

    let raw_after_read: String = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT payload_json FROM profile_settings WHERE profile_id = 1 AND namespace = 'trakt_account'",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
        })
        .await
        .unwrap();
    assert!(!raw_after_read.contains("legacy_plain_secret"));
    assert!(!raw_after_read.contains("legacy_plain_access"));
    assert!(!raw_after_read.contains("legacy_plain_refresh"));
    let migrated_dto: TraktAccountState = serde_json::from_str(&raw_after_read).unwrap();
    assert!(migrated_dto.client_secret.starts_with("dpapi:v1:"));
    assert!(migrated_dto.access_token.starts_with("dpapi:v1:"));
    assert!(migrated_dto.refresh_token.starts_with("dpapi:v1:"));
}

#[tokio::test]
async fn watch_progress_backdrop_persists_and_migrates_v1_schema() {
    let dir = std::env::temp_dir().join(format!("nuvio-v1-mig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("legacy_v1.db");
    let _ = std::fs::remove_file(&db_path);

    // Seed a legacy v1 SQLite database without the `backdrop` column.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE profiles (
                profile_index INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                avatar_color_hex TEXT NOT NULL DEFAULT '#1E88E5',
                avatar_id TEXT,
                avatar_url TEXT,
                uses_primary_addons INTEGER NOT NULL DEFAULT 0,
                pin_enabled INTEGER NOT NULL DEFAULT 0,
                is_active INTEGER NOT NULL DEFAULT 1,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            INSERT INTO profiles (profile_index, name, created_at_ms, updated_at_ms)
            VALUES (1, 'Default', 1, 1);

            CREATE TABLE watch_progress (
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
                PRIMARY KEY (profile_id, progress_key)
            );
            INSERT INTO watch_progress (
                profile_id, progress_key, content_id, content_type, video_id,
                title, poster, position_ms, duration_ms, progress_percent,
                is_completed, last_updated_epoch_ms
            ) VALUES (
                1, 'tt0133093', 'tt0133093', 'movie', 'tt0133093',
                'The Matrix', 'https://img/poster.jpg', 300000, 7200000, 4.16, 0, 500
            );
            PRAGMA user_version = 1;
            ",
        )
        .unwrap();
    }

    // Opening via StorageDatabase should transparently run v2 migration without losing rows.
    let db = StorageDatabase::open(&db_path).await.expect("open and migrate v1 db");
    let wp = WatchProgressRepository::new(db);
    let legacy = wp
        .get_progress(1, "tt0133093")
        .await
        .unwrap()
        .expect("legacy row preserved");
    assert_eq!(legacy.poster.as_deref(), Some("https://img/poster.jpg"));
    assert_eq!(legacy.backdrop, None);

    let updated = wp
        .upsert_progress(
            1,
            UpsertWatchProgress {
                content_id: "tt0133093".into(),
                content_type: "movie".into(),
                video_id: "tt0133093".into(),
                title: "The Matrix".into(),
                poster: Some("https://img/poster.jpg".into()),
                backdrop: Some("https://img/backdrop-16x9.jpg".into()),
                season_number: None,
                episode_number: None,
                episode_title: None,
                position_ms: 450_000,
                duration_ms: 7_200_000,
                is_ended: false,
                last_updated_epoch_ms: Some(600),
            },
        )
        .await
        .unwrap()
        .expect("updated row");
    assert_eq!(
        updated.backdrop.as_deref(),
        Some("https://img/backdrop-16x9.jpg")
    );

    let cw = wp.list_continue_watching(1).await.unwrap();
    assert_eq!(cw.len(), 1);
    assert_eq!(
        cw[0].backdrop.as_deref(),
        Some("https://img/backdrop-16x9.jpg")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn watch_progress_remove_and_mark_watched() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let wp = WatchProgressRepository::new(db);

    wp.upsert_progress(
        1,
        UpsertWatchProgress {
            content_id: "tt0944947".into(),
            content_type: "series".into(),
            video_id: "tt0944947:1:1".into(),
            title: "Game of Thrones".into(),
            poster: None,
            backdrop: None,
            season_number: Some(1),
            episode_number: Some(1),
            episode_title: Some("Winter Is Coming".into()),
            position_ms: 600_000,
            duration_ms: 3_600_000,
            is_ended: false,
            last_updated_epoch_ms: Some(100),
        },
    )
    .await
    .unwrap();
    assert_eq!(wp.list_continue_watching(1).await.unwrap().len(), 1);

    let marked = wp
        .mark_watched(
            1,
            crate::MarkWatchedInput {
                content_id: "tt0944947".into(),
                content_type: "series".into(),
                video_id: "tt0944947:1:1".into(),
                title: "Game of Thrones".into(),
                poster: None,
                backdrop: None,
                season_number: Some(1),
                episode_number: Some(1),
                episode_title: Some("Winter Is Coming".into()),
                duration_ms: None,
            },
        )
        .await
        .unwrap();
    assert!(marked.is_completed);
    assert_eq!(marked.progress_percent, 100.0);
    assert_eq!(marked.duration_ms, 3_600_000);
    assert!(wp.list_continue_watching(1).await.unwrap().is_empty());
    assert_eq!(
        wp.list_watched_keys(1).await.unwrap(),
        vec!["tt0944947_s1e1".to_string()]
    );

    let fresh_marked = wp
        .mark_watched(
            1,
            crate::MarkWatchedInput {
                content_id: "tt0944947".into(),
                content_type: "series".into(),
                video_id: "tt0944947:1:2".into(),
                title: "Game of Thrones".into(),
                poster: None,
                backdrop: None,
                season_number: Some(1),
                episode_number: Some(2),
                episode_title: Some("The Kingsroad".into()),
                duration_ms: Some(3_300_000),
            },
        )
        .await
        .unwrap();
    assert!(fresh_marked.is_completed);
    assert_eq!(fresh_marked.progress_key, "tt0944947_s1e2");

    assert!(wp.remove_progress(1, "tt0944947_s1e2").await.unwrap());
    assert!(!wp.remove_progress(1, "tt0944947_s1e2").await.unwrap());
    assert_eq!(
        wp.list_watched_keys(1).await.unwrap(),
        vec!["tt0944947_s1e1".to_string()]
    );
}

#[tokio::test]
async fn addon_reorder_persists_sort_order() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let addons = AddonRepository::new(db);

    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "https://addon-a.example/manifest.json".into(),
                enabled: true,
                sort_order: 0,
            },
        )
        .await
        .unwrap();
    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "https://addon-b.example/manifest.json".into(),
                enabled: true,
                sort_order: 1,
            },
        )
        .await
        .unwrap();
    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "https://addon-c.example/manifest.json".into(),
                enabled: true,
                sort_order: 2,
            },
        )
        .await
        .unwrap();

    addons
        .reorder_addons(
            1,
            &[
                "https://addon-c.example/manifest.json".into(),
                "https://addon-a.example/manifest.json".into(),
                "https://addon-b.example/manifest.json".into(),
            ],
        )
        .await
        .unwrap();

    let ordered = addons.list_addons(1).await.unwrap();
    let urls: Vec<&str> = ordered.iter().map(|a| a.manifest_url.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            "https://addon-c.example/manifest.json",
            "https://addon-a.example/manifest.json",
            "https://addon-b.example/manifest.json",
        ]
    );
    assert_eq!(ordered[0].sort_order, 0);
    assert_eq!(ordered[1].sort_order, 1);
    assert_eq!(ordered[2].sort_order, 2);
}

#[tokio::test]
async fn json_backup_roundtrip_excludes_trakt_secrets() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let profiles = ProfileRepository::new(db.clone());
    let addons = AddonRepository::new(db.clone());
    let settings_repo = SettingsRepository::new(db.clone());

    profiles
        .create_profile(CreateProfileInput {
            profile_index: Some(2),
            name: "Cinema".into(),
            avatar_color_hex: Some("#0A84FF".into()),
            avatar_id: None,
            avatar_url: None,
            uses_primary_addons: false,
            pin_enabled: false,
        })
        .await
        .unwrap();
    profiles.set_active_profile(2).await.unwrap();

    addons
        .upsert_addon(
            1,
            InstalledAddonInput {
                manifest_url: "https://v3-cinemeta.strem.io/manifest.json".into(),
                enabled: true,
                sort_order: 0,
            },
        )
        .await
        .unwrap();
    addons
        .upsert_addon(
            2,
            InstalledAddonInput {
                manifest_url: "https://custom.example/manifest.json".into(),
                enabled: false,
                sort_order: 0,
            },
        )
        .await
        .unwrap();

    let saved_settings = PlayerSettings {
        preferred_audio_lang: Some("jpn".into()),
        hidden_home_catalogs: vec!["com.linvo.cinemeta:movie:year".into()],
        custom_home_catalog_order: vec!["com.linvo.cinemeta:movie:top".into()],
        ..PlayerSettings::default()
    };
    settings_repo
        .save_typed_player_settings(2, &saved_settings)
        .await
        .unwrap();

    settings_repo
        .save_trakt_account(
            2,
            &TraktAccountState {
                client_id: "trakt_cid".into(),
                client_secret: "SUPER_SECRET_VALUE".into(),
                access_token: "SECRET_ACCESS_TOKEN".into(),
                refresh_token: "SECRET_REFRESH_TOKEN".into(),
                expires_at_epoch_sec: 1_900_000_000,
                connected: true,
            },
        )
        .await
        .unwrap();

    let lib_repo = LibraryRepository::new(db.clone());
    let wp_repo = WatchProgressRepository::new(db.clone());

    let saved_library_item = lib_repo
        .upsert_item(
            2,
            LibraryItemInput {
                content_id: "tt1375666".into(),
                content_type: "movie".into(),
                name: "Inception".into(),
                poster: Some("https://img.example/inception.jpg".into()),
                banner: None,
                logo: None,
                description: Some("Dream heist".into()),
                release_info: Some("2010".into()),
                imdb_rating: Some("8.8".into()),
                genres: vec!["Sci-Fi".into(), "Thriller".into()],
                addon_base_url: Some("https://v3-cinemeta.strem.io".into()),
                saved_at_epoch_ms: Some(1_700_000_000_000),
            },
        )
        .await
        .unwrap();

    let saved_progress = wp_repo
        .upsert_progress(
            2,
            UpsertWatchProgress {
                content_id: "tt0944947".into(),
                content_type: "series".into(),
                video_id: "tt0944947:1:3".into(),
                title: "Game of Thrones".into(),
                poster: Some("https://img.example/got.jpg".into()),
                backdrop: Some("https://img.example/got-ep3.jpg".into()),
                season_number: Some(1),
                episode_number: Some(3),
                episode_title: Some("Lord Snow".into()),
                position_ms: 900_000,
                duration_ms: 3_600_000,
                is_ended: false,
                last_updated_epoch_ms: Some(1_700_000_123_000),
            },
        )
        .await
        .unwrap()
        .expect("saved progress");

    let exported = crate::export_backup(&db).await.expect("export backup");
    let json = serde_json::to_string_pretty(&exported).expect("serialize backup");

    // Security guardrail: Trakt credentials/tokens must NEVER appear in exported JSON.
    assert!(!json.contains("SUPER_SECRET_VALUE"));
    assert!(!json.contains("SECRET_ACCESS_TOKEN"));
    assert!(!json.contains("SECRET_REFRESH_TOKEN"));
    assert!(!json.contains("trakt_cid"));
    assert!(!json.contains("trakt_account"));

    // Restore into a fresh DB and verify profiles, addons, catalog visibility, settings,
    // library items, and watch progress round-trip.
    let restored_db = StorageDatabase::open_in_memory()
        .await
        .expect("open fresh db");
    let parsed: crate::NuvioBackupPayload = serde_json::from_str(&json).expect("parse backup");
    let count = crate::import_backup(&restored_db, &parsed)
        .await
        .expect("import backup");
    assert_eq!(count, 2);

    let restored_profiles = ProfileRepository::new(restored_db.clone());
    let active = restored_profiles.get_active_profile().await.unwrap();
    assert_eq!(active.profile_index, 2);
    assert_eq!(active.name, "Cinema");

    let restored_addons = AddonRepository::new(restored_db.clone())
        .list_profile_addons_raw(2)
        .await
        .unwrap();
    assert_eq!(restored_addons.len(), 1);
    assert_eq!(
        restored_addons[0].manifest_url,
        "https://custom.example/manifest.json"
    );
    assert!(!restored_addons[0].enabled);

    let restored_settings = SettingsRepository::new(restored_db.clone())
        .get_typed_player_settings(2)
        .await
        .unwrap();
    assert_eq!(restored_settings, saved_settings);

    let restored_library = LibraryRepository::new(restored_db.clone())
        .list_items(2)
        .await
        .unwrap();
    assert_eq!(restored_library, vec![saved_library_item]);

    let restored_progress = WatchProgressRepository::new(restored_db.clone())
        .list_all_progress(2)
        .await
        .unwrap();
    assert_eq!(restored_progress, vec![saved_progress]);

    // Legacy backups lacking `library_items` / `watch_progress` must still import cleanly
    // without wiping existing library or watch history.
    let legacy_json = r##"{
        "version": 1,
        "exported_at_epoch_ms": 1700000000000,
        "profiles": [
            {
                "profile_index": 2,
                "name": "Cinema",
                "avatar_color_hex": "#0A84FF",
                "avatar_id": null,
                "avatar_url": null,
                "uses_primary_addons": false,
                "pin_enabled": false,
                "is_active": true,
                "addons": [],
                "settings": {}
            }
        ]
    }"##;
    let legacy_payload: crate::NuvioBackupPayload =
        serde_json::from_str(legacy_json).expect("parse legacy backup");
    assert_eq!(
        crate::import_backup(&restored_db, &legacy_payload)
            .await
            .expect("import legacy backup"),
        1
    );
    assert_eq!(
        LibraryRepository::new(restored_db.clone())
            .list_items(2)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        WatchProgressRepository::new(restored_db.clone())
            .list_all_progress(2)
            .await
            .unwrap()
            .len(),
        1
    );

    // Also verify re-importing into the original DB preserves existing Trakt tokens untouched.
    crate::import_backup(&db, &parsed)
        .await
        .expect("reimport onto existing db");
    let preserved_trakt = settings_repo.get_trakt_account(2).await.unwrap();
    assert!(preserved_trakt.connected);
    assert_eq!(preserved_trakt.access_token, "SECRET_ACCESS_TOKEN");
}

#[tokio::test]
async fn content_track_prefs_roundtrip_and_profile_isolation() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let profiles = ProfileRepository::new(db.clone());
    let settings = SettingsRepository::new(db);

    profiles
        .create_profile(CreateProfileInput {
            profile_index: Some(2),
            name: "Anime".into(),
            avatar_color_hex: None,
            avatar_id: None,
            avatar_url: None,
            uses_primary_addons: false,
            pin_enabled: false,
        })
        .await
        .unwrap();

    assert!(settings
        .get_content_track_pref(1, "tt0944947")
        .await
        .unwrap()
        .is_none());

    let saved = settings
        .set_content_track_pref(
            1,
            &UpsertContentTrackPref {
                content_id: "tt0944947".into(),
                audio_lang: Some("jpn".into()),
                sub_lang: Some("eng".into()),
                sub_disabled: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.profile_id, 1);
    assert_eq!(saved.content_id, "tt0944947");
    assert_eq!(saved.audio_lang.as_deref(), Some("jpn"));
    assert_eq!(saved.sub_lang.as_deref(), Some("eng"));
    assert!(!saved.sub_disabled);
    assert!(saved.updated_at_epoch_ms > 0);

    let loaded = settings
        .get_content_track_pref(1, "tt0944947")
        .await
        .unwrap()
        .expect("saved content track pref");
    assert_eq!(loaded, saved);

    // Profile 2 should not see Profile 1's preference.
    assert!(settings
        .get_content_track_pref(2, "tt0944947")
        .await
        .unwrap()
        .is_none());

    // Updating to disable subtitles persists sub_disabled = true.
    let disabled = settings
        .set_content_track_pref(
            1,
            &UpsertContentTrackPref {
                content_id: "tt0944947".into(),
                audio_lang: Some("eng".into()),
                sub_lang: None,
                sub_disabled: true,
            },
        )
        .await
        .unwrap();
    assert!(disabled.sub_disabled);
    assert_eq!(disabled.sub_lang, None);
    assert_eq!(disabled.audio_lang.as_deref(), Some("eng"));

    let reloaded = settings
        .get_content_track_pref(1, "tt0944947")
        .await
        .unwrap()
        .expect("reloaded");
    assert!(reloaded.sub_disabled);
    assert_eq!(reloaded.audio_lang.as_deref(), Some("eng"));
}

#[tokio::test]
async fn migrates_v2_schema_to_v3_and_creates_content_track_prefs() {
    let dir = std::env::temp_dir().join(format!("nuvio-v2-mig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("legacy_v2.db");
    let _ = std::fs::remove_file(&db_path);

    // Seed a v2 SQLite database without `content_track_prefs`.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE profiles (
                profile_index INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                avatar_color_hex TEXT NOT NULL DEFAULT '#1E88E5',
                avatar_id TEXT,
                avatar_url TEXT,
                uses_primary_addons INTEGER NOT NULL DEFAULT 0,
                pin_enabled INTEGER NOT NULL DEFAULT 0,
                is_active INTEGER NOT NULL DEFAULT 1,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            INSERT INTO profiles (profile_index, name, created_at_ms, updated_at_ms)
            VALUES (1, 'Default', 1, 1);
            PRAGMA user_version = 2;
            ",
        )
        .unwrap();
    }

    let db = StorageDatabase::open(&db_path)
        .await
        .expect("open and migrate v2 db");
    let version: i32 = db
        .with_conn(|conn| {
            conn.query_row("PRAGMA user_version;", [], |row| row.get(0))
                .map_err(Into::into)
        })
        .await
        .unwrap();
    assert_eq!(version, crate::CURRENT_SCHEMA_VERSION);

    let settings = SettingsRepository::new(db);
    let saved = settings
        .set_content_track_pref(
            1,
            &UpsertContentTrackPref {
                content_id: "tt0133093".into(),
                audio_lang: Some("eng".into()),
                sub_lang: None,
                sub_disabled: true,
            },
        )
        .await
        .unwrap();
    let loaded = settings
        .get_content_track_pref(1, "tt0133093")
        .await
        .unwrap()
        .expect("migrated table accepts rows");
    assert_eq!(loaded, saved);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn stream_link_cache_respects_ttl_and_invalidation() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let cache = crate::StreamLinkCacheRepository::new(db);

    let mut headers = std::collections::BTreeMap::new();
    headers.insert("Referer".to_string(), "https://cdn.example".to_string());

    let saved = cache
        .upsert(
            1,
            crate::UpsertCachedStreamLink {
                cache_key: "tt0944947_s1e1".into(),
                url: "https://cdn.example/video.mkv".into(),
                headers: headers.clone(),
                resolution: Some("2160p".into()),
            },
            Some(1_000_000),
        )
        .await
        .unwrap();
    assert_eq!(saved.url, "https://cdn.example/video.mkv");

    // Within 4h TTL -> valid hit
    let hit = cache
        .get_valid(
            1,
            "tt0944947_s1e1",
            crate::STREAM_LINK_CACHE_TTL_MS,
            Some(1_000_000 + 60_000),
        )
        .await
        .unwrap()
        .expect("cached link hit");
    assert_eq!(hit.headers, headers);
    assert_eq!(hit.resolution.as_deref(), Some("2160p"));

    // Past 4h TTL -> expired and pruned
    let expired = cache
        .get_valid(
            1,
            "tt0944947_s1e1",
            crate::STREAM_LINK_CACHE_TTL_MS,
            Some(1_000_000 + crate::STREAM_LINK_CACHE_TTL_MS + 1),
        )
        .await
        .unwrap();
    assert!(expired.is_none());

    // Re-insert and explicitly invalidate
    cache
        .upsert(
            1,
            crate::UpsertCachedStreamLink {
                cache_key: "tt0133093".into(),
                url: "https://cdn.example/matrix.mp4".into(),
                headers: Default::default(),
                resolution: None,
            },
            Some(2_000_000),
        )
        .await
        .unwrap();
    assert!(cache.invalidate(1, "tt0133093").await.unwrap());
    assert!(cache
        .get_valid(1, "tt0133093", crate::STREAM_LINK_CACHE_TTL_MS, Some(2_001_000))
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn local_search_fts_matches_prefixes_safely() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let repo = crate::LocalSearchRepository::new(db);

    repo.upsert_batch(
        1,
        vec![
            crate::LocalSearchEntry {
                media_type: "movie".into(),
                content_id: "tt0133093".into(),
                name: "The Matrix".into(),
                poster: Some("https://img.example/matrix.jpg".into()),
                release_info: Some("1999".into()),
                source_kind: "library".into(),
            },
            crate::LocalSearchEntry {
                media_type: "series".into(),
                content_id: "tt0944947".into(),
                name: "Game of Thrones".into(),
                poster: None,
                release_info: Some("2011".into()),
                source_kind: "catalog".into(),
            },
        ],
    )
    .await
    .unwrap();

    let hits = repo.search_prefix(1, "matr", 10).await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].content_id, "tt0133093");

    // Special characters must not break FTS5 syntax
    let odd_hits = repo.search_prefix(1, "game: (\"thrones\")", 10).await.unwrap();
    assert_eq!(odd_hits.len(), 1);
    assert_eq!(odd_hits[0].content_id, "tt0944947");
}

#[tokio::test]
async fn offline_downloads_lifecycle_and_recovery() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let repo = crate::DownloadsRepository::new(db);

    let created = repo
        .insert(
            1,
            crate::CreateOfflineDownloadInput {
                id: "dl-1".into(),
                content_id: "tt0133093".into(),
                content_type: "movie".into(),
                video_id: "tt0133093".into(),
                title: "The Matrix".into(),
                episode_title: None,
                season_number: None,
                episode_number: None,
                poster: None,
                backdrop: None,
                file_path: "C:/tmp/dl-1.mkv".into(),
                file_name: "dl-1.mkv".into(),
                source_kind: "http".into(),
                source_url: Some("https://cdn.example/matrix.mkv".into()),
                info_hash: None,
                file_idx: None,
                file_must_include: None,
                sources_json: "[]".into(),
                headers_json: "{}".into(),
                total_bytes: Some(1024),
            },
        )
        .await
        .unwrap();
    assert_eq!(created.status, crate::DOWNLOAD_STATUS_QUEUED);

    repo.update_state(
        "dl-1",
        crate::DOWNLOAD_STATUS_DOWNLOADING,
        Some(512),
        Some(1024),
        None,
        None,
        None,
    )
    .await
    .unwrap();

    // Unclean shutdown recovery marks downloading/queued rows paused for resume.
    let reset = repo.mark_interrupted_as_paused().await.unwrap();
    assert_eq!(reset, 1);

    let paused = repo.get("dl-1").await.unwrap().expect("exists");
    assert_eq!(paused.status, crate::DOWNLOAD_STATUS_PAUSED);
    assert_eq!(paused.bytes_downloaded, 512);

    let list = repo.list(1).await.unwrap();
    assert_eq!(list.len(), 1);

    let deleted = repo.delete("dl-1").await.unwrap();
    assert!(deleted.is_some());
    assert!(repo.list(1).await.unwrap().is_empty());
}

#[tokio::test]
async fn batch_mark_watched_and_library_upsert_are_atomic_and_complete() {
    let db = StorageDatabase::open_in_memory().await.unwrap();
    let wp = WatchProgressRepository::new(db.clone());
    let lib = LibraryRepository::new(db);

    let watched_count = wp
        .mark_watched_batch(
            1,
            vec![
                crate::MarkWatchedInput {
                    content_id: "tt0133093".into(),
                    content_type: "movie".into(),
                    video_id: "tt0133093".into(),
                    title: "The Matrix".into(),
                    poster: None,
                    backdrop: None,
                    season_number: None,
                    episode_number: None,
                    episode_title: None,
                    duration_ms: None,
                },
                crate::MarkWatchedInput {
                    content_id: "tt0903747".into(),
                    content_type: "series".into(),
                    video_id: "tt0903747:1:1".into(),
                    title: "Breaking Bad".into(),
                    poster: None,
                    backdrop: None,
                    season_number: Some(1),
                    episode_number: Some(1),
                    episode_title: None,
                    duration_ms: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(watched_count, 2);
    let keys = wp.list_watched_keys(1).await.unwrap();
    assert!(keys.contains(&"tt0133093".to_string()));
    assert!(keys.contains(&"tt0903747_s1e1".to_string()));
    assert_eq!(wp.mark_watched_batch(1, vec![]).await.unwrap(), 0);

    let lib_count = lib
        .upsert_items_batch(
            1,
            vec![
                LibraryItemInput {
                    content_id: "tt1375666".into(),
                    content_type: "movie".into(),
                    name: "Inception".into(),
                    poster: None,
                    banner: None,
                    logo: None,
                    description: None,
                    release_info: Some("2010".into()),
                    imdb_rating: None,
                    genres: vec!["Sci-Fi".into()],
                    addon_base_url: None,
                    saved_at_epoch_ms: None,
                },
                LibraryItemInput {
                    content_id: "tt0944947".into(),
                    content_type: "series".into(),
                    name: "Game of Thrones".into(),
                    poster: None,
                    banner: None,
                    logo: None,
                    description: None,
                    release_info: Some("2011".into()),
                    imdb_rating: None,
                    genres: vec!["Drama".into()],
                    addon_base_url: None,
                    saved_at_epoch_ms: None,
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(lib_count, 2);
    let items = lib.list_items(1).await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(lib.upsert_items_batch(1, vec![]).await.unwrap(), 0);
}

#[tokio::test]
async fn addon_manifest_cache_roundtrip_and_overwrite() {
    let db = StorageDatabase::open_in_memory().await.expect("open memory db");
    let addons = AddonRepository::new(db);

    assert!(addons
        .get_cached_manifest("https://example.test/manifest.json")
        .await
        .unwrap()
        .is_none());

    let manifest_v1 = r#"{"id":"org.test.addon","version":"1.0.0","name":"Test Addon"}"#;
    addons
        .upsert_cached_manifest("stremio://example.test", manifest_v1, 1_700_000_000_000)
        .await
        .unwrap();

    let hit_v1 = addons
        .get_cached_manifest("https://example.test/manifest.json")
        .await
        .unwrap()
        .expect("cached manifest v1");
    assert_eq!(hit_v1.manifest_url, "https://example.test/manifest.json");
    assert_eq!(hit_v1.manifest_json, manifest_v1);
    assert_eq!(hit_v1.updated_at_epoch_ms, 1_700_000_000_000);

    let manifest_v2 = r#"{"id":"org.test.addon","version":"2.0.0","name":"Test Addon v2"}"#;
    addons
        .upsert_cached_manifest(
            "https://example.test/manifest.json",
            manifest_v2,
            1_700_000_999_000,
        )
        .await
        .unwrap();

    let hit_v2 = addons
        .get_cached_manifest("https://example.test/manifest.json")
        .await
        .unwrap()
        .expect("cached manifest v2");
    assert_eq!(hit_v2.manifest_json, manifest_v2);
    assert_eq!(hit_v2.updated_at_epoch_ms, 1_700_000_999_000);
}
