package com.nuvio.tv.bridge

import android.content.Context
import android.net.Uri
import com.nuvio.tv.model.*
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.*
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

class NuvioRustService(private val context: Context) {

    val json = Json {
        ignoreUnknownKeys = true
        isLenient = true
        encodeDefaults = true
        explicitNulls = false
    }

    private val pending = ConcurrentHashMap<String, CompletableDeferred<Result<String>>>()
    private val seq = AtomicLong(1L)

    @Volatile
    var bridgeBaseUrl: String = ""
        private set

    private val _streamsChunkEvents = MutableSharedFlow<StreamsChunkPayload>(extraBufferCapacity = 64)
    val streamsChunkEvents: SharedFlow<StreamsChunkPayload> = _streamsChunkEvents.asSharedFlow()

    private val _downloadsEvents = MutableSharedFlow<DownloadsSnapshotDto>(extraBufferCapacity = 32)
    val downloadsEvents: SharedFlow<DownloadsSnapshotDto> = _downloadsEvents.asSharedFlow()

    private val _watchPartyEvents = MutableSharedFlow<WatchPartyEventPayload>(extraBufferCapacity = 64)
    val watchPartyEvents: SharedFlow<WatchPartyEventPayload> = _watchPartyEvents.asSharedFlow()

    private val _pairInputEvents = MutableSharedFlow<PairInputPayload>(extraBufferCapacity = 16)
    val pairInputEvents: SharedFlow<PairInputPayload> = _pairInputEvents.asSharedFlow()

    private val _handoffEvents = MutableSharedFlow<HandoffPayload>(extraBufferCapacity = 8)
    val handoffEvents: SharedFlow<HandoffPayload> = _handoffEvents.asSharedFlow()

    private val callback = object : NuvioNativeBridge.Callback {
        override fun onRpcResult(id: String, ok: Boolean, payload: String) {
            val deferred = pending.remove(id) ?: return
            if (ok) {
                deferred.complete(Result.success(payload))
            } else {
                deferred.complete(Result.failure(IllegalStateException(payload)))
            }
        }

        override fun onEvent(eventName: String, payloadJson: String) {
            when (eventName) {
                "nuvio://streams-chunk" -> runCatching {
                    _streamsChunkEvents.tryEmit(json.decodeFromString<StreamsChunkPayload>(payloadJson))
                }
                "nuvio://downloads-updated" -> runCatching {
                    _downloadsEvents.tryEmit(json.decodeFromString<DownloadsSnapshotDto>(payloadJson))
                }
                "nuvio://watch-party" -> runCatching {
                    _watchPartyEvents.tryEmit(json.decodeFromString<WatchPartyEventPayload>(payloadJson))
                }
                "nuvio://pair-input" -> runCatching {
                    _pairInputEvents.tryEmit(json.decodeFromString<PairInputPayload>(payloadJson))
                }
                "nuvio://handoff-received" -> runCatching {
                    _handoffEvents.tryEmit(json.decodeFromString<HandoffPayload>(payloadJson))
                }
            }
        }
    }

    suspend fun init(customDownloadsDir: String? = null): String = withContext(Dispatchers.IO) {
        val dataDir = context.filesDir
        val dbFile = File(dataDir, "nuvio.db")
        val cacheDir = File(context.cacheDir, "nuvio_cache").apply { mkdirs() }
        val defaultDl = context.getExternalFilesDir("downloads") ?: File(dataDir, "downloads")
        val dlDir = customDownloadsDir?.takeIf { it.isNotBlank() }?.let { File(it) } ?: defaultDl
        dlDir.mkdirs()

        val result = NuvioNativeBridge.nativeInit(
            context = context.applicationContext,
            dbPath = dbFile.absolutePath,
            cacheDir = cacheDir.absolutePath,
            downloadsDir = dlDir.absolutePath,
            imageCacheMaxBytes = 250L * 1024L * 1024L,
            callback = callback,
        )
        if (result.startsWith("ERR:") || result.isBlank()) {
            throw IllegalStateException(result.removePrefix("ERR:").ifBlank { "Native init returned empty bridge URL" })
        }
        bridgeBaseUrl = result
        result
    }

    fun resolveProxiedImageUrl(rawUrl: String?): String? {
        val trimmed = rawUrl?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        if (trimmed.startsWith("http://127.0.0.1") || trimmed.startsWith("content://") || trimmed.startsWith("file://")) {
            return trimmed
        }
        val base = bridgeBaseUrl
        if (base.isBlank() || (!trimmed.startsWith("http://") && !trimmed.startsWith("https://"))) {
            return trimmed
        }
        return "$base/image?url=${Uri.encode(trimmed)}"
    }

    fun shutdown() {
        runCatching { NuvioNativeBridge.nativeShutdown() }
    }

    suspend fun invokeRaw(
        command: String,
        args: JsonObject = buildJsonObject {},
        timeoutMs: Long = 45_000L,
    ): String {
        val reqId = "rpc_${seq.getAndIncrement()}"
        val deferred = CompletableDeferred<Result<String>>()
        pending[reqId] = deferred
        NuvioNativeBridge.nativeInvokeAsync(reqId, command, args.toString(), callback)
        val rawResult = try {
            withTimeout(timeoutMs) { deferred.await() }
        } catch (t: Throwable) {
            pending.remove(reqId)
            throw t
        }
        return rawResult.getOrThrow()
    }

    suspend inline fun <reified T> call(
        command: String,
        args: JsonObject = buildJsonObject {},
        timeoutMs: Long = 45_000L,
    ): T {
        val raw = invokeRaw(command, args, timeoutMs)
        return json.decodeFromString(raw)
    }

    suspend fun bootstrapApp(forceRefresh: Boolean = false): BootstrapPayload =
        call("bootstrap_app", buildJsonObject { put("forceRefresh", forceRefresh) }, timeoutMs = 60_000L)

    suspend fun switchProfile(profileIndex: Int): BootstrapPayload =
        call("profile_switch", buildJsonObject { put("profileIndex", profileIndex) })

    suspend fun createProfile(name: String, usesPrimaryAddons: Boolean): ProfileRecord =
        call("profile_create", buildJsonObject {
            put("name", name)
            put("usesPrimaryAddons", usesPrimaryAddons)
        })

    suspend fun deleteProfile(profileIndex: Int): Boolean =
        call("profile_delete", buildJsonObject { put("profileIndex", profileIndex) })

    suspend fun installAddon(url: String): AddonWithManifest =
        call("addon_install", buildJsonObject { put("url", url) })

    suspend fun toggleAddon(url: String, enabled: Boolean): Boolean =
        call("addon_toggle", buildJsonObject {
            put("url", url)
            put("enabled", enabled)
        })

    suspend fun removeAddon(url: String): Boolean =
        call("addon_remove", buildJsonObject { put("url", url) })

    suspend fun reorderAddons(orderedUrls: List<String>): Boolean =
        call("addon_reorder", buildJsonObject {
            putJsonArray("orderedUrls") { orderedUrls.forEach { add(it) } }
        })

    suspend fun fetchCatalog(
        manifestUrl: String,
        mediaType: String,
        catalogId: String,
        search: String? = null,
        genre: String? = null,
        skip: Int? = null,
    ): CatalogResponse = call("catalog_fetch", buildJsonObject {
        put("manifestUrl", manifestUrl)
        put("mediaType", mediaType)
        put("catalogId", catalogId)
        search?.let { put("search", it) }
        genre?.let { put("genre", it) }
        skip?.let { put("skip", it) }
    })

    suspend fun fetchCalendarUpcoming(): List<CalendarEpisodeItem> =
        call("calendar_upcoming")

    suspend fun searchAddons(query: String): List<SearchAddonGroup> =
        call("search_addons", buildJsonObject { put("query", query) })

    suspend fun queryLocalSearch(query: String, limit: Int = 20): List<LocalSearchEntry> =
        call("local_search_query", buildJsonObject {
            put("query", query)
            put("limit", limit)
        })

    suspend fun fetchMeta(mediaType: String, id: String): MetaResponse =
        call("meta_fetch", buildJsonObject {
            put("mediaType", mediaType)
            put("id", id)
        })

    suspend fun fetchRelated(
        mediaType: String,
        id: String,
        title: String? = null,
        genres: List<String> = emptyList(),
    ): List<MetaPreview> = call("meta_related", buildJsonObject {
        put("mediaType", mediaType)
        put("id", id)
        title?.let { put("title", it) }
        putJsonArray("genres") { genres.forEach { add(it) } }
    })

    suspend fun fetchStreamsProgressive(requestId: String, mediaType: String, videoId: String): List<AddonStreamGroup> =
        call("streams_fetch_progressive", buildJsonObject {
            put("requestId", requestId)
            put("mediaType", mediaType)
            put("videoId", videoId)
        }, timeoutMs = 65_000L)

    suspend fun autoSelectStream(streams: List<StreamItem>, rules: JsonObject): Int? =
        call("stream_auto_select", buildJsonObject {
            put("streams", json.encodeToJsonElement(streams))
            put("rules", rules)
        })

    suspend fun getStreamLinkCache(cacheKey: String): CachedStreamLink? =
        call("stream_link_cache_get", buildJsonObject { put("cacheKey", cacheKey) })

    suspend fun setStreamLinkCache(cacheKey: String, url: String, headers: Map<String, String>, resolution: String?) {
        invokeRaw("stream_link_cache_set", buildJsonObject {
            putJsonObject("entry") {
                put("cache_key", cacheKey)
                put("url", url)
                put("headers", json.encodeToJsonElement(headers))
                resolution?.let { put("resolution", it) }
            }
        })
    }

    suspend fun invalidateStreamLinkCache(cacheKey: String) {
        invokeRaw("stream_link_cache_invalidate", buildJsonObject { put("cacheKey", cacheKey) })
    }

    suspend fun fetchSubtitles(
        mediaType: String,
        videoId: String,
        videoHash: String? = null,
        videoSize: Long? = null,
        filename: String? = null,
    ): List<AddonSubtitleGroup> = call("subtitles_fetch", buildJsonObject {
        put("mediaType", mediaType)
        put("videoId", videoId)
        videoHash?.let { put("videoHash", it) }
        videoSize?.let { put("videoSize", it) }
        filename?.let { put("filename", it) }
    })

    suspend fun fetchSkipSegments(
        imdbId: String?,
        contentId: String?,
        videoId: String?,
        season: Int?,
        episode: Int?,
        isMovie: Boolean,
    ): List<SkipSegment> = call("introdb_segments", buildJsonObject {
        imdbId?.let { put("imdbId", it) }
        contentId?.let { put("contentId", it) }
        videoId?.let { put("videoId", it) }
        season?.let { put("season", it) }
        episode?.let { put("episode", it) }
        put("isMovie", isMovie)
    })

    suspend fun toggleLibrary(input: LibraryItemInput): LibraryToggleResult =
        call("library_toggle", buildJsonObject {
            put("item", json.encodeToJsonElement(input))
        })

    suspend fun upsertWatchProgress(entry: UpsertWatchProgress): WatchProgressEntry? =
        call("watch_progress_upsert", buildJsonObject {
            put("entry", json.encodeToJsonElement(entry))
        })

    suspend fun removeWatchProgress(progressKey: String) {
        invokeRaw("watch_progress_remove", buildJsonObject { put("progressKey", progressKey) })
    }

    suspend fun markWatched(entry: MarkWatchedInput): WatchProgressEntry =
        call("watch_progress_mark_watched", buildJsonObject {
            put("entry", json.encodeToJsonElement(entry))
        })

    suspend fun exportBackupJson(): JsonObject = call("backup_export")

    suspend fun importBackupJson(payloadJson: String): Boolean =
        call("backup_import", buildJsonObject { put("payloadJson", payloadJson) })

    suspend fun startP2pStream(
        infoHash: String?,
        fileIdx: Int?,
        magnetUri: String?,
        sources: List<String>,
        fileMustInclude: String?,
    ): P2pStartResponse = call("engine_start_p2p", buildJsonObject {
        infoHash?.let { put("infoHash", it) }
        fileIdx?.let { put("fileIdx", it) }
        magnetUri?.let { put("magnetUri", it) }
        putJsonArray("sources") { sources.forEach { add(it) } }
        fileMustInclude?.let { put("fileMustInclude", it) }
    }, timeoutMs = 90_000L)

    suspend fun stopSession(sessionId: String) {
        runCatching { invokeRaw("engine_stop_session", buildJsonObject { put("sessionId", sessionId) }) }
    }

    suspend fun getSessionStats(sessionId: String): TorrentStats =
        call("engine_session_stats", buildJsonObject { put("sessionId", sessionId) })

    suspend fun getCacheStats(): TorrentCacheStats = call("engine_cache_stats")

    suspend fun clearTorrentCache(): Boolean = call("engine_clear_cache")

    suspend fun registerLocalMedia(path: String): LocalMediaPlayResult =
        call("local_media_register_file", buildJsonObject { put("path", path) })

    suspend fun unregisterLocalMedia(sessionId: String) {
        runCatching { invokeRaw("local_media_unregister", buildJsonObject { put("sessionId", sessionId) }) }
    }

    suspend fun saveSettings(settings: PlayerSettings): PlayerSettings =
        call("settings_save", buildJsonObject {
            put("settings", json.encodeToJsonElement(settings))
        })

    suspend fun getContentTrackPref(contentId: String): ContentTrackPref? =
        call("content_track_pref_get", buildJsonObject { put("contentId", contentId) })

    suspend fun setContentTrackPref(
        contentId: String,
        audioLang: String?,
        subLang: String?,
        subDisabled: Boolean,
    ): ContentTrackPref = call("content_track_pref_set", buildJsonObject {
        putJsonObject("pref") {
            put("content_id", contentId)
            audioLang?.let { put("audio_lang", it) }
            subLang?.let { put("sub_lang", it) }
            put("sub_disabled", subDisabled)
        }
    })

    suspend fun getTraktStatus(): TraktStatusResponse = call("trakt_status")

    suspend fun startTraktDevice(clientId: String?, clientSecret: String?): TraktDeviceCode =
        call("trakt_device_start", buildJsonObject {
            clientId?.takeIf { it.isNotBlank() }?.let { put("clientId", it) }
            clientSecret?.takeIf { it.isNotBlank() }?.let { put("clientSecret", it) }
        })

    suspend fun pollTraktDevice(deviceCode: String): TraktDevicePollResponse =
        call("trakt_device_poll", buildJsonObject { put("deviceCode", deviceCode) })

    suspend fun disconnectTrakt(): Boolean = call("trakt_disconnect")

    suspend fun scrobbleTrakt(
        action: String,
        mediaType: String,
        imdbId: String,
        season: Int?,
        episode: Int?,
        progress: Double,
    ): Boolean = call("trakt_scrobble", buildJsonObject {
        put("action", action)
        put("mediaType", mediaType)
        put("imdbId", imdbId)
        season?.let { put("season", it) }
        episode?.let { put("episode", it) }
        put("progress", progress)
    })

    suspend fun syncTraktNow(): TraktSyncReport = call("trakt_sync_now", timeoutMs = 60_000L)

    suspend fun listDownloads(): DownloadsSnapshotDto = call("downloads_list")

    suspend fun startDownload(input: StartDownloadInput): OfflineDownloadRecord =
        call("downloads_start", buildJsonObject {
            put("input", json.encodeToJsonElement(input))
        })

    suspend fun pauseDownload(id: String): OfflineDownloadRecord? =
        call("downloads_pause", buildJsonObject { put("id", id) })

    suspend fun resumeDownload(id: String): OfflineDownloadRecord? =
        call("downloads_resume", buildJsonObject { put("id", id) })

    suspend fun removeDownload(id: String): Boolean =
        call("downloads_remove", buildJsonObject { put("id", id) })

    suspend fun playDownload(id: String): LocalMediaPlayResult =
        call("downloads_play", buildJsonObject { put("id", id) })

    suspend fun getWatchPartyStatus(): WatchPartyStatus = call("watch_party_status")

    suspend fun hostWatchParty(roomCode: String?, nickname: String?, port: Int? = null): WatchPartyStatus =
        call("watch_party_host", buildJsonObject {
            roomCode?.takeIf { it.isNotBlank() }?.let { put("roomCode", it) }
            nickname?.takeIf { it.isNotBlank() }?.let { put("nickname", it) }
            port?.let { put("port", it) }
        })

    suspend fun joinWatchParty(serverUrl: String, roomCode: String, nickname: String?): WatchPartyStatus =
        call("watch_party_join", buildJsonObject {
            put("serverUrl", serverUrl)
            put("roomCode", roomCode)
            nickname?.takeIf { it.isNotBlank() }?.let { put("nickname", it) }
        })

    suspend fun syncWatchParty(payload: WatchPartySyncPayload) {
        invokeRaw("watch_party_sync", buildJsonObject {
            put("payload", json.encodeToJsonElement(payload))
        })
    }

    suspend fun sendWatchPartyChat(text: String) {
        invokeRaw("watch_party_chat", buildJsonObject { put("text", text) })
    }

    suspend fun leaveWatchParty(): WatchPartyStatus = call("watch_party_leave")

    suspend fun startPairServer(): PairServerInfo = call("pair_server_start")

    suspend fun stopPairServer() {
        runCatching { invokeRaw("pair_server_stop") }
    }

    suspend fun updateStoragePaths(downloadsDir: String?): Boolean =
        call("storage_update_paths", buildJsonObject {
            downloadsDir?.let { put("downloadsDir", it) }
        })

    suspend fun fetchHomeDiscoveryFeed(
        items: List<MetaPreview>,
        watchedKeys: List<String>,
        preferredGenres: List<String>,
        seed: Int,
    ): HomeDiscoveryFeed = call("home_discovery_feed", buildJsonObject {
        put("items", json.encodeToJsonElement(items))
        putJsonArray("watchedKeys") { watchedKeys.forEach { add(it) } }
        putJsonArray("preferredGenres") { preferredGenres.forEach { add(it) } }
        put("seed", seed)
    })

    suspend fun startHandoffReceiver(): HandoffReceiverInfo = call("handoff_start_receiver")

    suspend fun stopHandoffReceiver(): Boolean = call("handoff_stop_receiver")

    suspend fun getHandoffStatus(): HandoffReceiverInfo? = call("handoff_status")

    suspend fun sendHandoff(targetUrl: String, payload: HandoffPayload): Boolean =
        call("handoff_send", buildJsonObject {
            put("targetUrl", targetUrl)
            put("payload", json.encodeToJsonElement(payload))
        })
}
