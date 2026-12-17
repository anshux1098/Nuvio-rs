package com.nuvio.tv.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

@Serializable
data class ProfileRecord(
    @SerialName("profile_index") val profileIndex: Int = 1,
    val name: String = "Primary",
    @SerialName("avatar_color_hex") val avatarColorHex: String = "#5CE1E6",
    @SerialName("avatar_id") val avatarId: String? = null,
    @SerialName("avatar_url") val avatarUrl: String? = null,
    @SerialName("uses_primary_addons") val usesPrimaryAddons: Boolean = true,
    @SerialName("pin_enabled") val pinEnabled: Boolean = false,
    @SerialName("is_active") val isActive: Boolean = true,
    @SerialName("created_at_ms") val createdAtMs: Long = 0L,
    @SerialName("updated_at_ms") val updatedAtMs: Long = 0L,
)

@Serializable
data class InstalledAddon(
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("manifest_url") val manifestUrl: String,
    val enabled: Boolean = true,
    @SerialName("sort_order") val sortOrder: Int = 0,
)

@Serializable
data class CatalogExtra(
    val name: String,
    val isRequired: Boolean = false,
    val options: List<String> = emptyList(),
    val optionsLimit: Int? = null,
)

@Serializable
data class ManifestCatalog(
    val type: String,
    val id: String,
    val name: String? = null,
    val extra: List<CatalogExtra> = emptyList(),
)

@Serializable
data class ManifestResource(
    val name: String,
    val types: List<String> = emptyList(),
    val idPrefixes: List<String> = emptyList(),
)

@Serializable
data class Manifest(
    val id: String,
    val name: String,
    val version: String = "0.0.0",
    val description: String = "",
    val logo: String? = null,
    val types: List<String> = emptyList(),
    val idPrefixes: List<String> = emptyList(),
    val resources: List<ManifestResource> = emptyList(),
    val catalogs: List<ManifestCatalog> = emptyList(),
)

@Serializable
data class HomeCatalogSummary(
    val catalogId: String,
    val mediaType: String,
    val name: String,
    val isHomeCatalog: Boolean = false,
    val supportsSkip: Boolean = false,
)

@Serializable
data class AddonWithManifest(
    val addon: InstalledAddon,
    val manifest: Manifest? = null,
    @SerialName("home_catalogs") val homeCatalogs: List<HomeCatalogSummary> = emptyList(),
    val error: String? = null,
)

@Serializable
data class MetaPreview(
    val id: String,
    val type: String,
    val name: String,
    val poster: String? = null,
    val banner: String? = null,
    val background: String? = null,
    val landscapePoster: String? = null,
    val logo: String? = null,
    val posterShape: String = "poster",
    val description: String? = null,
    val releaseInfo: String? = null,
    val released: String? = null,
    val imdbRating: String? = null,
    val genres: List<String> = emptyList(),
    val runtime: String? = null,
    val status: String? = null,
)

@Serializable
data class CatalogResponse(
    val metas: List<MetaPreview> = emptyList(),
    @SerialName("raw_item_count") val rawItemCount: Int = 0,
    @SerialName("next_skip") val nextSkip: Int? = null,
)

@Serializable
data class ProxyHeaders(
    val request: Map<String, String> = emptyMap(),
    val response: Map<String, String> = emptyMap(),
)

@Serializable
data class StreamBehaviorHints(
    val bingeGroup: String? = null,
    val notWebReady: Boolean = false,
    val videoHash: String? = null,
    val videoSize: Long? = null,
    val filename: String? = null,
    val proxyHeaders: ProxyHeaders? = null,
)

@Serializable
data class StreamScore(
    val badges: List<String> = emptyList(),
    val score: Int = 0,
    val resolution: String? = null,
    @SerialName("is_direct") val isDirect: Boolean = false,
    @SerialName("is_cached") val isCached: Boolean = false,
    @SerialName("is_p2p") val isP2p: Boolean = false,
    @SerialName("size_bytes") val sizeBytes: Long? = null,
)

@Serializable
data class StreamItem(
    val name: String? = null,
    val title: String? = null,
    val description: String? = null,
    val url: String? = null,
    val infoHash: String? = null,
    val fileIdx: Int? = null,
    val externalUrl: String? = null,
    val ytId: String? = null,
    val sources: List<String> = emptyList(),
    val type: String? = null,
    val nzbUrl: String? = null,
    val fileMustInclude: String? = null,
    val behaviorHints: StreamBehaviorHints? = null,
    val clientResolve: JsonElement? = null,
    val score: StreamScore? = null,
) {
    fun displayTitle(): String = listOfNotNull(name, title, description)
        .firstOrNull { it.isNotBlank() } ?: url?.substringAfterLast('/') ?: infoHash ?: "Stream"

    fun detailLine(): String = listOfNotNull(
        title?.takeIf { it.isNotBlank() && it != name },
        description?.takeIf { it.isNotBlank() && it != title && it != name }
    ).joinToString(" • ")

    fun effectiveHeaders(): Map<String, String> = behaviorHints?.proxyHeaders?.request ?: emptyMap()
}

@Serializable
data class AddonStreamGroup(
    @SerialName("addon_id") val addonId: String,
    @SerialName("addon_name") val addonName: String,
    @SerialName("manifest_url") val manifestUrl: String,
    val streams: List<StreamItem> = emptyList(),
)

@Serializable
data class StreamsChunkPayload(
    @SerialName("request_id") val requestId: String,
    val group: AddonStreamGroup,
)

@Serializable
data class AddonSubtitleGroup(
    @SerialName("addon_id") val addonId: String,
    @SerialName("addon_name") val addonName: String,
    @SerialName("manifest_url") val manifestUrl: String,
    val subtitles: List<SubtitleItem> = emptyList(),
)

@Serializable
data class SubtitleItem(
    val id: String,
    val url: String,
    val lang: String = "",
    val label: String? = null,
)

@Serializable
data class SearchAddonGroup(
    @SerialName("addon_id") val addonId: String,
    @SerialName("addon_name") val addonName: String,
    @SerialName("manifest_url") val manifestUrl: String,
    @SerialName("catalog_id") val catalogId: String,
    @SerialName("catalog_name") val catalogName: String,
    @SerialName("media_type") val mediaType: String,
    val metas: List<MetaPreview> = emptyList(),
)

@Serializable
data class LocalSearchEntry(
    @SerialName("media_type") val mediaType: String,
    @SerialName("content_id") val contentId: String,
    val name: String,
    val poster: String? = null,
    @SerialName("release_info") val releaseInfo: String? = null,
    @SerialName("source_kind") val sourceKind: String = "",
)

@Serializable
data class MetaCastMember(
    val name: String,
    val role: String? = null,
    val photo: String? = null,
)

@Serializable
data class MetaTrailer(
    val id: String = "",
    val key: String = "",
    val name: String = "",
    val site: String = "",
    val size: Int? = null,
    val type: String = "",
    val official: Boolean = false,
    val publishedAt: String? = null,
    val seasonNumber: Int? = null,
)

@Serializable
data class VideoItem(
    val id: String,
    val title: String = "",
    val released: String? = null,
    val available: Boolean = true,
    val thumbnail: String? = null,
    val seasonPoster: String? = null,
    val season: Int? = null,
    val episode: Int? = null,
    val overview: String? = null,
    val runtimeMinutes: Int? = null,
    val rating: Double? = null,
    val streams: List<StreamItem> = emptyList(),
)

@Serializable
data class MetaDetail(
    val id: String,
    val type: String,
    val name: String,
    val imdbId: String? = null,
    val poster: String? = null,
    val background: String? = null,
    val logo: String? = null,
    val description: String? = null,
    val releaseInfo: String? = null,
    val status: String? = null,
    val imdbRating: String? = null,
    val runtime: String? = null,
    val genres: List<String> = emptyList(),
    val director: List<String> = emptyList(),
    val writer: List<String> = emptyList(),
    val cast: List<MetaCastMember> = emptyList(),
    val trailers: List<MetaTrailer> = emptyList(),
    val videos: List<VideoItem> = emptyList(),
)

@Serializable
data class MetaResponse(
    val meta: MetaDetail,
)

@Serializable
data class WatchProgressEntry(
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("progress_key") val progressKey: String,
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    @SerialName("video_id") val videoId: String,
    val title: String,
    val poster: String? = null,
    val backdrop: String? = null,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
    @SerialName("episode_title") val episodeTitle: String? = null,
    @SerialName("position_ms") val positionMs: Long = 0L,
    @SerialName("duration_ms") val durationMs: Long = 0L,
    @SerialName("progress_percent") val progressPercent: Double = 0.0,
    @SerialName("is_completed") val isCompleted: Boolean = false,
    @SerialName("last_updated_epoch_ms") val lastUpdatedEpochMs: Long = 0L,
)

@Serializable
data class UpsertWatchProgress(
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    @SerialName("video_id") val videoId: String,
    val title: String,
    val poster: String? = null,
    val backdrop: String? = null,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
    @SerialName("episode_title") val episodeTitle: String? = null,
    @SerialName("position_ms") val positionMs: Long,
    @SerialName("duration_ms") val durationMs: Long,
    @SerialName("is_ended") val isEnded: Boolean,
    @SerialName("last_updated_epoch_ms") val lastUpdatedEpochMs: Long? = null,
)

@Serializable
data class MarkWatchedInput(
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    @SerialName("video_id") val videoId: String,
    val title: String,
    val poster: String? = null,
    val backdrop: String? = null,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
    @SerialName("episode_title") val episodeTitle: String? = null,
    @SerialName("duration_ms") val durationMs: Long? = null,
)

@Serializable
data class LibraryItem(
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("item_key") val itemKey: String = "",
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    val name: String,
    val poster: String? = null,
    val banner: String? = null,
    val logo: String? = null,
    val description: String? = null,
    @SerialName("release_info") val releaseInfo: String? = null,
    @SerialName("imdb_rating") val imdbRating: String? = null,
    val genres: List<String> = emptyList(),
    @SerialName("addon_base_url") val addonBaseUrl: String? = null,
    @SerialName("saved_at_epoch_ms") val savedAtEpochMs: Long = 0L,
)

@Serializable
data class LibraryItemInput(
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    val name: String,
    val poster: String? = null,
    val banner: String? = null,
    val logo: String? = null,
    val description: String? = null,
    @SerialName("release_info") val releaseInfo: String? = null,
    @SerialName("imdb_rating") val imdbRating: String? = null,
    val genres: List<String> = emptyList(),
    @SerialName("addon_base_url") val addonBaseUrl: String? = null,
    @SerialName("saved_at_epoch_ms") val savedAtEpochMs: Long? = null,
)

@Serializable
data class LibraryToggleResult(
    val saved: Boolean,
    val item: LibraryItem? = null,
)

@Serializable
data class SubtitleStyle(
    @SerialName("font_size") val fontSize: Float = 24f,
    val bold: Boolean = false,
    @SerialName("text_color") val textColor: String = "#FFFFFFFF",
    @SerialName("background_color") val backgroundColor: String = "#00000000",
    @SerialName("outline_color") val outlineColor: String = "#FF000000",
    @SerialName("outline_width") val outlineWidth: Float = 2f,
    @SerialName("bottom_offset") val bottomOffset: Int = 10,
    @SerialName("strip_sdh") val stripSdh: Boolean = false,
    @SerialName("ass_override") val assOverride: String = "no",
)

@Serializable
data class PlayerSettings(
    @SerialName("default_aspect_mode") val defaultAspectMode: String = "fit",
    @SerialName("preferred_audio_lang") val preferredAudioLang: String? = "eng",
    @SerialName("preferred_subtitle_lang") val preferredSubtitleLang: String? = "eng",
    @SerialName("subtitle_style") val subtitleStyle: SubtitleStyle = SubtitleStyle(),
    @SerialName("skip_intro_enabled") val skipIntroEnabled: Boolean = true,
    @SerialName("auto_skip_types") val autoSkipTypes: List<String> = emptyList(),
    @SerialName("p2p_enabled") val p2pEnabled: Boolean = true,
    @SerialName("hidden_home_catalogs") val hiddenHomeCatalogs: List<String> = emptyList(),
    @SerialName("custom_home_catalog_order") val customHomeCatalogOrder: List<String> = emptyList(),
    @SerialName("graphics_profile") val graphicsProfile: String = "balanced",
    @SerialName("hwdec_mode") val hwdecMode: String = "auto_safe",
    @SerialName("ambient_screensaver_enabled") val ambientScreensaverEnabled: Boolean = true,
    @SerialName("blur_unwatched_episodes") val blurUnwatchedEpisodes: Boolean = false,
    @SerialName("map_dv7_to_hevc") val mapDv7ToHevc: Boolean = true,
    @SerialName("nvidia_rtx_super_resolution_enabled") val nvidiaRtxSuperResolutionEnabled: Boolean = false,
    @SerialName("nvidia_rtx_hdr_enabled") val nvidiaRtxHdrEnabled: Boolean = false,
    @SerialName("auto_select_enabled") val autoSelectEnabled: Boolean = true,
    @SerialName("auto_select_max_resolution") val autoSelectMaxResolution: String = "2160p",
    @SerialName("auto_select_prefer_cached") val autoSelectPreferCached: Boolean = true,
    @SerialName("auto_select_exclude_dv") val autoSelectExcludeDv: Boolean = false,
    @SerialName("auto_select_exclude_hdr") val autoSelectExcludeHdr: Boolean = false,
    @SerialName("auto_select_max_size_gb") val autoSelectMaxSizeGb: Double? = null,
    @SerialName("external_player_preset") val externalPlayerPreset: String = "none",
    @SerialName("external_player_path") val externalPlayerPath: String? = null,
    @SerialName("discover_last_type") val discoverLastType: String? = null,
    @SerialName("discover_last_catalog_key") val discoverLastCatalogKey: String? = null,
    @SerialName("discover_last_genre") val discoverLastGenre: String? = null,
    @SerialName("discord_rpc_enabled") val discordRpcEnabled: Boolean = false,
    @SerialName("discord_client_id") val discordClientId: String? = null,
    @SerialName("watch_party_relay_url") val watchPartyRelayUrl: String? = null,
    @SerialName("watch_party_nickname") val watchPartyNickname: String? = null,
    @SerialName("hover_preview_mode") val hoverPreviewMode: String = "fast",
    @SerialName("hover_preview_sound") val hoverPreviewSound: Boolean = false,
    @SerialName("instant_play_mode") val instantPlayMode: Boolean = false,
    @SerialName("smart_rewind_subtitles") val smartRewindSubtitles: Boolean = true,
    @SerialName("ambient_tint_enabled") val ambientTintEnabled: Boolean = true,
)

@Serializable
data class RankedPick(
    val rank: Int,
    val reasonLabel: String,
    val item: MetaPreview,
)

@Serializable
data class MoodShelf(
    val id: String,
    val title: String,
    val subtitle: String,
    val items: List<MetaPreview> = emptyList(),
)

@Serializable
data class SurprisePick(
    val reasonLabel: String,
    val item: MetaPreview,
)

@Serializable
data class HomeDiscoveryFeed(
    val topTen: List<RankedPick> = emptyList(),
    val moodRows: List<MoodShelf> = emptyList(),
    val surprisePick: SurprisePick? = null,
)

@Serializable
data class HandoffPayload(
    val url: String,
    val headers: Map<String, String> = emptyMap(),
    val title: String,
    val subtitle: String? = null,
    val contentId: String,
    val contentType: String,
    val videoId: String,
    val imdbId: String? = null,
    val poster: String? = null,
    val backdrop: String? = null,
    val seasonNumber: Int? = null,
    val episodeNumber: Int? = null,
    val episodeTitle: String? = null,
    val positionMs: Long = 0L,
    val audioLang: String? = null,
    val subLang: String? = null,
    val sentAtMs: Long = 0L,
)

@Serializable
data class HandoffReceiverInfo(
    val receiveUrl: String,
    val port: Int,
)

@Serializable
data class ContentTrackPref(
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("content_id") val contentId: String,
    @SerialName("audio_lang") val audioLang: String? = null,
    @SerialName("sub_lang") val subLang: String? = null,
    @SerialName("sub_disabled") val subDisabled: Boolean = false,
    @SerialName("updated_at_epoch_ms") val updatedAtEpochMs: Long = 0L,
)

@Serializable
data class TrackPreference(
    @SerialName("content_id") val contentId: String,
    @SerialName("audio_track_id") val audioTrackId: Int? = null,
    @SerialName("audio_lang") val audioLang: String? = null,
    @SerialName("subtitle_mode") val subtitleMode: String = "internal",
    @SerialName("subtitle_track_id") val subtitleTrackId: Int? = null,
    @SerialName("subtitle_lang") val subtitleLang: String? = null,
    @SerialName("addon_subtitle_url") val addonSubtitleUrl: String? = null,
    @SerialName("subtitle_delay_sec") val subtitleDelaySec: Double = 0.0,
)

@Serializable
data class CachedStreamLink(
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("cache_key") val cacheKey: String,
    val url: String,
    val headers: Map<String, String> = emptyMap(),
    val resolution: String? = null,
    @SerialName("updated_at_epoch_ms") val updatedAtEpochMs: Long = 0L,
)

@Serializable
data class SkipSegment(
    val kind: String,
    @SerialName("start_sec") val startSec: Double,
    @SerialName("end_sec") val endSec: Double,
)

@Serializable
data class BootstrapPayload(
    @SerialName("active_profile") val activeProfile: ProfileRecord,
    val profiles: List<ProfileRecord> = emptyList(),
    val addons: List<AddonWithManifest> = emptyList(),
    @SerialName("continue_watching") val continueWatching: List<WatchProgressEntry> = emptyList(),
    @SerialName("watched_keys") val watchedKeys: List<String> = emptyList(),
    @SerialName("library_items") val libraryItems: List<LibraryItem> = emptyList(),
    val settings: PlayerSettings = PlayerSettings(),
    @SerialName("trakt_connected") val traktConnected: Boolean = false,
)

@Serializable
data class P2pStartResponse(
    @SerialName("session_id") val sessionId: String,
    @SerialName("stream_url") val streamUrl: String,
    @SerialName("info_hash") val infoHash: String = "",
    @SerialName("file_name") val fileName: String = "",
    @SerialName("file_len") val fileLen: Long = 0L,
)

@Serializable
data class TorrentStats(
    @SerialName("download_speed_bps") val downloadSpeedBps: Double = 0.0,
    @SerialName("upload_speed_bps") val uploadSpeedBps: Double = 0.0,
    val peers: Int = 0,
    @SerialName("progress_percent") val progressPercent: Double = 0.0,
    @SerialName("buffered_bytes") val bufferedBytes: Long = 0L,
    @SerialName("total_bytes") val totalBytes: Long = 0L,
    @SerialName("file_name") val fileName: String = "",
)

@Serializable
data class TorrentCacheStats(
    @SerialName("size_bytes") val sizeBytes: Long = 0L,
    @SerialName("cache_dir") val cacheDir: String = "",
)

@Serializable
data class LocalMediaPlayResult(
    @SerialName("session_id") val sessionId: String,
    @SerialName("stream_url") val streamUrl: String,
    @SerialName("file_name") val fileName: String,
    @SerialName("parsed_title") val parsedTitle: String,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
)

@Serializable
data class CalendarEpisodeItem(
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    @SerialName("series_title") val seriesTitle: String,
    @SerialName("series_poster") val seriesPoster: String? = null,
    @SerialName("video_id") val videoId: String,
    @SerialName("episode_title") val episodeTitle: String,
    @SerialName("season_number") val seasonNumber: Int,
    @SerialName("episode_number") val episodeNumber: Int,
    val thumbnail: String? = null,
    @SerialName("released_iso") val releasedIso: String,
    @SerialName("released_epoch_ms") val releasedEpochMs: Long,
)

@Serializable
data class OfflineDownloadRecord(
    val id: String,
    @SerialName("profile_id") val profileId: Long = 1L,
    @SerialName("content_id") val contentId: String,
    @SerialName("content_type") val contentType: String,
    @SerialName("video_id") val videoId: String,
    val title: String,
    @SerialName("episode_title") val episodeTitle: String? = null,
    @SerialName("season_number") val seasonNumber: Int? = null,
    @SerialName("episode_number") val episodeNumber: Int? = null,
    val poster: String? = null,
    val backdrop: String? = null,
    @SerialName("file_path") val filePath: String,
    @SerialName("file_name") val fileName: String,
    @SerialName("source_kind") val sourceKind: String,
    @SerialName("source_url") val sourceUrl: String? = null,
    @SerialName("info_hash") val infoHash: String? = null,
    @SerialName("file_idx") val fileIdx: Int? = null,
    @SerialName("file_must_include") val fileMustInclude: String? = null,
    @SerialName("sources_json") val sourcesJson: String = "[]",
    @SerialName("headers_json") val headersJson: String = "{}",
    val status: String,
    @SerialName("bytes_downloaded") val bytesDownloaded: Long = 0L,
    @SerialName("total_bytes") val totalBytes: Long? = null,
    val error: String? = null,
    @SerialName("created_at_ms") val createdAtMs: Long = 0L,
    @SerialName("updated_at_ms") val updatedAtMs: Long = 0L,
)

@Serializable
data class DownloadsSnapshotDto(
    val items: List<OfflineDownloadRecord> = emptyList(),
    val totalDiskBytes: Long = 0L,
    val downloadsDir: String = "",
)

@Serializable
data class StartDownloadInput(
    val contentId: String,
    val contentType: String,
    val videoId: String,
    val title: String,
    val episodeTitle: String? = null,
    val seasonNumber: Int? = null,
    val episodeNumber: Int? = null,
    val poster: String? = null,
    val backdrop: String? = null,
    val url: String? = null,
    val headers: Map<String, String>? = null,
    val infoHash: String? = null,
    val fileIdx: Int? = null,
    val fileMustInclude: String? = null,
    val sources: List<String>? = null,
    val suggestedFileName: String? = null,
    val totalBytes: Long? = null,
)

@Serializable
data class TraktStatusResponse(
    val connected: Boolean = false,
    @SerialName("client_id") val clientId: String = "",
    @SerialName("has_client_secret") val hasClientSecret: Boolean = false,
    @SerialName("expires_at_epoch_sec") val expiresAtEpochSec: Long? = null,
)

@Serializable
data class TraktDeviceCode(
    @SerialName("device_code") val deviceCode: String,
    @SerialName("user_code") val userCode: String,
    @SerialName("verification_url") val verificationUrl: String,
    @SerialName("expires_in") val expiresIn: Int = 600,
    val interval: Int = 5,
)

@Serializable
data class TraktDevicePollResponse(
    val status: String,
    @SerialName("expires_at_epoch_sec") val expiresAtEpochSec: Long? = null,
)

@Serializable
data class TraktSyncReport(
    @SerialName("pulled_watched_movies") val pulledWatchedMovies: Int = 0,
    @SerialName("pulled_watched_episodes") val pulledWatchedEpisodes: Int = 0,
    @SerialName("pushed_watched_movies") val pushedWatchedMovies: Int = 0,
    @SerialName("pushed_watched_episodes") val pushedWatchedEpisodes: Int = 0,
    @SerialName("pulled_watchlist") val pulledWatchlist: Int = 0,
    @SerialName("pushed_watchlist") val pushedWatchlist: Int = 0,
    @SerialName("synced_at_epoch_sec") val syncedAtEpochSec: Long = 0L,
)

@Serializable
data class WatchPartySyncPayload(
    val playing: Boolean = false,
    @SerialName("position_sec") val positionSec: Double = 0.0,
    val speed: Double = 1.0,
    @SerialName("video_id") val videoId: String? = null,
    val title: String? = null,
    @SerialName("sent_at_ms") val sentAtMs: Long = 0L,
)

@Serializable
data class WatchPartyStatus(
    val connected: Boolean = false,
    @SerialName("is_host") val isHost: Boolean = false,
    @SerialName("room_code") val roomCode: String? = null,
    @SerialName("server_url") val serverUrl: String? = null,
    @SerialName("share_url") val shareUrl: String? = null,
    val nickname: String = "Nuvio Viewer",
    @SerialName("client_id") val clientId: String = "",
    @SerialName("peer_count") val peerCount: Int = 0,
)

@Serializable
data class WatchPartyEventPayload(
    val event: String,
    val status: WatchPartyStatus? = null,
    @SerialName("sender_id") val senderId: String? = null,
    @SerialName("sender_name") val senderName: String? = null,
    val state: WatchPartySyncPayload? = null,
    val text: String? = null,
    @SerialName("ts_ms") val tsMs: Long? = null,
    val message: String? = null,
)

@Serializable
data class PairServerInfo(
    val pairUrl: String,
    val port: Int,
)

@Serializable
data class PairInputPayload(
    val kind: String,
    val value: String,
    val receivedAtMs: Long = 0L,
)

@Serializable
data class NextEpisodeTargetInfo(
    val videoId: String,
    val title: String,
    val seasonNumber: Int? = null,
    val episodeNumber: Int? = null,
    val backdrop: String? = null,
)

@Serializable
data class PlayerLaunchTarget(
    val url: String,
    val headers: Map<String, String> = emptyMap(),
    val linkCacheKey: String? = null,
    val fallbackStreams: List<StreamItem> = emptyList(),
    val title: String,
    val subtitle: String? = null,
    val contentId: String,
    val contentType: String,
    val videoId: String,
    val imdbId: String? = null,
    val p2pSessionId: String? = null,
    val localSessionId: String? = null,
    val poster: String? = null,
    val backdrop: String? = null,
    val logo: String? = null,
    val cast: List<MetaCastMember> = emptyList(),
    val plot: String? = null,
    val seasonNumber: Int? = null,
    val episodeNumber: Int? = null,
    val episodeTitle: String? = null,
    val resumePositionMs: Long = 0L,
    val isOfflineOrLoopback: Boolean = false,
    val episodesQueue: List<NextEpisodeTargetInfo> = emptyList(),
    val preferredResolution: String? = null,
    val preferredBingeGroup: String? = null,
    val preferP2p: Boolean = false,
    val preferredAudioLang: String? = null,
    val preferredSubLang: String? = null,
    val launchNonce: Long = 0L,
)

enum class TvBufferProfile(val id: String, val label: String) {
    AUTO("auto", "Auto (RAM-Adaptive)"),
    LOW_RAM("low_ram", "Low-RAM Stick (32s buffer)"),
    STANDARD("standard", "Standard Box (45s buffer)"),
    HIGH_END_4K("high_4k", "4K Shield/Apple-Tier (75s buffer)"),
}

enum class AutoFrameRateMode(val id: String, val label: String) {
    OFF("off", "Off"),
    START_ONLY("start", "Match on Start"),
    ALWAYS("always", "Seamless + Non-Seamless"),
}

@Serializable
data class TvDevicePrefs(
    val bufferProfileId: String = TvBufferProfile.AUTO.id,
    val autoFrameRateModeId: String = AutoFrameRateMode.START_ONLY.id,
    val tunnelingEnabled: Boolean = false,
    val customDownloadsDir: String? = null,
    val sleepTimerDefaultMinutes: Int = 0,
    val backupJsonEnvelope: JsonObject? = null,
)

data class TvUpdateInfo(
    val currentVersion: String,
    val latestVersion: String,
    val updateAvailable: Boolean,
    val releaseUrl: String,
    val apkDownloadUrl: String? = null,
    val apkAssetName: String? = null,
    val notes: String? = null,
)
