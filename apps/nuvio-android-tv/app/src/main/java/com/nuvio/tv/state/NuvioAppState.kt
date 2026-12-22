package com.nuvio.tv.state

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.StatFs
import androidx.core.content.edit
import com.nuvio.tv.BuildConfig
import com.nuvio.tv.bridge.AndroidKeyStoreSecretCipher
import com.nuvio.tv.bridge.NuvioRustService
import com.nuvio.tv.model.*
import com.nuvio.tv.service.NuvioMediaService
import com.nuvio.tv.tvhome.WatchNextPublisher
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.*
import kotlinx.serialization.json.*
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.util.UUID
import java.util.concurrent.TimeUnit

enum class NavTab(val label: String) {
    HOME("Home"),
    DISCOVER("Discover"),
    CALENDAR("Calendar"),
    SEARCH("Search"),
    LIBRARY("Library"),
    DOWNLOADS("Downloads"),
    ADDONS("Addons"),
    SETTINGS("Settings"),
}

data class DetailUiState(
    val mediaType: String = "",
    val id: String = "",
    val initialTitle: String = "",
    val initialPoster: String? = null,
    val loadingMeta: Boolean = false,
    val meta: MetaDetail? = null,
    val related: List<MetaPreview> = emptyList(),
    val selectedSeason: Int? = null,
    val activeVideoId: String? = null,
    val loadingStreams: Boolean = false,
    val streamGroups: List<AddonStreamGroup> = emptyList(),
    val subtitles: List<AddonSubtitleGroup> = emptyList(),
    val error: String? = null,
)

data class DiscoverUiState(
    val mediaType: String = "movie",
    val selectedCatalogKey: String = "",
    val selectedGenre: String = "",
    val items: List<MetaPreview> = emptyList(),
    val nextSkip: Int? = null,
    val loading: Boolean = false,
    val error: String? = null,
)

data class SearchUiState(
    val query: String = "",
    val localResults: List<LocalSearchEntry> = emptyList(),
    val addonGroups: List<SearchAddonGroup> = emptyList(),
    val loading: Boolean = false,
    val error: String? = null,
)

data class WatchPartyChatLine(
    val senderName: String,
    val text: String,
    val tsMs: Long,
)

class NuvioAppState(
    private val appContext: Context,
    val rust: NuvioRustService,
) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val prefs = appContext.getSharedPreferences("nuvio_tv_device_prefs", Context.MODE_PRIVATE)
    private val updateHttp = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    val initialized = MutableStateFlow(false)
    val bootstrapping = MutableStateFlow(false)
    val initError = MutableStateFlow<String?>(null)
    val currentTab = MutableStateFlow(NavTab.HOME)

    val activeProfile = MutableStateFlow(ProfileRecord())
    val profiles = MutableStateFlow<List<ProfileRecord>>(emptyList())
    val addons = MutableStateFlow<List<AddonWithManifest>>(emptyList())
    val continueWatching = MutableStateFlow<List<WatchProgressEntry>>(emptyList())
    val watchedKeys = MutableStateFlow<Set<String>>(emptySet())
    val libraryItems = MutableStateFlow<List<LibraryItem>>(emptyList())
    val settings = MutableStateFlow(PlayerSettings())
    val traktConnected = MutableStateFlow(false)
    val traktStatus = MutableStateFlow(TraktStatusResponse())

    val homeCatalogRows = MutableStateFlow<Map<String, CatalogResponse>>(emptyMap())
    val discoveryFeed = MutableStateFlow(HomeDiscoveryFeed())
    val becauseYouWatched = MutableStateFlow<Pair<String, List<MetaPreview>>?>(null)
    val surpriseModalPick = MutableStateFlow<SurprisePick?>(null)
    val handoffInfo = MutableStateFlow<HandoffReceiverInfo?>(null)
    val resolvingInstantPlay = MutableStateFlow(false)
    val calendarEpisodes = MutableStateFlow<List<CalendarEpisodeItem>>(emptyList())
    private var surpriseSeed = 0
    private var discoveryFeedJob: Job? = null
    val downloads = MutableStateFlow(DownloadsSnapshotDto())

    val watchPartyStatus = MutableStateFlow(WatchPartyStatus())
    val watchPartyChat = MutableStateFlow<List<WatchPartyChatLine>>(emptyList())
    val remoteWatchPartySync = MutableSharedFlow<Pair<String, WatchPartySyncPayload>>(extraBufferCapacity = 16)

    val pairServerInfo = MutableStateFlow<PairServerInfo?>(null)
    val lastPairInput = MutableStateFlow<PairInputPayload?>(null)
    val showQrDialogFor = MutableStateFlow<String?>(null)

    val detail = MutableStateFlow<DetailUiState?>(null)
    val discover = MutableStateFlow(DiscoverUiState())
    val search = MutableStateFlow(SearchUiState())
    val playerTarget = MutableStateFlow<PlayerLaunchTarget?>(null)
    val externalLaunchRequest = MutableSharedFlow<PlayerLaunchTarget>(extraBufferCapacity = 8)

    val tvPrefs = MutableStateFlow(loadTvPrefs())
    val traktDeviceCode = MutableStateFlow<TraktDeviceCode?>(null)
    val traktDevicePollState = MutableStateFlow<String?>(null)
    val traktSyncReport = MutableStateFlow<TraktSyncReport?>(null)
    val torrentCacheStats = MutableStateFlow(TorrentCacheStats())
    val updateInfo = MutableStateFlow<TvUpdateInfo?>(null)
    val toastMessage = MutableStateFlow<String?>(null)

    private var activeStreamRequestId: String? = null
    private var streamCollectJob: Job? = null
    private var searchJob: Job? = null
    private var traktPollJob: Job? = null
    private var pendingDeepLinkUrl: String? = null
    private var isResumingContinueWatching = false

    init {
        scope.launch {
            rust.streamsChunkEvents.collect { chunk ->
                if (chunk.requestId == activeStreamRequestId) {
                    val current = detail.value ?: return@collect
                    val existing = current.streamGroups.toMutableList()
                    val idx = existing.indexOfFirst { it.manifestUrl == chunk.group.manifestUrl }
                    if (idx >= 0) existing[idx] = chunk.group else existing.add(chunk.group)
                    detail.value = current.copy(streamGroups = existing)
                }
            }
        }
        scope.launch {
            rust.downloadsEvents.collect { snap ->
                downloads.value = snap
                val activeCount = snap.items.count { it.status == "downloading" || it.status == "queued" }
                if (activeCount > 0 || playerTarget.value != null) {
                    NuvioMediaService.startOrUpdate(
                        appContext,
                        title = playerTarget.value?.title ?: "Nuvio Offline Downloads",
                        subtitle = if (activeCount > 0) "$activeCount active download(s)" else "Playback active",
                    )
                } else if (playerTarget.value == null) {
                    NuvioMediaService.stop(appContext)
                }
            }
        }
        scope.launch {
            rust.watchPartyEvents.collect { ev ->
                when (ev.event) {
                    "status_changed" -> ev.status?.let { watchPartyStatus.value = it }
                    "remote_sync" -> {
                        val state = ev.state ?: return@collect
                        remoteWatchPartySync.tryEmit((ev.senderName ?: "Peer") to state)
                    }
                    "chat_message" -> {
                        val line = WatchPartyChatLine(
                            senderName = ev.senderName ?: "Peer",
                            text = ev.text.orEmpty(),
                            tsMs = ev.tsMs ?: System.currentTimeMillis(),
                        )
                        watchPartyChat.value = (watchPartyChat.value + line).takeLast(40)
                    }
                    "notice" -> ev.message?.let { showToast(it) }
                }
            }
        }
        scope.launch {
            rust.pairInputEvents.collect { payload ->
                lastPairInput.value = payload
                when (payload.kind) {
                    "addon_url" -> {
                        installAddon(payload.value)
                        showQrDialogFor.value = null
                    }
                    "stream_url" -> {
                        playDirectUrl(payload.value, title = "Network Stream")
                        showQrDialogFor.value = null
                    }
                    else -> showToast("Received input: ${payload.value}")
                }
            }
        }
        scope.launch {
            rust.handoffEvents.collect { p ->
                showToast("Handoff received: ${p.title}")
                launchResolvedTarget(
                    PlayerLaunchTarget(
                        url = p.url,
                        headers = p.headers,
                        title = p.title,
                        subtitle = p.subtitle,
                        contentId = p.contentId,
                        contentType = p.contentType,
                        videoId = p.videoId,
                        imdbId = p.imdbId,
                        poster = p.poster,
                        backdrop = p.backdrop,
                        seasonNumber = p.seasonNumber,
                        episodeNumber = p.episodeNumber,
                        episodeTitle = p.episodeTitle,
                        resumePositionMs = p.positionMs,
                        isOfflineOrLoopback = p.url.startsWith("http://127.0.0.1"),
                        preferredAudioLang = p.audioLang,
                        preferredSubLang = p.subLang,
                        launchNonce = System.nanoTime(),
                    )
                )
            }
        }
    }

    fun saveLastPackHint(contentId: String, stream: StreamItem) {
        val hash = stream.infoHash?.trim()?.lowercase().orEmpty()
        val binge = stream.behaviorHints?.bingeGroup?.trim().orEmpty()
        if (hash.isEmpty() && binge.isEmpty()) return
        prefs.edit {
            putString("pack_hash_$contentId", hash)
            putString("pack_binge_$contentId", binge)
        }
    }

    fun getLastPackHint(contentId: String): Pair<String, String> {
        return (prefs.getString("pack_hash_$contentId", "").orEmpty()) to
            (prefs.getString("pack_binge_$contentId", "").orEmpty())
    }

    private fun loadTvPrefs(): TvDevicePrefs {
        val raw = prefs.getString("tv_prefs_json", null) ?: return TvDevicePrefs()
        return runCatching { rust.json.decodeFromString<TvDevicePrefs>(raw) }.getOrDefault(TvDevicePrefs())
    }

    fun updateTvPrefs(transform: (TvDevicePrefs) -> TvDevicePrefs) {
        val next = transform(tvPrefs.value)
        tvPrefs.value = next
        prefs.edit { putString("tv_prefs_json", rust.json.encodeToString(TvDevicePrefs.serializer(), next)) }
        if (next.customDownloadsDir != null) {
            scope.launch {
                runCatching { rust.updateStoragePaths(next.customDownloadsDir) }
                refreshDownloads()
            }
        }
    }

    fun showToast(message: String) {
        toastMessage.value = message
        scope.launch {
            delay(4000L)
            if (toastMessage.value == message) toastMessage.value = null
        }
    }

    fun handleIncomingIntent(intent: Intent?) {
        val uri = intent?.data ?: return
        if (uri.scheme.equals("stremio", ignoreCase = true)) {
            val normalized = uri.toString()
                .replaceFirst("stremio://", "https://", ignoreCase = true)
            if (initialized.value) {
                scope.launch { installAddon(normalized) }
            } else {
                pendingDeepLinkUrl = normalized
            }
        }
    }

    fun startup() {
        if (initialized.value || bootstrapping.value) return
        scope.launch {
            bootstrapping.value = true
            initError.value = null
            try {
                rust.init(tvPrefs.value.customDownloadsDir)
                initialized.value = true
                refreshBootstrap(forceRefresh = true)
                refreshDownloads()
                refreshTraktStatus()
                refreshCacheStats()
                pendingDeepLinkUrl?.let { url ->
                    pendingDeepLinkUrl = null
                    installAddon(url)
                }
            } catch (t: Throwable) {
                initError.value = t.message ?: "Failed to initialize Nuvio engine"
            } finally {
                bootstrapping.value = false
            }
        }
    }

    suspend fun refreshBootstrap(forceRefresh: Boolean = false) {
        val boot = rust.bootstrapApp(forceRefresh)
        activeProfile.value = boot.activeProfile
        profiles.value = boot.profiles
        addons.value = boot.addons
        continueWatching.value = boot.continueWatching
        syncWatchNextChannel(boot.continueWatching)
        watchedKeys.value = boot.watchedKeys.toSet()
        libraryItems.value = boot.libraryItems
        settings.value = boot.settings
        traktConnected.value = boot.traktConnected
        syncDiscoverDefaults(boot.settings, boot.addons)
        loadHomeCatalogs(boot.addons, boot.settings)
        if (currentTab.value == NavTab.CALENDAR) loadCalendar()
    }

    private fun syncWatchNextChannel(entries: List<WatchProgressEntry>) {
        scope.launch(Dispatchers.IO) {
            WatchNextPublisher.syncContinueWatching(appContext, entries)
        }
    }

    private fun syncDiscoverDefaults(s: PlayerSettings, addonList: List<AddonWithManifest>) {
        val type = s.discoverLastType?.takeIf { it.isNotBlank() } ?: "movie"
        val key = s.discoverLastCatalogKey?.takeIf { it.isNotBlank() }
            ?: addonList.firstOrNull { it.addon.enabled && it.homeCatalogs.any { c -> c.mediaType == type } }
                ?.let { a -> "${a.addon.manifestUrl}|$type|${a.homeCatalogs.first { it.mediaType == type }.catalogId}" }
            ?: ""
        val genre = s.discoverLastGenre ?: ""
        discover.value = discover.value.copy(
            mediaType = type,
            selectedCatalogKey = key,
            selectedGenre = genre,
        )
    }

    private fun loadHomeCatalogs(addonList: List<AddonWithManifest>, s: PlayerSettings) {
        val hidden = s.hiddenHomeCatalogs.toSet()
        val entries = mutableListOf<Triple<String, AddonWithManifest, HomeCatalogSummary>>()
        addonList.filter { it.addon.enabled }.forEach { addon ->
            addon.homeCatalogs.forEach { cat ->
                val key = "${addon.addon.manifestUrl}|${cat.mediaType}|${cat.catalogId}"
                if (cat.isHomeCatalog && key !in hidden) {
                    entries += Triple(key, addon, cat)
                }
            }
        }
        val orderMap = s.customHomeCatalogOrder.withIndex().associate { it.value to it.index }
        val sorted = entries.sortedBy { orderMap[it.first] ?: Int.MAX_VALUE }.take(12)
        sorted.forEach { (key, addon, cat) ->
            scope.launch {
                runCatching {
                    rust.fetchCatalog(addon.addon.manifestUrl, cat.mediaType, cat.catalogId)
                }.onSuccess { resp ->
                    val next = homeCatalogRows.value.toMutableMap()
                    next[key] = resp
                    homeCatalogRows.value = next
                    refreshDiscoveryFeed()
                }
            }
        }
        refreshBecauseYouWatched()
    }

    fun refreshDiscoveryFeed() {
        discoveryFeedJob?.cancel()
        discoveryFeedJob = scope.launch {
            delay(300L)
            val allMetas = homeCatalogRows.value.values.flatMap { it.metas }.take(140)
            if (allMetas.isEmpty()) return@launch
            val prefGenres = libraryItems.value.flatMap { it.genres }.distinct().take(6)
            runCatching {
                rust.fetchHomeDiscoveryFeed(
                    items = allMetas,
                    watchedKeys = watchedKeys.value.toList(),
                    preferredGenres = prefGenres,
                    seed = surpriseSeed,
                )
            }.onSuccess { feed ->
                discoveryFeed.value = feed
            }
        }
    }

    fun openSurpriseMe() {
        surpriseSeed++
        val allMetas = homeCatalogRows.value.values.flatMap { it.metas }.take(140)
        if (allMetas.isEmpty()) {
            showToast("Catalogs are still loading...")
            return
        }
        val prefGenres = libraryItems.value.flatMap { it.genres }.distinct().take(6)
        scope.launch {
            runCatching {
                rust.fetchHomeDiscoveryFeed(
                    items = allMetas,
                    watchedKeys = watchedKeys.value.toList(),
                    preferredGenres = prefGenres,
                    seed = surpriseSeed,
                )
            }.onSuccess { feed ->
                discoveryFeed.value = feed
                surpriseModalPick.value = feed.surprisePick
            }
        }
    }

    private fun refreshBecauseYouWatched() {
        val seed = continueWatching.value.firstOrNull() ?: return
        scope.launch {
            runCatching {
                rust.fetchRelated(seed.contentType, seed.contentId, seed.title, emptyList())
            }.onSuccess { rel ->
                if (rel.isNotEmpty()) {
                    becauseYouWatched.value = seed.title to rel
                }
            }
        }
    }

    fun toggleLibraryForPreview(item: MetaPreview) {
        scope.launch {
            runCatching {
                rust.toggleLibrary(
                    LibraryItemInput(
                        contentId = item.id,
                        contentType = item.type,
                        name = item.name,
                        poster = item.poster,
                        banner = item.background ?: item.landscapePoster,
                        logo = item.logo,
                        description = item.description,
                        releaseInfo = item.releaseInfo,
                        imdbRating = item.imdbRating,
                        genres = item.genres,
                    )
                )
            }.onSuccess { res ->
                showToast(if (res.saved) "Added to Watchlist" else "Removed from Watchlist")
                refreshBootstrap(forceRefresh = false)
            }
        }
    }

    fun toggleHandoffReceiver() = scope.launch {
        if (handoffInfo.value != null) {
            runCatching { rust.stopHandoffReceiver() }
            handoffInfo.value = null
            showToast("Stopped LAN Handoff Receiver")
        } else {
            runCatching { rust.startHandoffReceiver() }
                .onSuccess {
                    handoffInfo.value = it
                    showToast("LAN Handoff listening on ${it.receiveUrl}")
                }
                .onFailure { showToast("Handoff error: ${it.message}") }
        }
    }

    suspend fun sendHandoffToTarget(targetUrl: String, payload: HandoffPayload): Boolean {
        val trimmed = targetUrl.trim()
        if (trimmed.isEmpty()) {
            showToast("Enter the Desktop LAN Handoff URL first")
            return false
        }
        if (payload.url.startsWith("http://127.0.0.1") || payload.url.startsWith("file://") || payload.url.startsWith("content://")) {
            showToast("Local/P2P streams cannot be beamed over LAN — use a direct/debrid HTTP stream")
            return false
        }
        return runCatching { rust.sendHandoff(trimmed, payload) }
            .onSuccess { showToast("Beamed playback to device!") }
            .onFailure { showToast("Handoff failed: ${it.message}") }
            .isSuccess
    }

    fun selectTab(tab: NavTab) {
        currentTab.value = tab
        if (tab == NavTab.CALENDAR && calendarEpisodes.value.isEmpty()) {
            scope.launch { loadCalendar() }
        } else if (tab == NavTab.DOWNLOADS) {
            scope.launch { refreshDownloads() }
        } else if (tab == NavTab.DISCOVER && discover.value.items.isEmpty() && discover.value.selectedCatalogKey.isNotBlank()) {
            loadDiscoverCatalog(reset = true)
        }
    }

    suspend fun loadCalendar() {
        runCatching { rust.fetchCalendarUpcoming() }
            .onSuccess { calendarEpisodes.value = it }
            .onFailure { showToast("Calendar sync failed: ${it.message}") }
    }

    fun updateDiscoverFilter(mediaType: String? = null, catalogKey: String? = null, genre: String? = null) {
        val cur = discover.value
        val nextType = mediaType ?: cur.mediaType
        val nextKey = catalogKey ?: cur.selectedCatalogKey
        val nextGenre = genre ?: cur.selectedGenre
        discover.value = cur.copy(mediaType = nextType, selectedCatalogKey = nextKey, selectedGenre = nextGenre)
        scope.launch {
            val nextSettings = settings.value.copy(
                discoverLastType = nextType,
                discoverLastCatalogKey = nextKey.ifBlank { null },
                discoverLastGenre = nextGenre.ifBlank { null },
            )
            runCatching { settings.value = rust.saveSettings(nextSettings) }
        }
        loadDiscoverCatalog(reset = true)
    }

    fun loadDiscoverCatalog(reset: Boolean) {
        val state = discover.value
        val parts = state.selectedCatalogKey.split("|")
        if (parts.size < 3) return
        val manifestUrl = parts[0]
        val mediaType = parts[1]
        val catalogId = parts[2]
        val skip = if (reset) null else state.nextSkip
        scope.launch {
            discover.value = discover.value.copy(loading = true, error = null)
            runCatching {
                rust.fetchCatalog(
                    manifestUrl = manifestUrl,
                    mediaType = mediaType,
                    catalogId = catalogId,
                    genre = state.selectedGenre.ifBlank { null },
                    skip = skip,
                )
            }.onSuccess { resp ->
                val merged = if (reset) resp.metas else (discover.value.items + resp.metas).distinctBy { "${it.type}:${it.id}" }
                discover.value = discover.value.copy(
                    items = merged,
                    nextSkip = resp.nextSkip,
                    loading = false,
                )
            }.onFailure { err ->
                discover.value = discover.value.copy(loading = false, error = err.message)
            }
        }
    }

    fun runSearch(query: String) {
        val trimmed = query.trim()
        search.value = search.value.copy(query = query)
        searchJob?.cancel()
        if (trimmed.length < 2) {
            search.value = search.value.copy(localResults = emptyList(), addonGroups = emptyList(), loading = false)
            return
        }
        searchJob = scope.launch {
            search.value = search.value.copy(loading = true, error = null)
            val local = runCatching { rust.queryLocalSearch(trimmed, 24) }.getOrDefault(emptyList())
            val remote = runCatching { rust.searchAddons(trimmed) }.getOrDefault(emptyList())
            if (isActive) {
                search.value = search.value.copy(
                    query = query,
                    localResults = local,
                    addonGroups = remote,
                    loading = false,
                )
            }
        }
    }

    fun openDetail(mediaType: String, id: String, title: String = "", poster: String? = null) {
        detail.value = DetailUiState(
            mediaType = mediaType,
            id = id,
            initialTitle = title,
            initialPoster = poster,
            loadingMeta = true,
        )
        scope.launch {
            runCatching { rust.fetchMeta(mediaType, id) }
                .onSuccess { resp ->
                    val meta = resp.meta
                    val videos = meta.videos
                    val seasons = videos.mapNotNull { it.season }.distinct().sorted()
                    val cwEntry = continueWatching.value.firstOrNull { it.contentId == meta.id }
                    val defaultSeason = cwEntry?.seasonNumber ?: seasons.firstOrNull { it > 0 } ?: seasons.firstOrNull()
                    val defaultVideoId = cwEntry?.videoId
                        ?: videos.firstOrNull { it.season == defaultSeason }?.id
                        ?: if (meta.type != "series") meta.id else videos.firstOrNull()?.id

                    if (detail.value?.id == meta.id) {
                        detail.value = detail.value?.copy(
                            loadingMeta = false,
                            meta = meta,
                            selectedSeason = defaultSeason,
                            activeVideoId = defaultVideoId,
                        )
                        if (defaultVideoId != null) {
                            loadStreamsAndSubtitles(meta.type, defaultVideoId)
                        }
                    }
                    launch {
                        runCatching { rust.fetchRelated(meta.type, meta.id, meta.name, meta.genres) }
                            .onSuccess { rel ->
                                if (detail.value?.id == meta.id) {
                                    detail.value = detail.value?.copy(related = rel)
                                }
                            }
                    }
                }
                .onFailure { err ->
                    if (detail.value?.id == id) {
                        detail.value = detail.value?.copy(loadingMeta = false, error = err.message ?: "Failed to load details")
                    }
                }
        }
    }

    fun closeDetail() {
        streamCollectJob?.cancel()
        detail.value = null
    }

    fun selectSeason(season: Int) {
        detail.value = detail.value?.copy(selectedSeason = season)
    }

    fun loadStreamsAndSubtitles(mediaType: String, videoId: String) {
        val current = detail.value ?: return
        val reqId = UUID.randomUUID().toString()
        activeStreamRequestId = reqId
        streamCollectJob?.cancel()
        detail.value = current.copy(
            activeVideoId = videoId,
            loadingStreams = true,
            streamGroups = emptyList(),
            subtitles = emptyList(),
            error = null,
        )
        streamCollectJob = scope.launch {
            val video = detail.value?.meta?.videos?.firstOrNull { it.id == videoId }
            val metaStreams = video?.streams.orEmpty()
            val finalGroups = runCatching {
                rust.fetchStreamsProgressive(reqId, mediaType, videoId)
            }.getOrElse { emptyList() }
            if (activeStreamRequestId == reqId && detail.value != null) {
                val merged = if (metaStreams.isNotEmpty()) {
                    listOf(AddonStreamGroup("meta", "Built-in Episode Streams", "meta://", metaStreams)) + finalGroups
                } else finalGroups
                detail.value = detail.value?.copy(loadingStreams = false, streamGroups = merged)
            }
            runCatching { rust.fetchSubtitles(mediaType, videoId) }
                .onSuccess { subs ->
                    if (activeStreamRequestId == reqId && detail.value != null) {
                        detail.value = detail.value?.copy(subtitles = subs)
                    }
                }
        }
    }

    fun playAutoSelectedFromDetail(videoIdOverride: String? = null) {
        val d = detail.value ?: return
        val meta = d.meta ?: return
        val vid = videoIdOverride ?: d.activeVideoId ?: meta.id
        scope.launch {
            resolvingInstantPlay.value = true
            try {
                var groups = d.streamGroups
                if (groups.isEmpty() || d.activeVideoId != vid) {
                    showToast("Finding best stream...")
                    groups = runCatching {
                        rust.fetchStreamsProgressive(UUID.randomUUID().toString(), meta.type, vid)
                    }.getOrDefault(emptyList())
                }
                val flat = groups.flatMap { it.streams }
                if (flat.isEmpty()) {
                    showToast("No playable streams found")
                    return@launch
                }
                val s = settings.value
                val rulesJson = buildJsonObject {
                    put("enabled", s.autoSelectEnabled)
                    put("max_resolution", s.autoSelectMaxResolution)
                    put("prefer_cached", s.autoSelectPreferCached)
                    put("exclude_dv", s.autoSelectExcludeDv)
                    put("exclude_hdr", s.autoSelectExcludeHdr)
                    s.autoSelectMaxSizeGb?.let { put("max_size_gb", it) }
                }
                val pickedIdx = runCatching { rust.autoSelectStream(flat, rulesJson) }.getOrNull() ?: 0
                val stream = flat.getOrElse(pickedIdx) { flat.first() }
                playStreamFromDetailSuspend(stream, vid)
            } finally {
                resolvingInstantPlay.value = false
            }
        }
    }

    fun playStreamFromDetail(stream: StreamItem, videoIdOverride: String? = null) {
        scope.launch { playStreamFromDetailSuspend(stream, videoIdOverride) }
    }

    private suspend fun playStreamFromDetailSuspend(stream: StreamItem, videoIdOverride: String? = null) {
        val d = detail.value ?: return
        val meta = d.meta ?: return
        val vid = videoIdOverride ?: d.activeVideoId ?: meta.id
        val episode = meta.videos.firstOrNull { it.id == vid }
        val queue = buildEpisodeQueue(meta, vid)
        val resumeMs = continueWatching.value.firstOrNull { it.videoId == vid }?.positionMs ?: 0L
        val fallbacks = d.streamGroups.flatMap { it.streams }.filter { it !== stream }
        if (meta.videos.isNotEmpty()) {
            saveLastPackHint(meta.id, stream)
        }

        val target = resolveStreamToLaunchTarget(
            stream = stream,
            fallbacks = fallbacks,
            title = meta.name,
            subtitle = episode?.let { "S${it.season ?: 1}E${it.episode ?: 1} • ${it.title}" },
            contentId = meta.id,
            contentType = meta.type,
            videoId = vid,
            imdbId = meta.imdbId,
            poster = meta.poster,
            backdrop = meta.background ?: meta.poster,
            logo = meta.logo,
            cast = meta.cast,
            plot = meta.description,
            seasonNumber = episode?.season,
            episodeNumber = episode?.episode,
            episodeTitle = episode?.title,
            resumePositionMs = resumeMs,
            episodesQueue = queue,
        ) ?: return
        launchResolvedTarget(target)
    }

    suspend fun launchResolvedTarget(target: PlayerLaunchTarget) {
        val prev = playerTarget.value
        if (prev != null) {
            if (prev.p2pSessionId != null && prev.p2pSessionId != target.p2pSessionId) {
                rust.stopSession(prev.p2pSessionId)
            }
            if (prev.localSessionId != null && prev.localSessionId != target.localSessionId) {
                rust.unregisterLocalMedia(prev.localSessionId)
            }
        }
        val stamped = if (target.launchNonce == 0L) target.copy(launchNonce = System.nanoTime()) else target
        val s = settings.value
        if (s.externalPlayerPreset != "none" || !s.externalPlayerPath.isNullOrBlank()) {
            externalLaunchRequest.emit(stamped)
        } else {
            playerTarget.value = stamped
            NuvioMediaService.startOrUpdate(appContext, stamped.title, stamped.subtitle ?: "Playing on Nuvio TV")
        }
    }

    private fun buildEpisodeQueue(meta: MetaDetail, currentVideoId: String): List<NextEpisodeTargetInfo> {
        if (meta.videos.isEmpty()) return emptyList()
        val sorted = meta.videos.sortedWith(compareBy({ it.season ?: 0 }, { it.episode ?: 0 }))
        val idx = sorted.indexOfFirst { it.id == currentVideoId }
        if (idx < 0 || idx + 1 >= sorted.size) return emptyList()
        return sorted.drop(idx + 1).take(12).map { ep ->
            NextEpisodeTargetInfo(
                videoId = ep.id,
                title = ep.title,
                seasonNumber = ep.season,
                episodeNumber = ep.episode,
                backdrop = ep.thumbnail ?: meta.background ?: meta.poster,
            )
        }
    }

    suspend fun resolveStreamToLaunchTarget(
        stream: StreamItem,
        fallbacks: List<StreamItem>,
        title: String,
        subtitle: String?,
        contentId: String,
        contentType: String,
        videoId: String,
        imdbId: String?,
        poster: String?,
        backdrop: String?,
        logo: String? = null,
        cast: List<MetaCastMember> = emptyList(),
        plot: String? = null,
        seasonNumber: Int?,
        episodeNumber: Int?,
        episodeTitle: String?,
        resumePositionMs: Long,
        episodesQueue: List<NextEpisodeTargetInfo>,
    ): PlayerLaunchTarget? {
        val directUrl = stream.url?.trim()?.takeIf { it.isNotEmpty() }
        val linkCacheKey = if (directUrl != null && stream.infoHash.isNullOrBlank()) {
            "$videoId|${stream.displayTitle()}|$directUrl"
        } else null

        if (directUrl != null) {
            linkCacheKey?.let {
                runCatching {
                    rust.setStreamLinkCache(it, directUrl, stream.effectiveHeaders(), stream.score?.resolution)
                }
            }
            return PlayerLaunchTarget(
                url = directUrl,
                headers = stream.effectiveHeaders(),
                linkCacheKey = linkCacheKey,
                fallbackStreams = fallbacks,
                title = title,
                subtitle = subtitle,
                contentId = contentId,
                contentType = contentType,
                videoId = videoId,
                imdbId = imdbId,
                poster = poster,
                backdrop = backdrop,
                logo = logo,
                cast = cast,
                plot = plot,
                seasonNumber = seasonNumber,
                episodeNumber = episodeNumber,
                episodeTitle = episodeTitle,
                resumePositionMs = resumePositionMs,
                isOfflineOrLoopback = directUrl.startsWith("http://127.0.0.1"),
                episodesQueue = episodesQueue,
                preferredResolution = stream.score?.resolution,
                preferredBingeGroup = stream.behaviorHints?.bingeGroup,
                preferP2p = false,
            )
        }

        if (!stream.infoHash.isNullOrBlank()) {
            if (!settings.value.p2pEnabled) {
                showToast("Enable P2P Engine in Settings to play torrent streams")
                return null
            }
            showToast("Starting P2P swarm buffer...")
            return runCatching {
                val started = rust.startP2pStream(
                    infoHash = stream.infoHash,
                    fileIdx = stream.fileIdx,
                    magnetUri = null,
                    sources = stream.sources,
                    fileMustInclude = stream.fileMustInclude ?: stream.behaviorHints?.filename,
                )
                PlayerLaunchTarget(
                    url = started.streamUrl,
                    headers = emptyMap(),
                    fallbackStreams = fallbacks,
                    title = title,
                    subtitle = subtitle,
                    contentId = contentId,
                    contentType = contentType,
                    videoId = videoId,
                    imdbId = imdbId,
                    p2pSessionId = started.sessionId,
                    poster = poster,
                    backdrop = backdrop,
                    logo = logo,
                    cast = cast,
                    plot = plot,
                    seasonNumber = seasonNumber,
                    episodeNumber = episodeNumber,
                    episodeTitle = episodeTitle,
                    resumePositionMs = resumePositionMs,
                    isOfflineOrLoopback = true,
                    episodesQueue = episodesQueue,
                    preferredResolution = stream.score?.resolution,
                    preferredBingeGroup = stream.behaviorHints?.bingeGroup,
                    preferP2p = true,
                )
            }.onFailure {
                showToast("P2P start failed: ${it.message}")
            }.getOrNull()
        }

        showToast("Unsupported stream source")
        return null
    }

    fun resumeContinueWatching(entry: WatchProgressEntry) {
        if (isResumingContinueWatching) return
        isResumingContinueWatching = true
        scope.launch {
            try {
                showToast("Resuming ${entry.title}...")
                val groups = runCatching {
                    rust.fetchStreamsProgressive(UUID.randomUUID().toString(), entry.contentType, entry.videoId)
                }.getOrDefault(emptyList())
                val flat = groups.flatMap { it.streams }
                if (flat.isEmpty()) {
                    openDetail(entry.contentType, entry.contentId, entry.title, entry.poster)
                    return@launch
                }
                val s = settings.value
                val rulesJson = buildJsonObject {
                    put("enabled", s.autoSelectEnabled)
                    put("max_resolution", s.autoSelectMaxResolution)
                    put("prefer_cached", s.autoSelectPreferCached)
                    put("exclude_dv", s.autoSelectExcludeDv)
                    put("exclude_hdr", s.autoSelectExcludeHdr)
                    s.autoSelectMaxSizeGb?.let { put("max_size_gb", it) }
                }
                val pickedIdx = runCatching { rust.autoSelectStream(flat, rulesJson) }.getOrNull() ?: 0
                val stream = flat.getOrElse(pickedIdx) { flat.first() }
                val target = resolveStreamToLaunchTarget(
                    stream = stream,
                    fallbacks = flat.filter { it !== stream },
                    title = entry.title,
                    subtitle = entry.episodeTitle,
                    contentId = entry.contentId,
                    contentType = entry.contentType,
                    videoId = entry.videoId,
                    imdbId = entry.contentId.takeIf { it.startsWith("tt") },
                    poster = entry.poster,
                    backdrop = entry.backdrop ?: entry.poster,
                    seasonNumber = entry.seasonNumber,
                    episodeNumber = entry.episodeNumber,
                    episodeTitle = entry.episodeTitle,
                    resumePositionMs = entry.positionMs,
                    episodesQueue = emptyList(),
                ) ?: return@launch
                launchResolvedTarget(target)
            } finally {
                isResumingContinueWatching = false
            }
        }
    }

    fun playDirectUrl(url: String, title: String = "Network Stream") {
        val target = PlayerLaunchTarget(
            url = url,
            title = title,
            contentId = "direct:${url.hashCode()}",
            contentType = "movie",
            videoId = url,
            isOfflineOrLoopback = url.startsWith("http://127.0.0.1") || url.startsWith("file://") || url.startsWith("content://"),
        )
        scope.launch { launchResolvedTarget(target) }
    }

    fun playSafOrLocalUri(uri: Uri, displayName: String?) {
        scope.launch {
            if (uri.scheme == "file" || uri.scheme == null) {
                val path = uri.path ?: return@launch
                runCatching { rust.registerLocalMedia(path) }.onSuccess { local ->
                    launchResolvedTarget(
                        PlayerLaunchTarget(
                            url = local.streamUrl,
                            title = local.parsedTitle.ifBlank { displayName ?: local.fileName },
                            contentId = "local:${local.fileName}",
                            contentType = if (local.episodeNumber != null) "series" else "movie",
                            videoId = local.fileName,
                            localSessionId = local.sessionId,
                            seasonNumber = local.seasonNumber,
                            episodeNumber = local.episodeNumber,
                            isOfflineOrLoopback = true,
                        )
                    )
                }.onFailure { showToast("Local file error: ${it.message}") }
            } else {
                val label = displayName?.substringBeforeLast('.') ?: "Local USB Media"
                launchResolvedTarget(
                    PlayerLaunchTarget(
                        url = uri.toString(),
                        title = label,
                        contentId = "local:${uri.lastPathSegment ?: label}",
                        contentType = "movie",
                        videoId = uri.toString(),
                        isOfflineOrLoopback = true,
                    )
                )
            }
        }
    }

    fun closePlayer() {
        val current = playerTarget.value
        playerTarget.value = null
        scope.launch {
            current?.p2pSessionId?.let { rust.stopSession(it) }
            current?.localSessionId?.let { rust.unregisterLocalMedia(it) }
            if (downloads.value.items.none { it.status == "downloading" || it.status == "queued" }) {
                NuvioMediaService.stop(appContext)
            }
            runCatching { refreshBootstrap(forceRefresh = false) }
        }
    }

    fun toggleLibraryForMeta(meta: MetaDetail) {
        scope.launch {
            runCatching {
                rust.toggleLibrary(
                    LibraryItemInput(
                        contentId = meta.id,
                        contentType = meta.type,
                        name = meta.name,
                        poster = meta.poster,
                        banner = meta.background,
                        logo = meta.logo,
                        description = meta.description,
                        releaseInfo = meta.releaseInfo,
                        imdbRating = meta.imdbRating,
                        genres = meta.genres,
                    )
                )
            }.onSuccess { res ->
                showToast(if (res.saved) "Saved to Library" else "Removed from Library")
                refreshBootstrap(forceRefresh = false)
            }
        }
    }

    fun startOfflineDownload(stream: StreamItem, meta: MetaDetail, videoId: String) {
        val ep = meta.videos.firstOrNull { it.id == videoId }
        scope.launch {
            runCatching {
                rust.startDownload(
                    StartDownloadInput(
                        contentId = meta.id,
                        contentType = meta.type,
                        videoId = videoId,
                        title = meta.name,
                        episodeTitle = ep?.title,
                        seasonNumber = ep?.season,
                        episodeNumber = ep?.episode,
                        poster = meta.poster,
                        backdrop = meta.background ?: meta.poster,
                        url = stream.url,
                        headers = stream.effectiveHeaders().takeIf { it.isNotEmpty() },
                        infoHash = stream.infoHash,
                        fileIdx = stream.fileIdx,
                        fileMustInclude = stream.fileMustInclude ?: stream.behaviorHints?.filename,
                        sources = stream.sources.takeIf { it.isNotEmpty() },
                        suggestedFileName = stream.behaviorHints?.filename,
                        totalBytes = stream.score?.sizeBytes ?: stream.behaviorHints?.videoSize,
                    )
                )
            }.onSuccess {
                showToast("Queued offline download")
                refreshDownloads()
            }.onFailure { err ->
                showToast("Download failed: ${err.message}")
            }
        }
    }

    suspend fun refreshDownloads() {
        runCatching { rust.listDownloads() }.onSuccess { downloads.value = it }
    }

    fun pauseDownload(id: String) = scope.launch {
        runCatching { rust.pauseDownload(id); refreshDownloads() }
            .onFailure { showToast("Pause failed: ${it.message}") }
    }
    fun resumeDownload(id: String) = scope.launch {
        runCatching { rust.resumeDownload(id); refreshDownloads() }
            .onFailure { showToast("Resume failed: ${it.message}") }
    }
    fun removeDownload(id: String) = scope.launch {
        runCatching { rust.removeDownload(id); refreshDownloads() }
            .onFailure { showToast("Remove failed: ${it.message}") }
    }
    fun pauseAllDownloads() = scope.launch {
        val targets = downloads.value.items.filter { it.status == "downloading" || it.status == "queued" }
        targets.forEach { runCatching { rust.pauseDownload(it.id) } }
        refreshDownloads()
    }
    fun resumeAllDownloads() = scope.launch {
        val targets = downloads.value.items.filter { it.status == "paused" || it.status == "failed" }
        targets.forEach { runCatching { rust.resumeDownload(it.id) } }
        refreshDownloads()
    }
    fun clearCompletedDownloads() = scope.launch {
        val targets = downloads.value.items.filter { it.status == "completed" }
        targets.forEach { runCatching { rust.removeDownload(it.id) } }
        refreshDownloads()
    }
    fun markWatchProgressWatched(entry: WatchProgressEntry) = scope.launch {
        runCatching {
            rust.markWatched(
                MarkWatchedInput(
                    contentId = entry.contentId,
                    contentType = entry.contentType,
                    videoId = entry.videoId,
                    title = entry.title,
                    poster = entry.poster,
                    backdrop = entry.backdrop,
                    seasonNumber = entry.seasonNumber,
                    episodeNumber = entry.episodeNumber,
                    episodeTitle = entry.episodeTitle,
                    durationMs = entry.durationMs.takeIf { it > 0L },
                )
            )
            refreshBootstrap(forceRefresh = false)
            showToast("Marked as watched")
        }.onFailure { showToast("Failed: ${it.message}") }
    }
    fun removeWatchProgressEntry(progressKey: String) = scope.launch {
        runCatching {
            rust.removeWatchProgress(progressKey)
            refreshBootstrap(forceRefresh = false)
        }.onFailure { showToast("Failed: ${it.message}") }
    }
    fun toggleWatchedForMeta(meta: MetaDetail, currentlyWatched: Boolean, episodeVideoId: String? = null) = scope.launch {
        val ep = episodeVideoId?.let { vid -> meta.videos.firstOrNull { it.id == vid } }
        val progressKey = if (ep?.season != null && ep.episode != null) {
            "${meta.id}_s${ep.season}e${ep.episode}"
        } else meta.id
        runCatching {
            if (currentlyWatched) {
                rust.removeWatchProgress(progressKey)
                meta.imdbId?.takeIf { it != meta.id && ep == null }?.let {
                    runCatching { rust.removeWatchProgress(it) }
                }
                showToast("Removed from Watched")
            } else {
                val parsedMins = meta.runtime?.filter { it.isDigit() }?.toLongOrNull()
                rust.markWatched(
                    MarkWatchedInput(
                        contentId = meta.id,
                        contentType = meta.type,
                        videoId = ep?.id ?: meta.id,
                        title = meta.name,
                        poster = meta.poster,
                        backdrop = ep?.thumbnail ?: meta.background,
                        seasonNumber = ep?.season,
                        episodeNumber = ep?.episode,
                        episodeTitle = ep?.title,
                        durationMs = ep?.runtimeMinutes?.toLong()?.times(60_000L)
                            ?: parsedMins?.times(60_000L),
                    )
                )
                showToast("Marked as watched")
            }
            refreshBootstrap(forceRefresh = false)
        }.onFailure { showToast("Failed: ${it.message}") }
    }
    fun toggleWatchedForSeason(meta: MetaDetail, episodes: List<VideoItem>, markWatched: Boolean) = scope.launch {
        runCatching {
            episodes.forEach { ep ->
                val epKey = if (ep.season != null && ep.episode != null) {
                    "${meta.id}_s${ep.season}e${ep.episode}"
                } else ep.id
                if (markWatched) {
                    rust.markWatched(
                        MarkWatchedInput(
                            contentId = meta.id,
                            contentType = meta.type,
                            videoId = ep.id,
                            title = meta.name,
                            poster = meta.poster,
                            backdrop = ep.thumbnail ?: meta.background,
                            seasonNumber = ep.season,
                            episodeNumber = ep.episode,
                            episodeTitle = ep.title,
                            durationMs = ep.runtimeMinutes?.toLong()?.times(60_000L),
                        )
                    )
                } else {
                    runCatching { rust.removeWatchProgress(epKey) }
                }
            }
            refreshBootstrap(forceRefresh = false)
            showToast(if (markWatched) "Season marked watched" else "Season unmarked")
        }.onFailure { showToast("Failed: ${it.message}") }
    }
    fun downloadSeason(meta: MetaDetail, episodes: List<VideoItem>) = scope.launch {
        var queued = 0
        episodes.forEach { ep ->
            val stream = runCatching {
                val groups = rust.fetchStreamsProgressive("dl_${ep.id}", meta.type, ep.id)
                groups.flatMap { it.streams }
                    .filter { !it.url.isNullOrBlank() || !it.infoHash.isNullOrBlank() }
                    .maxByOrNull { it.score?.score ?: 0 }
            }.getOrNull()
            if (stream != null) {
                runCatching {
                    rust.startDownload(
                        StartDownloadInput(
                            contentId = meta.id,
                            contentType = meta.type,
                            videoId = ep.id,
                            title = meta.name,
                            episodeTitle = ep.title,
                            seasonNumber = ep.season,
                            episodeNumber = ep.episode,
                            poster = meta.poster,
                            backdrop = ep.thumbnail ?: meta.background ?: meta.poster,
                            url = stream.url,
                            headers = stream.effectiveHeaders().takeIf { it.isNotEmpty() },
                            infoHash = stream.infoHash,
                            fileIdx = stream.fileIdx,
                            fileMustInclude = stream.fileMustInclude ?: stream.behaviorHints?.filename,
                            sources = stream.sources.takeIf { it.isNotEmpty() },
                            suggestedFileName = stream.behaviorHints?.filename,
                            totalBytes = stream.score?.sizeBytes ?: stream.behaviorHints?.videoSize,
                        )
                    )
                    queued++
                }
            }
        }
        refreshDownloads()
        showToast("Queued $queued episode${if (queued == 1) "" else "s"} for offline download")
    }
    fun playOfflineDownload(rec: OfflineDownloadRecord) = scope.launch {
        runCatching { rust.playDownload(rec.id) }.onSuccess { local ->
            launchResolvedTarget(
                PlayerLaunchTarget(
                    url = local.streamUrl,
                    title = rec.title,
                    subtitle = rec.episodeTitle,
                    contentId = rec.contentId,
                    contentType = rec.contentType,
                    videoId = rec.videoId,
                    imdbId = rec.contentId.takeIf { it.startsWith("tt") },
                    localSessionId = local.sessionId,
                    poster = rec.poster,
                    backdrop = rec.backdrop,
                    seasonNumber = rec.seasonNumber,
                    episodeNumber = rec.episodeNumber,
                    episodeTitle = rec.episodeTitle,
                    isOfflineOrLoopback = true,
                )
            )
        }.onFailure { showToast("Offline playback failed: ${it.message}") }
    }

    fun switchProfile(profileIndex: Int) = scope.launch {
        runCatching {
            val boot = rust.switchProfile(profileIndex)
            activeProfile.value = boot.activeProfile
            profiles.value = boot.profiles
            addons.value = boot.addons
            continueWatching.value = boot.continueWatching
            syncWatchNextChannel(boot.continueWatching)
            watchedKeys.value = boot.watchedKeys.toSet()
            libraryItems.value = boot.libraryItems
            settings.value = boot.settings
            traktConnected.value = boot.traktConnected
            homeCatalogRows.value = emptyMap()
            becauseYouWatched.value = null
            discoveryFeed.value = HomeDiscoveryFeed()
            calendarEpisodes.value = emptyList()
            closeDetail()
            searchJob?.cancel()
            search.value = SearchUiState()
            discover.value = DiscoverUiState()
            syncDiscoverDefaults(boot.settings, boot.addons)
            loadHomeCatalogs(boot.addons, boot.settings)
            showToast("Switched to ${boot.activeProfile.name}")
        }.onFailure { showToast("Profile switch failed: ${it.message}") }
    }

    fun createProfile(name: String, usesPrimaryAddons: Boolean) = scope.launch {
        runCatching { rust.createProfile(name, usesPrimaryAddons) }
            .onSuccess { refreshBootstrap(); showToast("Created profile ${it.name}") }
            .onFailure { showToast("Profile creation failed: ${it.message}") }
    }

    fun deleteProfile(profileIndex: Int) = scope.launch {
        runCatching { rust.deleteProfile(profileIndex) }
            .onSuccess { refreshBootstrap(); showToast("Deleted profile") }
            .onFailure { showToast("Delete failed: ${it.message}") }
    }

    fun installAddon(url: String) = scope.launch {
        runCatching { rust.installAddon(url) }
            .onSuccess { res ->
                refreshBootstrap(forceRefresh = true)
                showToast("Installed ${res.manifest?.name ?: res.addon.manifestUrl}")
            }
            .onFailure { showToast("Addon install failed: ${it.message}") }
    }

    fun toggleAddon(url: String, enabled: Boolean) = scope.launch {
        runCatching { rust.toggleAddon(url, enabled) }.onSuccess { refreshBootstrap(forceRefresh = false) }
    }

    fun removeAddon(url: String) = scope.launch {
        runCatching { rust.removeAddon(url) }.onSuccess {
            refreshBootstrap(forceRefresh = false)
            showToast("Removed addon")
        }
    }

    fun moveAddon(index: Int, delta: Int) = scope.launch {
        val list = addons.value.toMutableList()
        val targetIdx = index + delta
        if (index !in list.indices || targetIdx !in list.indices) return@launch
        val item = list.removeAt(index)
        list.add(targetIdx, item)
        addons.value = list
        runCatching { rust.reorderAddons(list.map { it.addon.manifestUrl }) }
            .onSuccess { refreshBootstrap(forceRefresh = false) }
    }

    fun saveSettings(next: PlayerSettings) = scope.launch {
        runCatching { settings.value = rust.saveSettings(next) }
            .onFailure { showToast("Failed saving settings: ${it.message}") }
    }

    fun startQrPairing(purpose: String) {
        showQrDialogFor.value = purpose
        scope.launch {
            runCatching { rust.startPairServer() }
                .onSuccess { pairServerInfo.value = it }
                .onFailure { showToast("Failed starting LAN server: ${it.message}") }
        }
    }

    fun stopQrPairing() {
        showQrDialogFor.value = null
        scope.launch { rust.stopPairServer() }
    }

    suspend fun refreshTraktStatus() {
        runCatching { rust.getTraktStatus() }.onSuccess {
            traktStatus.value = it
            traktConnected.value = it.connected
        }
    }

    fun startTraktDeviceAuth(clientId: String?, clientSecret: String?) {
        traktPollJob?.cancel()
        scope.launch {
            if (!clientId.isNullOrBlank()) {
                AndroidKeyStoreSecretCipher.putEncrypted(appContext, "trakt_client_id", clientId)
            }
            if (!clientSecret.isNullOrBlank()) {
                AndroidKeyStoreSecretCipher.putEncrypted(appContext, "trakt_client_secret", clientSecret)
            }
            val savedId = clientId?.takeIf { it.isNotBlank() }
                ?: AndroidKeyStoreSecretCipher.getDecrypted(appContext, "trakt_client_id")
            val savedSecret = clientSecret?.takeIf { it.isNotBlank() }
                ?: AndroidKeyStoreSecretCipher.getDecrypted(appContext, "trakt_client_secret")

            runCatching { rust.startTraktDevice(savedId, savedSecret) }
                .onSuccess { code ->
                    traktDeviceCode.value = code
                    traktDevicePollState.value = "Enter code ${code.userCode} at ${code.verificationUrl}"
                    traktPollJob = launch {
                        val intervalMs = (code.interval.coerceAtLeast(5) * 1000L)
                        while (isActive) {
                            delay(intervalMs)
                            val poll = runCatching { rust.pollTraktDevice(code.deviceCode) }.getOrNull() ?: continue
                            when (poll.status) {
                                "authorized" -> {
                                    traktDeviceCode.value = null
                                    traktDevicePollState.value = "Connected!"
                                    refreshTraktStatus()
                                    syncTraktNow()
                                    break
                                }
                                "expired", "denied" -> {
                                    traktDevicePollState.value = "Authorization ${poll.status}"
                                    break
                                }
                                "slow_down" -> delay(intervalMs)
                            }
                        }
                    }
                }
                .onFailure { showToast("Trakt start failed: ${it.message}") }
        }
    }

    fun syncTraktNow() = scope.launch {
        runCatching { rust.syncTraktNow() }.onSuccess {
            traktSyncReport.value = it
            refreshBootstrap(forceRefresh = false)
            showToast("Trakt synced (${it.pulledWatchedMovies} movies, ${it.pulledWatchedEpisodes} eps)")
        }.onFailure { showToast("Trakt sync failed: ${it.message}") }
    }

    fun disconnectTrakt() = scope.launch {
        traktPollJob?.cancel()
        runCatching { rust.disconnectTrakt() }.onSuccess {
            traktDeviceCode.value = null
            traktDevicePollState.value = null
            refreshTraktStatus()
            showToast("Trakt disconnected")
        }
    }

    suspend fun refreshCacheStats() {
        runCatching { rust.getCacheStats() }.onSuccess { torrentCacheStats.value = it }
    }

    fun clearTorrentCache() = scope.launch {
        runCatching { rust.clearTorrentCache() }.onSuccess {
            refreshCacheStats()
            showToast("Cleared P2P cache")
        }
    }

    fun getFreeSpaceLabel(path: String): String {
        return runCatching {
            val stat = StatFs(File(path).apply { mkdirs() }.absolutePath)
            val freeBytes = stat.availableBytes
            formatBytesLabel(freeBytes)
        }.getOrDefault("Unknown")
    }

    private fun formatBytesLabel(bytes: Long): String {
        val gib = bytes.toDouble() / (1024.0 * 1024.0 * 1024.0)
        return String.format(java.util.Locale.US, "%.1f GB free", gib)
    }

    fun checkTvUpdates() = scope.launch(Dispatchers.IO) {
        val result = runCatching {
            val req = Request.Builder()
                .url("https://api.github.com/repos/anshux1098/Nuvio-rs/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "NuvioTV/${BuildConfig.VERSION_NAME}")
                .build()
            updateHttp.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) error("HTTP ${resp.code}")
                val body = resp.body?.string().orEmpty()
                val root = rust.json.parseToJsonElement(body).jsonObject
                val tag = root["tag_name"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val latestClean = tag.trim().trimStart('v', 'V')
                val currentClean = BuildConfig.VERSION_NAME
                val releaseUrl = root["html_url"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val notes = root["body"]?.jsonPrimitive?.contentOrNull
                val assets = root["assets"]?.jsonArray.orEmpty()
                val apkAsset = assets.firstOrNull {
                    it.jsonObject["name"]?.jsonPrimitive?.contentOrNull?.endsWith(".apk", ignoreCase = true) == true
                }?.jsonObject
                TvUpdateInfo(
                    currentVersion = currentClean,
                    latestVersion = latestClean.ifBlank { currentClean },
                    updateAvailable = latestClean.isNotBlank() && compareSemver(latestClean, currentClean) > 0,
                    releaseUrl = releaseUrl,
                    apkDownloadUrl = apkAsset?.get("browser_download_url")?.jsonPrimitive?.contentOrNull,
                    apkAssetName = apkAsset?.get("name")?.jsonPrimitive?.contentOrNull,
                    notes = notes,
                )
            }
        }
        result.onSuccess { info ->
            updateInfo.value = info
            showToast(
                if (info.updateAvailable) "Update v${info.latestVersion} available!"
                else "Up to date (v${info.currentVersion})"
            )
        }.onFailure { err ->
            showToast("Update check failed: ${err.message}")
        }
    }

    private fun compareSemver(a: String, b: String): Int {
        val pa = a.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
        val pb = b.substringBefore('-').split('.').map { it.toIntOrNull() ?: 0 }
        for (i in 0 until maxOf(pa.size, pb.size)) {
            val va = pa.getOrElse(i) { 0 }
            val vb = pb.getOrElse(i) { 0 }
            if (va != vb) return va.compareTo(vb)
        }
        return 0
    }
}
