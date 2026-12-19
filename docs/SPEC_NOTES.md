# Nuvio Reference Specification Notes (`docs/SPEC_NOTES.md`)

Clean-room specification summary derived from the upstream Nuvio reference application (`commonMain` and `desktopMain`, including its player overlay UI and Windows native player bridge) and Stremio addon protocol conventions.

---

## 1. Stremio Addon Protocol & JSON Schemas

All addon JSON parsers ignore unknown keys (`ignoreUnknownKeys = true`), send `Accept: application/json` (`Cache-Control: no-cache` on forced refresh), and strip `Accept-Encoding` so transport handles compression. Manifest URLs normalize `stremio://` (or bare host) to `https://`, strip `#fragment`, ensure `/manifest.json` before `?query`, and preserve query strings on all resource requests.

### 1.1 Endpoint Patterns

Let `baseUrl = manifestUrl.substringBefore("?").removeSuffix("/manifest.json")` and `query` be `"?$rawQuery"` if non-blank. Path segments (`id`, `catalogId`, `search`, `genre`, `videoHash`, `filename`) are UTF-8 RFC-3986 percent-encoded (`a-z`, `A-Z`, `0-9`, `-`, `_`, `.`, `~` unreserved; uppercase `%XX`, e.g., `:` → `%3A`).

| Resource | URL Pattern | Notes |
| --- | --- | --- |
| **Manifest** | `GET <baseUrl>/manifest.json[?query]` | 60s HTTP timeout; IPv4-first DNS on desktop. |
| **Catalog** | `GET <baseUrl>/catalog/<type>/<encodedId>[/<extra>].json[?query]` | `<extra>` pairs joined by `&` in order: `search=...`, `genre=...`, `skip=<n>` (omitted if `skip <= 0`). Pagination page size `100`; stops after `3` consecutive duplicate pages. |
| **Meta** | `GET <baseUrl>/meta/<type>/<encodedId>.json[?query]` | Converts `tmdb:...` → IMDb ID (5s timeout) first when possible; tries matching meta addons sequentially (5s per-addon timeout); falls back to standalone TMDB. |
| **Stream** | `GET <baseUrl>/stream/<type>/<encodedVideoId>.json[?query]` | Series episodes use `<contentId>:<season>:<episode>`. Skipped if `meta.videos[].streams` already contains embedded streams for `videoId`. |
| **Subtitles** | `GET <baseUrl>/subtitles/<canonicalType>/<encodedVideoId>[/<extra>].json[?query]` | Matches manifest resource `"subtitles"` or `"subtitle"`, maps `"tv"` → `"series"`. `<extra>` joined by `&`: `videoHash=...`, `videoSize=<bytes>`, `filename=...`. Queried in parallel (10s timeout). |
| **Tracking** *(ext.)* | `GET <baseUrl>/<"player" \| "library">/<type>/<encodedId>/<k=v&...>.json[?query]` | Nuvio extension; requires user consent on addon install; `Cache-Control: no-cache`, 10s timeout. |

### 1.2 Expected JSON Fields

- **Manifest**:
  - Required: `id`, `name`, `version` (non-blank strings).
  - Optional: `description`, `logo` (resolved relative to `manifestUrl`), `types[]`, `idPrefixes[]`.
  - `resources[]`: string name (`"catalog"`, `"meta"`, `"stream"`, `"subtitles"`, `"player"`, `"library"`) or `{ name, types[], idPrefixes[] }` (falling back to top-level `types`/`idPrefixes`).
  - `catalogs[]`: `{ type, id, name?, extra?: [{ name, isRequired?, options?, optionsLimit? }] }`.
    - Home catalogs require `extra.none { it.isRequired }`; Search catalogs require `search`; Discover catalogs disallow required `search` and only allow required `genre` if `options` is non-empty.
  - `behaviorHints`: `{ configurable?, configurationRequired?, adult?, p2p? }`.
- **Catalog** (`{ metas: [...] }`):
  - Item required: `id`, `type`, `name` (deduplicated by `"$type:$id"`, tracking raw count before dedup for `nextSkip`).
  - Item optional: `poster`, `banner` (fallback `background` → `landscapePoster`), `background`, `landscapePoster`, `logo`, `posterShape` (`"square"` | `"landscape"` | default `"poster"`), `description`, `releaseInfo`, `released`, `imdbRating`, `genres[]`, `runtime`, `status`.
- **Meta** (`root.meta` | `root.data.meta` | `root.data` | `root`):
  - Required: `id`, `type`, `name`.
  - Optional: `imdb_id`, `poster`, `background` (fallback `landscapePoster`), `logo`, `description`, `releaseInfo`, `lastAirDate`, `status`, `imdbRating`, `runtime`, `genres[]`, `country`, `awards`, `language`, `website`, `ageRating` (also checks `app_extras.certificationLocal` / `certification`), `behaviorHints { hasScheduledVideos?, defaultVideoId? }`.
  - People/Links: `links[] { name, category, url }`, `director` / `writer` / `cast` (supports string arrays, CSV strings, `app_extras.{directors, writers, cast[{ name, character, photo }]}`, and `links` categories).
  - Extras/Trailers: `app_extras.seasonPosters` / `seasonPosterByNumber` (map or array), `trailers[]` (`key` | `source` | `ytId` | `ytid`, `id`, `name`, `site`, `size`, `type`, `official`, `published_at`/`publishedAt`, `seasonNumber`).
  - `videos[]` (requires `id` + `title`/`name`): `released`, `available` (default `true`), `thumbnail`, `seasonPoster` (`season_poster_path`), `season`, `episode`, `overview`/`description`, `runtime` (parsed to minutes), `rating` (`> 0.0`), `imdb_id` (`tt\d+`), `imdbSeason`, `imdbEpisode`, optional embedded `streams[]`.
- **Stream** (`{ streams: [...] }`):
  - Kept if any of `url`, `infoHash`, `externalUrl`, `ytId`, `nzbUrl`, or `clientResolve` is present.
  - Fields: `name`, `title`, `description` (falls back to `title`), `url` (`magnet:`/`torrent://` treated as P2P), `infoHash`, `fileIdx`, `externalUrl`, `ytId`, `sources[]` (`tracker:...`), `type` (lowercased, e.g., `"hls"`, `"dash"`), `nzbUrl`, `servers[]`, `fileMustInclude`.
  - `behaviorHints`: `{ bingeGroup?, notWebReady?, videoHash?, videoSize?, filename?, proxyHeaders?: { request?, response? } }` (`proxyHeaders` implies `notWebReady = true`).
  - `clientResolve`: `{ type?, infoHash?, fileIdx?, magnetUri?, sources?, torrentName?, filename?, mediaType?, mediaId?, mediaOnlyId?, title?, season?, episode?, service?, serviceIndex?, serviceExtension?, isCached?, stream? }`.
- **Subtitles** (`{ subtitles: [...] }`):
  - Item requires non-blank `url`; parses `lang` (fallback `language` → `languageCode` → `locale` → `label` → `"unknown"`), `id` (fallback `"${addonId}_$index"`), `label`.

---

## 2. Per-Profile Local Entities & Desktop Persistence

### 2.1 Desktop Storage Mechanism
- Root config dir (`DesktopStorage`): `%APPDATA%\Nuvio` (Windows), `~/Library/Application Support/Nuvio` (macOS), `$XDG_CONFIG_HOME/nuvio` or `~/.config/nuvio` (Linux).
- Cache dir: `%LOCALAPPDATA%\Nuvio\Cache` (Windows), `~/Library/Caches/Nuvio` (macOS), `$XDG_CACHE_HOME/nuvio` or `~/.cache/nuvio` (Linux).
- Reference stores each domain in `<name>.properties` (`java.util.Properties`) with primitives or JSON payloads; `nuvio-rs` maps these cleanly into SQLite tables in `nuvio-storage`.
- Profile scoping uses `<baseKey>_<profileId>` (`profileId` `1..6`, default `1`). Switching profiles reloads profile-scoped repositories.

### 2.2 Profile & Per-Profile Entities
- **Profiles** (`nuvio_profiles` global + `nuvio_profile_pin_cache` per profile):
  - Up to `6` profiles: `id`, `user_id`, `profile_index` (`1..6`), `name`, `avatar_color_hex`, `avatar_id`, `avatar_url`, `profile_background_id`, `profile_background_url`, `uses_primary_addons`, `uses_primary_plugins`, `pin_enabled`, `pin_locked_until`, `created_at`, `updated_at`, plus `activeProfileIndex`, `hasEverSelectedProfile`, `rememberLastProfileEnabled`.
  - PIN cache stores `{ salt, digest (SHA-256 of "profile:$idx:$salt:$pin"), profileUpdatedAt }`.
- **Installed Addons & Catalog Settings** (`nuvio_addons`, `nuvio_home_catalog_settings`, `nuvio_discover_selection`):
  - `installed_addon_urls_<profileId>`: ordered list of normalized manifest URLs.
  - `addon_enabled_states_<profileId>`: map of `manifestUrl → bool`. Secondary profiles with `uses_primary_addons = true` read from profile `1`. Manifests are fetched/refreshed dynamically over HTTP rather than persisted in the addon list store.
  - Home catalog settings: `heroEnabled`, `showCatalogType`, `hideUnreleasedContent`, and ordered `items[] { key, customTitle, enabled, heroSourceEnabled, order }`.
- **Watch Progress, Continue Watching & Watched Items** (`nuvio_watch_progress`, `nuvio_continue_watching_preferences`, `nuvio_watched`):
  - Progress entry key: `"${contentId}_s${season}e${episode}"` (or `contentId`). Fields: `contentType`, `parentMetaId`, `parentMetaType`, `videoId`, `title`, `logo`, `poster`, `background`, `seasonNumber`, `episodeNumber`, `episodeTitle`, `episodeThumbnail`, `lastPositionMs`, `durationMs`, `lastUpdatedEpochMs`, `providerName`, `providerAddonId`, `lastStreamTitle`, `lastStreamSubtitle`, `pauseDescription`, `lastSourceUrl`, `isCompleted`, `progressPercent`, `source`, `trackingProviderId`, `trackingProviderItemId`, `trackingSourceUrl`, `progressKey`, `excludedNextUpSeasons[]`, plus sync metadata (`lastSuccessfulPushEpochMs`, `deltaCursorEventId`, `dirtyProgressKeys`).
  - Rules: stored only if `positionMs >= 1_000ms` and not a short placeholder (`1ms..120_999ms`); marked completed at `>= 90%` (or `isEnded`); resumable if incomplete and `positionMs > 0` or `progressPercent > 0`.
  - Continue Watching prefs: visibility, card style (`Card`/`Wide`/`Poster`), `upNextFromFurthestEpisode`, `use_episode_thumbnails_in_cw`, `show_unaired_next_up`, `blur_continue_watching_next_up`, `dismissedNextUpKeys`, `showResumePromptOnLaunch`, `sort_mode`, `click_action`.
  - Watched store: `items[]` keyed by `"$type:$id:${season:-1}:${episode:-1}"`, `fullyWatchedSeriesKeys`, `expandedSiblingKeys`, sync dirty keys, and `providerPayloads`.
- **Library & Collections** (`nuvio_library`, `nuvio_library_display_settings`, `nuvio_collections`):
  - `LibraryItem` (keyed by `"$type:$id"`): metadata (`id`, `type`, `name`, `poster`, `banner`, `logo`, `description`, `releaseInfo`, `imdbRating`, `genres`, `posterShape`), `addonBaseUrl`, `listKeys`, `traktRank`, `listRanks`, `imdbId`, `tmdbId`, `traktId`, `mediaCategory`, `rawPosterUrl`, `landscapePoster`, tracking provider fields, `savedAtEpochMs`, plus pending sync upsert/delete keys.
  - Library display: `layout_mode` (`HORIZONTAL`/`VERTICAL`), `sort_option`, `selected_section_key`, `selected_type`.
  - `Collection`: `{ id, title, backdropImageUrl, pinToTop, viewMode, showAllTab, folders: [{ sources, catalogSources }] }`.
- **Playback, Subtitle, Quality, & Theme Settings** (`nuvio_player_settings`, `nuvio_player_track_preferences`, `nuvio_autosync_settings`, `nuvio_debrid_settings`, `torrent_settings`, `nuvio_stream_badge_settings`, `nuvio_theme_settings`, `nuvio_poster_card_style`):
  - **Playback/UI**: `resize_mode` (`Fit`/`Fill`/`Zoom`/`Stretch`), `hold_to_speed_enabled`, `hold_to_speed_value` (`1.0..4.0`), `pause_overlay_enabled`, `show_loading_overlay`, `show_player_loading_status`, `show_parental_guide`, `chapter_title_enabled`, `decoder_priority`, `map_dv7_to_hevc`, `nvidia_rtx_super_resolution_enabled`, `nvidia_rtx_hdr_enabled`, buffer/VOD cache sizing.
  - **Audio/Subtitle Preferences**: `preferred_audio_language`, `secondary_preferred_audio_language`, `preferred_subtitle_language`, `secondary_preferred_subtitle_language`, `subtitle_strip_sdh`, `subtitle_use_forced_subtitles`, `subtitle_show_only_preferred_languages`, `addon_subtitle_startup_mode`, `use_libass`, styling (`subtitle_font_size_sp` `6..40`, `subtitle_bold`, `subtitle_text_color`, `subtitle_background_color`, `subtitle_outline_color`/`enabled`/`width`, `subtitle_bottom_offset` `0..200`, `subtitle_appearance` for `fontId`/`backgroundRadius`/`shadowEnabled`/`shadowOpacity`/`shadowSize`/`customizeAss`, `subtitle_ass_style`).
  - **Per-Content Track Memory** (`nuvio_player_track_preferences`, keyed `$field|$contentId`): last selected `subtitle_type` (`INTERNAL`/`ADDON`/`DISABLED`), track IDs/languages/names, addon subtitle URL/ID, `audio_*`, `subtitle_delay_ms`, `audio_delay_ms`.
  - **Skip & Auto-Play**: `skip_intro_enabled`, `auto_skip_segment_types` (`intro`, `recap`, `outro`, `movie-credits`), `auto_skip_movie_credits`, `auto_skip_post_credits`, `intro_submit_enabled`, `introdb_api_key`, `animeskip_enabled`, `animeskip_client_id`, `stream_auto_play_mode` (`MANUAL`/`FIRST_STREAM`/`REGEX_MATCH`), source filters/regex/timeout, fallback on failure (`max_sources`, `startup_timeout_seconds`), `stream_auto_play_next_episode_enabled`, `stream_auto_play_prefer_binge_group`, `next_episode_threshold_mode` (`PERCENTAGE`/`MINUTES_BEFORE_END`) + thresholds, `preload_next_episode_sources`, `stream_reuse_last_link_enabled`/`cache_hours`.
  - **Debrid / P2P / Theme**: Debrid provider keys, quality/DV/HDR/codec filters, sort mode, max results, template formatting; P2P `p2p_enabled`, `enable_upload`, `hide_torrent_stats`, `torrent_profile`, `cache_size`; Theme `selected_theme`, `custom_theme_colors`, `amoled_enabled`, `desktop_navigation_layout` (`Sidebar`/`TopBar`), poster card style/hover trailer preview settings.

---

## 3. Desktop Player Controls & Overlay Features

### 3.1 Desktop Architecture & Bridge
- **Backend (`libmpv-2.dll`)**: Configured with `osc=no`, `keep-open=yes`, `sub-ass-override=no`, `volume-max=200`, `vo=gpu-next,gpu,`, `tone-mapping=bt.2390`, `demuxer-max-bytes=150MiB`, `demuxer-max-back-bytes=50MiB`, `demuxer-seekable-cache=yes`, and optional NVIDIA D3D11 RTX Super Resolution / RTX HDR.
- **Overlay**: Transparent WebView2 (`controls.html` / `controls.js` / `controls.css` / `party.js`) layered over the native video surface.
  - Native pushes playback/track updates (`window.playerUpdate`) on a 500ms timer (`250ms` state snapshot polling) and structural UI state (`window.playerControls`).
  - WebView posts user actions (`{ type, value }`) back to native/app handlers.
  - Chrome auto-hides after `3500ms` idle; cursor hides after `3000ms` when chrome is hidden.

### 3.2 Controls, Tracks, Subtitles, Skip, Aspect Ratio & Errors
- **Transport & Navigation**:
  - Play/Pause (`Space`, `K`, click; `220ms` double-click fullscreen disambiguation); Hold-to-speed (`220ms` mouse hold or `Space` hold, `1.0x–4.0x`).
  - Timeline scrubber with buffered bar and `.chapter-mark` indicators (`#chaptersModal` chapter list). Keyboard/mouse seeks: `±10s` (`J`/`L`/Arrows/mouse buttons 3 & 4), `±1s` fine seek (`Shift+Arrows`/`J`/`L`), `±5s` wheel seek. *(No hover seek preview thumbnails are implemented.)*
  - Playback speed modal (`0.25x`–`2.0x` presets, native `0.25x–4.0x` clamp, `` ` ``, `Shift+,`/`.`, `/`).
  - Volume slider (`0–200%`), Mute (`M`), `±5%` keyboard/wheel up to `100%`, persisted volume.
  - Borderless fullscreen (`F`, `F11`, double-click), Desktop PiP window (`P`, edge resize + lock), Pause metadata overlay (after `5000ms` paused), Opening overlay (artwork/logo/loading status/P2P stats), Parental Guide overlay, Stream Info modal, Episodes drawer (`E`, season filter, unwatched blur, stream picker), Next Episode card + auto-play countdown (`Shift+N`), Source switcher (`Q`, addon filters, virtualized rows, P2P consent), and Watch Party (`#partyModal` with 6-char room code, host-only mode, chat, 250ms drift sync).
- **Audio & Subtitle Track Selection**:
  - Audio modal (`A`, `B` to cycle): lists tracks with channel layout & codec (`E-AC-3-JOC`, `TrueHD`, `DTS-HD`, `AAC`, `Opus`), auto-selects by primary/secondary `alang`, persists per-content track choice.
  - Subtitle modal (`S`, `V` to toggle): 3-rail UI (**Languages** with `__off__`/None, **Subtitles** merging internal tracks + addon subtitles with format/Forced/Auto-synced badges, and **Style**). Selecting an external/addon sub clears prior external tracks (`sub-remove`) and runs `sub-add <url> select`.
- **Subtitle Styling, Delay & Auto-Sync**:
  - Style controls: custom/built-in `.ttf`/`.otf` fonts (`sub-font`/`sub-fonts-dir`), size `6..40sp` (`sub-font-size`), bold, text/background/outline colors & opacities, drop shadow (`sub-shadow-*`, `sub-blur`), bottom offset (`sub-pos`), `sub-filter-sdh`, and separate ASS/SSA override toggle (`sub-ass-override`: `no` / `scale` / `force`).
  - Delay & Sync: manual `sub-delay` (`-60s..+60s` in `100ms` steps, `G`/`H`), **Cue Capture** (captures timestamp, parses cues, sets `delay = captured - cueStart - 300ms`), and desktop **AutoSync** (`AutoSyncMpvCoordinator` + `DesktopAudioSyncFallback` spoken-audio spot recognition). *(Desktop `NativePlayerController` does not enable audio delay, audio amplification, or night mode.)*
- **Skip Intro / Outro / Recap / Credits**:
  - `#skipPrompt` appears during active intervals (`Skip Intro`, `Skip Recap`, `Skip Outro`, `Skip Credits`, `Skip to post-credits`), auto-hides after `10s` with a progress bar when chrome is hidden, and seeks on click or `Enter`.
  - Auto-skip automatically seeks once per interval key when enabled for that `AutoSkipSegmentType` and shows a toast.
  - `#submitIntroModal` (header flag button) lets users with an IntroDB API key capture timestamps and submit `intro`/`recap`/`outro` segments for series with an IMDb ID.
- **Aspect Ratio / Resize Modes**:
  - Desktop cycles **`Fit`** (`keepaspect=yes, panscan=0.0`) → **`Zoom`** (`keepaspect=yes, panscan=1.0`, also used for `Fill`) → **`Stretch`** (`keepaspect=no, panscan=0.0`) → `Fit`.
- **Error Handling & Fallback Chain**:
  1. `libmpv` automatic HTTP reconnect via `stream-lavf-o` (`reconnect=1`, HTTP `408`/`429`/`5xx`, max delay `15s`).
  2. `MPV_EVENT_END_FILE` errors trigger: expired link / server source refresh → Usenet next-release fallback → auto-play next-source fallback (up to `max_sources` before `initialLoadCompleted`, including startup timeout).
  3. Terminal failures clear failed cached links and show `#playbackError` overlay with "Go back". Native controller serializes attach/teardown with bounded `5s`/`10s` watchdogs.

---

## 4. External Metadata, Skip & Sync Integrations

| Service | Auth / Config | Primary Endpoints & Purpose |
| --- | --- | --- |
| **TMDB** | `?api_key=...` (`TmdbSettings.apiKey` or `TmdbConfig.API_KEY`); base `https://api.themoviedb.org/3/`, images `https://image.tmdb.org/t/p/{w300,w500,w780,w1280,original}` | `find/{imdbId}`, `{movie\|tv}/{id}/external_ids`, `{movie\|tv}/{id}`, `movie/{id}/credits`, `tv/{id}/aggregate_credits`, `{movie\|tv}/{id}/images`, `tv/{id}/content_ratings`, `movie/{id}/release_dates`, `tv/{id}/season/{s}`, `{movie\|tv}/{id}/videos` (+ season videos), `recommendations`, `collection/{id}`, `person/{id}`, `company/{id}`, `network/{id}`, `discover/{movie\|tv}`. |
| **MDBList** | `?apikey=...` or OAuth 2.0 Device Flow (`POST /oauth/device-authorization/`, `/oauth/token/`, `/oauth/revoke_token/`, `GET /user`); base `https://api.mdblist.com` | Ratings (`GET /imdb/{movie\|show}/{id}/`, batched `POST /imdb/{movie\|show}/` up to 200 IDs) across IMDb, TMDB, Rotten Tomatoes, Metacritic, Trakt, Letterboxd, Audience/Popcorn, MAL. Also supports sync (`last_activities`, `watched`, `journal`, `playback`, `dropped`, `ratings`), scrobble (`start`/`pause`/`stop`/`clear`), user ratings, watchlist, and personal/external/liked lists. |
| **Trakt** | `trakt-api-version: 2`, `trakt-api-key`, `Authorization: Bearer ...`; OAuth code (mobile) or Device Code (`POST /oauth/device/code`, `/oauth/device/token`) on desktop; base `https://api.trakt.tv` | `POST /scrobble/{start\|pause\|stop}` (deduped 8s/1.5%), `GET /sync/last_activities` (60s poll), `GET/DELETE /sync/playback/{movies\|episodes}`, `GET /sync/history/*`, `GET /sync/watched/*`, `GET /shows/{id}/progress/watched`, `POST /sync/history{/remove}`, watchlist & custom/public lists (`/users/me/lists`, `/sync/watchlist`, `/lists/*`), related (`/related`), and comments. |
| **Simkl** | `?client_id=...&app-name=...&app-version=...` + `Bearer` token; OAuth PKCE (mobile) or PIN (`GET /oauth/pin`, `/oauth/pin/{userCode}`) on desktop; base `https://api.simkl.com` | `GET /sync/activities`, `GET /sync/all-items` (bootstrap/delta/removal), `GET/DELETE /sync/playback`, `POST /scrobble/{start\|pause\|stop}`, `POST /sync/add-to-list` (`watching`, `plantowatch`, `hold`, `completed`, `dropped`), `POST /sync/history{/remove}`, `POST /sync/ratings{/remove}`, `GET /search/id` (cross-ID resolution replacing ARM), episodes & similar/recommendations. |
| **IntroDB** | `IntroDbConfig.URL` (`INTRODB_API_URL`); `Authorization: Bearer <introDbApiKey>` for submissions | `GET /segments?imdb_id=...&season=...&episode=...` (or `&is_movie=true`) → `{ intro, recap, outro, post_credits }` (`start_sec`/`end_sec` or `start_ms`/`end_ms`); `POST /submit` for user segment submissions. |
| **AniSkip / Anime-Skip** | AniSkip: public; Anime-Skip: `X-Client-ID` header | AniSkip `GET https://api.aniskip.com/v2/skip-times/{malId}/{ep}?types=op&types=ed&types=recap&types=mixed-op&types=mixed-ed&episodeLength=0`; Anime-Skip `POST https://api.anime-skip.com/graphql` (`findShowsByExternalId`, `findEpisodesByShowId`). Merged with priority: chapters > API on series (IntroDB > AniSkip > Anime-Skip), API > chapters on movies. |
