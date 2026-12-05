use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::Path;
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

use super::client::AddonClient;
use super::models::{
    CatalogExtra, CatalogResponse, Manifest, ManifestCatalog, MetaResponse, PosterShape,
    StreamResponse, SubtitleResponse,
};
use super::url::{
    build_catalog_url, build_episode_video_id, build_subtitles_url, canonical_subtitle_type,
    encode_addon_path_segment, normalize_manifest_url,
};

#[derive(Default)]
struct MockState {
    last_uri: Option<String>,
    last_accept: Option<String>,
    last_cache_control: Option<String>,
}

async fn spawn_mock_addon() -> (String, Arc<Mutex<MockState>>) {
    let state = Arc::new(Mutex::new(MockState::default()));
    let s1 = Arc::clone(&state);
    let s2 = Arc::clone(&state);
    let s3 = Arc::clone(&state);
    let s4 = Arc::clone(&state);
    let s5 = Arc::clone(&state);

    let app = Router::new()
        .route(
            "/addon/manifest.json",
            get(move |headers: HeaderMap| async move {
                let mut guard = s1.lock().await;
                guard.last_accept = headers
                    .get("accept")
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);
                guard.last_cache_control = headers
                    .get("cache-control")
                    .and_then(|v| v.to_str().ok())
                    .map(ToOwned::to_owned);
                Json(json!({
                    "id": "org.nuvio.test",
                    "name": "Test Addon",
                    "version": "1.2.3",
                    "logo": "assets/logo.png",
                    "types": ["movie", "series"],
                    "idPrefixes": ["tt"],
                    "resources": [
                        "catalog",
                        { "name": "meta", "types": ["movie"], "idPrefixes": ["tt", "tmdb:"] },
                        "stream",
                        { "name": "subtitle", "types": [] }
                    ],
                    "catalogs": [
                        { "type": "movie", "id": "top", "extra": [{ "name": "skip" }] },
                        { "type": "movie", "id": "search_cat", "extra": [{ "name": "search", "isRequired": true }] }
                    ],
                    "unknownFutureField": { "nested": true }
                }))
            }),
        )
        .route(
            "/addon/catalog/{media_type}/{*rest}",
            get(move |Path((media_type, rest)): Path<(String, String)>| async move {
                let mut guard = s2.lock().await;
                guard.last_uri = Some(format!("/addon/catalog/{media_type}/{rest}"));
                Json(json!({
                    "metas": [
                        {
                            "id": "tt0133093",
                            "type": "movie",
                            "name": "The Matrix",
                            "background": "https://img/bg.jpg",
                            "posterShape": "landscape",
                            "imdbRating": 8.7
                        },
                        {
                            "id": "tt0133093",
                            "type": "movie",
                            "name": "The Matrix Duplicate"
                        },
                        {
                            "id": "",
                            "type": "movie",
                            "name": "Invalid Blank Id"
                        },
                        {
                            "id": "tt0234215",
                            "type": "movie",
                            "name": "The Matrix Reloaded",
                            "posterShape": "square"
                        }
                    ]
                }))
            }),
        )
        .route(
            "/addon/meta/{media_type}/{id}",
            get(move |Path((media_type, id)): Path<(String, String)>| async move {
                let mut guard = s3.lock().await;
                guard.last_uri = Some(format!("/addon/meta/{media_type}/{id}"));
                Json(json!({
                    "data": {
                        "meta": {
                            "id": "tt0133093",
                            "type": "movie",
                            "name": "The Matrix",
                            "director": "Lana Wachowski, Lilly Wachowski",
                            "videos": [
                                { "id": "tt0133093:1:1", "title": "Pilot", "season": 1, "episode": 1, "runtime": "45 min" }
                            ]
                        }
                    }
                }))
            }),
        )
        .route(
            "/addon/stream/{media_type}/{id}",
            get(move |Path((media_type, id)): Path<(String, String)>| async move {
                let mut guard = s4.lock().await;
                guard.last_uri = Some(format!("/addon/stream/{media_type}/{id}"));
                Json(json!({
                    "streams": [
                        { "name": "Dead Stream", "title": "Nothing playable" },
                        {
                            "name": "1080p",
                            "title": "Direct HTTP",
                            "url": "https://cdn.example.com/movie.mkv",
                            "behaviorHints": {
                                "videoSize": "1234567",
                                "proxyHeaders": { "request": { "Referer": "https://example.com" } }
                            }
                        },
                        { "name": "Torrent", "infoHash": "0123456789abcdef", "fileIdx": "2" },
                        { "name": "YouTube", "ytId": "  dQw4w9WgXcQ  " }
                    ]
                }))
            }),
        )
        .route(
            "/addon/subtitles/{media_type}/{*rest}",
            get(move |Path((media_type, rest)): Path<(String, String)>| async move {
                let mut guard = s5.lock().await;
                guard.last_uri = Some(format!("/addon/subtitles/{media_type}/{rest}"));
                Json(json!({
                    "subtitles": [
                        { "url": "   ", "lang": "eng" },
                        { "url": "https://subs.example.com/1.srt", "languageCode": "ENG", "label": "English SDH" },
                        { "id": "custom_2", "url": "https://subs.example.com/2.vtt" }
                    ]
                }))
            }),
        );

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr: SocketAddr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/addon"), state)
}

#[test]
fn normalizes_manifest_urls_and_preserves_queries() {
    assert_eq!(
        normalize_manifest_url("stremio://torrentio.strem.fun/sort=quality?apikey=123#frag")
            .unwrap()
            .as_str(),
        "https://torrentio.strem.fun/sort=quality/manifest.json?apikey=123"
    );
    assert_eq!(
        normalize_manifest_url("v3-cinemeta.strem.io/")
            .unwrap()
            .as_str(),
        "https://v3-cinemeta.strem.io/manifest.json"
    );
    assert_eq!(
        AddonClient::normalize_base_url("https://example.com/addon/manifest.json?token=abc")
            .unwrap()
            .as_str(),
        "https://example.com/addon?token=abc"
    );
}

#[test]
fn percent_encodes_stremio_path_segments() {
    assert_eq!(
        encode_addon_path_segment("tt0944947:1:1"),
        "tt0944947%3A1%3A1"
    );
    assert_eq!(
        encode_addon_path_segment("Sci-Fi & Fantasy~2026_1.0"),
        "Sci-Fi%20%26%20Fantasy~2026_1.0"
    );
}

#[test]
fn builds_catalog_and_subtitle_urls_preserving_query() {
    let cat_url = build_catalog_url(
        "https://addon.test/manifest.json?key=xyz",
        "movie",
        "top:featured",
        Some("matrix reloaded"),
        Some("Action & Sci-Fi"),
        Some(100),
    )
    .unwrap();
    assert_eq!(
        cat_url.as_str(),
        "https://addon.test/catalog/movie/top%3Afeatured/search=matrix%20reloaded&genre=Action%20%26%20Sci-Fi&skip=100.json?key=xyz"
    );

    let sub_url = build_subtitles_url(
        "https://addon.test/manifest.json?key=xyz",
        "TV",
        "tt0944947:1:2",
        Some("8e245d9679d31e12"),
        Some(734_003_200),
        Some("show s01e02.mkv"),
    )
    .unwrap();
    assert_eq!(
        sub_url.as_str(),
        "https://addon.test/subtitles/series/tt0944947%3A1%3A2/videoHash=8e245d9679d31e12&videoSize=734003200&filename=show%20s01e02.mkv.json?key=xyz"
    );
    assert_eq!(canonical_subtitle_type("TV"), "series");
    assert_eq!(
        build_episode_video_id("tt0944947", Some(1), Some(2)),
        "tt0944947:1:2"
    );
}

#[test]
fn evaluates_manifest_capabilities_and_catalog_kinds() {
    let manifest_json = json!({
        "id": "test.id",
        "name": "Test",
        "version": "1.0.0",
        "types": ["movie", "series"],
        "idPrefixes": ["tt"],
        "resources": [
            "catalog",
            { "name": "meta", "types": ["movie"], "idPrefixes": ["tmdb:"] },
            { "name": "subtitle", "types": [] }
        ],
        "catalogs": [
            { "type": "movie", "id": "home_cat", "extra": [{ "name": "skip", "isRequired": false }] },
            { "type": "movie", "id": "search_cat", "extra": [{ "name": "search", "isRequired": true }] },
            { "type": "movie", "id": "genre_cat", "extra": [{ "name": "genre", "isRequired": true, "options": ["Action"] }] },
            { "type": "movie", "id": "bad_genre", "extra": [{ "name": "genre", "isRequired": true, "options": [] }] }
        ]
    });

    let manifest = Manifest::from_json_value(&manifest_json, Some("https://a.test/manifest.json")).unwrap();
    assert!(manifest.supports_resource("catalog", "movie", "tt123"));
    assert!(!manifest.supports_resource("catalog", "movie", "tmdb:123"));
    assert!(manifest.supports_resource("meta", "movie", "tmdb:123"));
    assert!(!manifest.supports_resource("meta", "series", "tmdb:123"));
    assert!(manifest.supports_resource("subtitles", "tv", "tt123"));

    assert!(manifest.catalogs[0].is_home_catalog());
    assert!(!manifest.catalogs[0].is_search_catalog());
    assert!(manifest.catalogs[0].is_discover_catalog());

    assert!(!manifest.catalogs[1].is_home_catalog());
    assert!(manifest.catalogs[1].is_search_catalog());
    assert!(!manifest.catalogs[1].is_discover_catalog());

    assert!(manifest.catalogs[2].is_discover_catalog());
    assert!(!manifest.catalogs[3].is_discover_catalog());
}

#[test]
fn meta_root_fallback_and_stream_filtering_work() {
    let root_meta: Value = json!({ "id": "tt1", "type": "movie", "name": "Direct Root" });
    let parsed = MetaResponse::from_json_value(&root_meta).unwrap();
    assert_eq!(parsed.meta.name, "Direct Root");

    let catalog_raw = json!({
        "metas": [
            { "id": "tt1", "type": "movie", "name": "One" },
            { "id": "tt1", "type": "movie", "name": "One Dup" }
        ]
    });
    let cat = CatalogResponse::from_json_value(&catalog_raw, Some(0), true).unwrap();
    assert_eq!(cat.raw_item_count, 2);
    assert_eq!(cat.metas.len(), 1);
    assert_eq!(cat.next_skip, Some(2));

    let streams_raw = json!({
        "streams": [
            { "name": "Invalid" },
            { "nzbUrl": " https://nzb.test/1.nzb " },
            { "clientResolve": { "type": "rd", "infoHash": "abc" } }
        ]
    });
    let streams = StreamResponse::from_json_value(&streams_raw).unwrap();
    assert_eq!(streams.streams.len(), 2);

    let meta_with_trailers = json!({
        "meta": {
            "id": "tt0133093",
            "type": "movie",
            "name": "The Matrix",
            "trailers": [
                { "source": "vKQi3bBA1y8", "type": "Trailer" }
            ],
            "trailerStreams": [
                { "title": "The Matrix Trailer", "ytId": "vKQi3bBA1y8" },
                { "title": "Theatrical Teaser", "ytId": "m8e-FF8MsqU" }
            ]
        }
    });
    let parsed_trailers = MetaResponse::from_json_value(&meta_with_trailers).unwrap();
    assert_eq!(parsed_trailers.meta.trailers.len(), 2);
    assert_eq!(parsed_trailers.meta.trailers[0].key, "vKQi3bBA1y8");
    assert_eq!(parsed_trailers.meta.trailers[1].key, "m8e-FF8MsqU");
    assert_eq!(parsed_trailers.meta.trailers[1].name, "Theatrical Teaser");

    let subs_raw = json!({
        "subtitles": [
            { "url": "" },
            { "url": "https://s.test/1.srt", "label": "English" }
        ]
    });
    let subs = SubtitleResponse::from_json_value(&subs_raw, Some("opensubs")).unwrap();
    assert_eq!(subs.subtitles.len(), 1);
    assert_eq!(subs.subtitles[0].id, "opensubs_1");
    assert_eq!(subs.subtitles[0].lang, "english");
}

#[tokio::test]
async fn addon_client_queries_mock_http_server_correctly() {
    let (base_url, state) = spawn_mock_addon().await;
    let client = AddonClient::new();

    let manifest = client.fetch_manifest(&base_url, true).await.expect("manifest");
    assert_eq!(manifest.id, "org.nuvio.test");
    assert_eq!(
        manifest.logo.as_deref(),
        Some(format!("{base_url}/assets/logo.png").as_str())
    );
    {
        let guard = state.lock().await;
        assert_eq!(guard.last_accept.as_deref(), Some("application/json"));
        assert_eq!(guard.last_cache_control.as_deref(), Some("no-cache"));
    }

    let catalog = client
        .fetch_catalog(&base_url, "movie", "top", None, Some("Sci-Fi"), Some(20), true, false)
        .await
        .expect("catalog");
    assert_eq!(catalog.raw_item_count, 4);
    assert_eq!(catalog.metas.len(), 2);
    assert_eq!(catalog.next_skip, Some(24));
    assert_eq!(catalog.metas[0].poster_shape, PosterShape::Landscape);
    assert_eq!(catalog.metas[0].banner.as_deref(), Some("https://img/bg.jpg"));
    assert_eq!(catalog.metas[0].imdb_rating.as_deref(), Some("8.7"));
    assert_eq!(catalog.metas[1].poster_shape, PosterShape::Square);

    let meta = client
        .fetch_meta(&base_url, "movie", "tt0133093", false)
        .await
        .expect("meta");
    assert_eq!(meta.meta.name, "The Matrix");
    assert_eq!(meta.meta.director, vec!["Lana Wachowski", "Lilly Wachowski"]);
    assert_eq!(meta.meta.videos[0].runtime_minutes, Some(45));

    let streams = client
        .fetch_episode_streams(&base_url, "series", "tt0944947", Some(1), Some(2), false)
        .await
        .expect("streams");
    assert_eq!(streams.streams.len(), 3);
    assert!(streams.streams[0].behavior_hints.as_ref().unwrap().not_web_ready);
    assert_eq!(streams.streams[0].behavior_hints.as_ref().unwrap().video_size, Some(1234567));
    assert_eq!(streams.streams[1].file_idx, Some(2));
    assert_eq!(streams.streams[2].yt_id.as_deref(), Some("dQw4w9WgXcQ"));

    let subs = client
        .fetch_subtitles(
            &base_url,
            "tv",
            "tt0944947:1:2",
            Some("hash123"),
            Some(999),
            Some("ep.mkv"),
            Some("sub_addon"),
            false,
        )
        .await
        .expect("subtitles");
    assert_eq!(subs.subtitles.len(), 2);
    assert_eq!(subs.subtitles[0].lang, "eng");
    assert_eq!(subs.subtitles[1].lang, "unknown");
    assert_eq!(subs.subtitles[1].id, "custom_2");
    let guard = state.lock().await;
    assert_eq!(
        guard.last_uri.as_deref(),
        Some("/addon/subtitles/series/tt0944947:1:2/videoHash=hash123&videoSize=999&filename=ep.mkv.json")
    );
    let _ = CatalogExtra::default();
    let _ = ManifestCatalog::default();
}

#[test]
fn cinemeta_real_manifest_yields_home_catalogs_with_exact_camel_case_dto() {
    let raw = json!({
        "id": "com.linvo.cinemeta",
        "version": "3.0.14",
        "description": "The official addon for movie and series catalogs",
        "name": "Cinemeta",
        "resources": ["catalog", "meta", "addon_catalog"],
        "types": ["movie", "series"],
        "idPrefixes": ["tt"],
        "catalogs": [
            {
                "type": "movie",
                "id": "top",
                "name": "Popular",
                "extra": [
                    { "name": "genre", "options": ["Action", "Drama"] },
                    { "name": "search" },
                    { "name": "skip" }
                ],
                "extraSupported": ["search", "genre", "skip"]
            },
            {
                "type": "series",
                "id": "top",
                "name": "Popular",
                "extra": [
                    { "name": "genre", "options": ["Comedy"] },
                    { "name": "search" },
                    { "name": "skip" }
                ]
            },
            {
                "type": "movie",
                "id": "year",
                "name": "New",
                "extra": [
                    { "name": "genre", "options": ["2026"], "isRequired": true },
                    { "name": "skip" }
                ],
                "extraRequired": ["genre"]
            },
            {
                "type": "movie",
                "id": "imdbRating",
                "name": "Featured",
                "extra": [
                    { "name": "genre", "options": ["Action"] },
                    { "name": "skip" }
                ]
            },
            {
                "type": "series",
                "id": "last-videos",
                "name": "Last videos",
                "extra": [
                    { "name": "lastVideosIds", "isRequired": true, "optionsLimit": 100 }
                ],
                "extraRequired": ["lastVideosIds"]
            },
            {
                "type": "movie",
                "id": "omitted-extra",
                "name": "Default Curated"
            },
            {
                "type": "movie",
                "id": "null-extra",
                "name": null,
                "extra": null
            },
            {
                "type": "movie",
                "id": "legacy-required-only",
                "name": "Legacy Required",
                "extraRequired": ["genre"]
            }
        ],
        "behaviorHints": { "newEpisodeNotifications": true }
    });

    let manifest =
        Manifest::from_json_value(&raw, Some("https://v3-cinemeta.strem.io/manifest.json"))
            .expect("Cinemeta manifest should parse cleanly");

    let home = manifest.home_catalogs();
    let keys: Vec<(&str, &str)> = home
        .iter()
        .map(|h| (h.media_type.as_str(), h.catalog_id.as_str()))
        .collect();

    assert_eq!(
        keys,
        vec![
            ("movie", "top"),
            ("series", "top"),
            ("movie", "imdbRating"),
            ("movie", "omitted-extra"),
            ("movie", "null-extra"),
        ]
    );
    assert!(home.iter().all(|h| h.is_home_catalog));
    assert!(home[0].supports_skip);
    assert!(!home[3].supports_skip);

    let dto_json = serde_json::to_value(&home).expect("serialize home_catalogs");
    assert_eq!(dto_json[0]["catalogId"], "top");
    assert_eq!(dto_json[0]["mediaType"], "movie");
    assert_eq!(dto_json[0]["name"], "Popular");
    assert_eq!(dto_json[0]["isHomeCatalog"], true);
    assert_eq!(dto_json[0]["supportsSkip"], true);
    assert_eq!(dto_json[4]["name"], "null-extra");

    let manifest_json = serde_json::to_value(&manifest).expect("serialize manifest");
    assert_eq!(manifest_json["catalogs"][2]["extra"][0]["isRequired"], true);
    assert_eq!(manifest_json["catalogs"][0]["extra"][0]["isRequired"], false);
}
