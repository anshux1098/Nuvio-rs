package com.nuvio.tv.player

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.Uri
import android.os.Handler
import android.os.SystemClock
import android.view.SurfaceView
import androidx.media3.common.text.CueGroup
import androidx.media3.ui.SubtitleView
import androidx.annotation.OptIn
import androidx.core.content.ContextCompat
import androidx.media3.common.*
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.Renderer
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.mediacodec.MediaCodecInfo
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.exoplayer.video.MediaCodecVideoRenderer
import androidx.media3.exoplayer.video.VideoRendererEventListener
import androidx.media3.session.MediaSession
import com.nuvio.tv.model.*
import com.nuvio.tv.state.NuvioAppState
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import java.util.concurrent.TimeUnit

@OptIn(UnstableApi::class)
class NuvioExoPlayerEngine(
    private val context: Context,
    private val activity: Activity?,
    private val app: NuvioAppState,
    initialTarget: PlayerLaunchTarget,
) {
    val snapshot = MutableStateFlow(PlayerUiSnapshot())
    var currentTarget: PlayerLaunchTarget = initialTarget
        private set

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val delayAudioProcessor = DelayAudioProcessor()
    private val nightModeController = NightModeAudioController()
    private val audioManager = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager

    private var player: ExoPlayer? = null
    private var mediaSession: MediaSession? = null
    private var boundSurface: SurfaceView? = null
    private var boundSubtitleView: SubtitleView? = null
    private var fallbackCursor: Int = 0
    private var appliedInitialResume = false
    private var lastAppliedSkipStart: Double? = null
    private var lastSavedProgressMs: Long = -1L
    private var traktStarted = false
    private var traktPaused = false
    private var appliedAfrForCurrentItem = false
    private var sleepDeadlineElapsedMs: Long = 0L
    private var isMuted: Boolean = false
    private var preMuteVolume: Float = 1.0f
    private var preSmartRewindTrackParams: TrackSelectionParameters? = null
    private var preAddonSubTrackParams: TrackSelectionParameters? = null
    private var primaryAddonCues: List<DualSubCue> = emptyList()
    private var secondaryCues: List<DualSubCue> = emptyList()
    private var tickerJob: Job? = null
    private var progressJob: Job? = null
    private var statsJob: Job? = null
    private var smartRewindSubJob: Job? = null
    private var primaryAddonSubJob: Job? = null

    private var audioFocusRequest: AudioFocusRequest? = null
    private val noisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                setPaused(true)
            }
        }
    }

    init {
        ContextCompat.registerReceiver(
            context,
            noisyReceiver,
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        buildPlayer(initialTarget)
        loadSidecarMetadata(initialTarget)
        startLoops()
    }

    fun attachSurfaceView(surfaceView: SurfaceView) {
        if (boundSurface === surfaceView) return
        boundSurface = surfaceView
        player?.setVideoSurfaceView(surfaceView)
    }

    fun attachSubtitleView(subtitleView: SubtitleView) {
        boundSubtitleView = subtitleView
    }

    private fun buildPlayer(target: PlayerLaunchTarget) {
        releasePlayerOnly()

        val s = app.settings.value
        val tv = app.tvPrefs.value
        val bufferSpec = BufferProfileManager.resolveSpec(context, tv.bufferProfileId, target.isOfflineOrLoopback)
        val loadControl = BufferProfileManager.buildLoadControl(bufferSpec)
        val httpFactory = RedirectPreservingHttpDataSource.createFactory(target.url, target.headers)
        val dataSourceFactory = DefaultDataSource.Factory(context, httpFactory)

        val renderersFactory = object : DefaultRenderersFactory(context) {
            override fun buildAudioSink(
                ctx: Context,
                enableFloatOutput: Boolean,
                enableAudioTrackPlaybackParams: Boolean,
            ): AudioSink {
                return DefaultAudioSink.Builder(ctx)
                    .setAudioProcessors(arrayOf(delayAudioProcessor))
                    .setEnableFloatOutput(enableFloatOutput)
                    .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
                    .build()
            }

            override fun buildVideoRenderers(
                ctx: Context,
                extensionRendererMode: Int,
                mediaCodecSelector: MediaCodecSelector,
                enableDecoderFallback: Boolean,
                eventHandler: Handler,
                eventListener: VideoRendererEventListener,
                allowedVideoJoiningTimeMs: Long,
                out: ArrayList<Renderer>,
            ) {
                val startIdx = out.size
                super.buildVideoRenderers(
                    ctx,
                    extensionRendererMode,
                    mediaCodecSelector,
                    enableDecoderFallback,
                    eventHandler,
                    eventListener,
                    allowedVideoJoiningTimeMs,
                    out,
                )
                val dvSelector = mediaCodecSelector as? DolbyVisionSafeCodecSelector ?: return
                if (startIdx < out.size && out[startIdx] is MediaCodecVideoRenderer) {
                    out[startIdx] = object : MediaCodecVideoRenderer(
                        ctx,
                        mediaCodecSelector,
                        allowedVideoJoiningTimeMs,
                        enableDecoderFallback,
                        eventHandler,
                        eventListener,
                        MAX_DROPPED_VIDEO_FRAME_COUNT_TO_NOTIFY,
                    ) {
                        override fun getDecoderInfos(
                            selector: MediaCodecSelector,
                            format: Format,
                            requiresSecureDecoder: Boolean,
                        ): List<MediaCodecInfo> {
                            return dvSelector.getDecoderInfosForFormat(
                                mimeType = format.sampleMimeType,
                                codecs = format.codecs,
                                requiresSecureDecoder = requiresSecureDecoder,
                                requiresTunnelingDecoder = tv.tunnelingEnabled,
                            )
                        }
                    }
                }
            }
        }
            .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON)
            .setMediaCodecSelector(DolbyVisionSafeCodecSelector(s.mapDv7ToHevc))

        val trackSelector = DefaultTrackSelector(context).apply {
            setParameters(
                buildUponParameters()
                    .setTunnelingEnabled(tv.tunnelingEnabled)
                    .apply {
                        val audioPref = target.preferredAudioLang?.takeIf { it.isNotBlank() }
                            ?: s.preferredAudioLang?.takeIf { it.isNotBlank() }
                        val subPref = target.preferredSubLang?.takeIf { it.isNotBlank() }
                            ?: s.preferredSubtitleLang?.takeIf { it.isNotBlank() }
                        audioPref?.let { setPreferredAudioLanguage(it) }
                        subPref?.let { setPreferredTextLanguage(it) }
                    }
            )
        }

        val exo = ExoPlayer.Builder(context, renderersFactory)
            .setTrackSelector(trackSelector)
            .setMediaSourceFactory(DefaultMediaSourceFactory(dataSourceFactory))
            .setLoadControl(loadControl)
            .setSeekBackIncrementMs(10_000L)
            .setSeekForwardIncrementMs(10_000L)
            .build()

        // Media3 1.9.0 only exposes OFF and ONLY_IF_SEAMLESS on C; DisplayFrameRateHelper handles
        // non-seamless 24/60/120Hz Window mode switching cleanly when AutoFrameRateMode.ALWAYS is chosen.
        val afrStrategy = when (tv.autoFrameRateModeId) {
            AutoFrameRateMode.OFF.id -> C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_OFF
            else -> C.VIDEO_CHANGE_FRAME_RATE_STRATEGY_ONLY_IF_SEAMLESS
        }
        exo.setVideoChangeFrameRateStrategy(afrStrategy)
        appliedAfrForCurrentItem = false

        exo.addListener(playerListener)
        boundSurface?.let { exo.setVideoSurfaceView(it) }
        mediaSession = MediaSession.Builder(context, exo).build()
        player = exo

        val mediaItem = buildMediaItem(target)
        appliedInitialResume = false
        abandonAudioFocus()
        requestAudioFocus()
        exo.setMediaItem(mediaItem)
        exo.prepare()
        exo.playWhenReady = true

        snapshot.value = snapshot.value.copy(
            aspectMode = s.defaultAspectMode,
            isBuffering = true,
            error = null,
            stats = snapshot.value.stats.copy(bufferProfile = tv.bufferProfileId),
        )
    }

    private fun buildMediaItem(target: PlayerLaunchTarget): MediaItem {
        return MediaItem.Builder()
            .setUri(target.url)
            .setMediaMetadata(
                MediaMetadata.Builder()
                    .setTitle(target.title)
                    .setSubtitle(target.subtitle)
                    .build()
            )
            .build()
    }

    private val playerListener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) {
            val exo = player ?: return
            when (playbackState) {
                Player.STATE_BUFFERING -> {
                    snapshot.value = snapshot.value.copy(isBuffering = true)
                }
                Player.STATE_READY -> {
                    if (!appliedInitialResume && currentTarget.resumePositionMs > 2_000L) {
                        appliedInitialResume = true
                        exo.seekTo(currentTarget.resumePositionMs)
                    } else {
                        appliedInitialResume = true
                    }
                    val vFmt = exo.videoFormat
                    if (vFmt != null && vFmt.frameRate > 1f) {
                        DisplayFrameRateHelper.applyRefreshRateForVideo(
                            activity,
                            vFmt.frameRate,
                            app.tvPrefs.value.autoFrameRateModeId,
                            isStart = !appliedAfrForCurrentItem,
                        )
                        appliedAfrForCurrentItem = true
                    }
                    extractTracksAndStats()
                    snapshot.value = snapshot.value.copy(isBuffering = false, error = null)
                }
                Player.STATE_ENDED -> {
                    snapshot.value = snapshot.value.copy(isPlaying = false, isBuffering = false)
                    persistWatchProgress(isEnded = true)
                    if (traktStarted) {
                        traktStarted = false
                        traktPaused = false
                        sendTraktScrobble("stop")
                    }
                }
            }
        }

        override fun onVideoSizeChanged(videoSize: VideoSize) {
            if (videoSize.width > 0 && videoSize.height > 0) {
                val ratio = (videoSize.width.toFloat() * videoSize.pixelWidthHeightRatio) / videoSize.height.toFloat()
                if (ratio > 0f && ratio.isFinite()) {
                    snapshot.value = snapshot.value.copy(videoAspectRatio = ratio)
                }
            }
        }

        override fun onIsPlayingChanged(isPlaying: Boolean) {
            snapshot.value = snapshot.value.copy(isPlaying = isPlaying)
            if (!isPlaying && appliedInitialResume) {
                persistWatchProgress(isEnded = false)
                if (traktStarted && !traktPaused) {
                    traktPaused = true
                    sendTraktScrobble("pause")
                }
            } else if (isPlaying && (!traktStarted || traktPaused)) {
                traktStarted = true
                traktPaused = false
                sendTraktScrobble("start")
            }
        }

        override fun onTracksChanged(tracks: Tracks) {
            extractTracksAndStats()
        }

        override fun onCues(cueGroup: CueGroup) {
            if (snapshot.value.activeAddonSubUrl != null) return
            boundSubtitleView?.setCues(cueGroup.cues)
        }

        override fun onAudioSessionIdChanged(audioSessionId: Int) {
            val cur = snapshot.value
            nightModeController.update(audioSessionId, cur.nightMode, cur.dialogueBoost)
        }

        override fun onPlayerError(error: PlaybackException) {
            val curTarget = currentTarget
            curTarget.linkCacheKey?.let { key ->
                scope.launch { app.rust.invalidateStreamLinkCache(key) }
            }
            if (fallbackCursor < curTarget.fallbackStreams.size) {
                val nextStream = curTarget.fallbackStreams[fallbackCursor++]
                val direct = nextStream.url?.trim()?.takeIf { it.isNotEmpty() }
                if (direct != null) {
                    val reason = formatFallbackReason(error.errorCodeName, nextStream)
                    app.showToast(reason)
                    val oldP2p = curTarget.p2pSessionId
                    val oldLocal = curTarget.localSessionId
                    if (oldP2p != null || oldLocal != null) {
                        scope.launch {
                            oldP2p?.let { app.rust.stopSession(it) }
                            oldLocal?.let { app.rust.unregisterLocalMedia(it) }
                        }
                    }
                    val nextTarget = curTarget.copy(
                        url = direct,
                        headers = nextStream.effectiveHeaders(),
                        linkCacheKey = null,
                        p2pSessionId = null,
                        localSessionId = null,
                        resumePositionMs = (player?.currentPosition ?: curTarget.resumePositionMs),
                    )
                    currentTarget = nextTarget
                    snapshot.value = snapshot.value.copy(fallbackReason = reason)
                    buildPlayer(nextTarget)
                    return
                }
            }
            snapshot.value = snapshot.value.copy(
                isBuffering = false,
                isPlaying = false,
                error = "${error.errorCodeName}: ${error.localizedMessage ?: "Playback failed"}",
            )
        }
    }

    private fun extractTracksAndStats() {
        val exo = player ?: return
        val audioList = mutableListOf<TvTrackInfo>()
        val subList = mutableListOf<TvTrackInfo>()

        exo.currentTracks.groups.forEachIndexed { gIdx, group ->
            if (group.type == C.TRACK_TYPE_AUDIO) {
                for (tIdx in 0 until group.length) {
                    val fmt = group.getTrackFormat(tIdx)
                    val label = listOfNotNull(
                        fmt.label,
                        fmt.language?.uppercase(),
                        fmt.channelCount.takeIf { it > 0 }?.let { "${it}ch" },
                        fmt.sampleMimeType?.substringAfter('/'),
                    ).joinToString(" • ").ifBlank { "Audio #${audioList.size + 1}" }
                    audioList += TvTrackInfo(
                        groupIndex = gIdx,
                        trackIndex = tIdx,
                        id = fmt.id ?: "a_$gIdx:$tIdx",
                        label = label,
                        language = fmt.language,
                        selected = group.isTrackSelected(tIdx),
                    )
                }
            } else if (group.type == C.TRACK_TYPE_TEXT) {
                for (tIdx in 0 until group.length) {
                    val fmt = group.getTrackFormat(tIdx)
                    val forced = (fmt.selectionFlags and C.SELECTION_FLAG_FORCED) != 0
                    val label = listOfNotNull(
                        fmt.label,
                        fmt.language?.uppercase(),
                        if (forced) "Forced" else null,
                    ).joinToString(" • ").ifBlank { "Subtitle #${subList.size + 1}" }
                    subList += TvTrackInfo(
                        groupIndex = gIdx,
                        trackIndex = tIdx,
                        id = fmt.id ?: "t_$gIdx:$tIdx",
                        label = label,
                        language = fmt.language,
                        selected = group.isTrackSelected(tIdx),
                        isForced = forced,
                    )
                }
            }
        }

        val vFmt = exo.videoFormat
        val aFmt = exo.audioFormat
        val dropped = exo.videoDecoderCounters?.droppedBufferCount ?: 0
        snapshot.value = snapshot.value.copy(
            audioTracks = audioList,
            subtitleTracks = subList,
            stats = TvPlaybackStats(
                videoCodec = vFmt?.sampleMimeType.orEmpty(),
                width = vFmt?.width?.coerceAtLeast(0) ?: 0,
                height = vFmt?.height?.coerceAtLeast(0) ?: 0,
                fps = vFmt?.frameRate?.takeIf { it > 0 } ?: 0f,
                videoBitrateKbps = (vFmt?.bitrate?.takeIf { it > 0 } ?: 0) / 1000,
                audioCodec = aFmt?.sampleMimeType.orEmpty(),
                audioChannels = aFmt?.channelCount?.coerceAtLeast(0) ?: 0,
                droppedFrames = dropped,
                decoderName = vFmt?.codecs.orEmpty(),
                bufferProfile = app.tvPrefs.value.bufferProfileId,
            ),
        )
    }

    private fun loadSidecarMetadata(target: PlayerLaunchTarget) {
        scope.launch {
            runCatching {
                app.rust.fetchSkipSegments(
                    imdbId = target.imdbId,
                    contentId = target.contentId,
                    videoId = target.videoId,
                    season = target.seasonNumber,
                    episode = target.episodeNumber,
                    isMovie = target.contentType == "movie",
                )
            }.onSuccess { segs ->
                snapshot.value = snapshot.value.copy(skipSegments = segs)
            }

            runCatching {
                app.rust.fetchSubtitles(target.contentType, target.videoId)
            }.onSuccess { subs ->
                snapshot.value = snapshot.value.copy(addonSubtitles = subs)
            }

            runCatching {
                app.rust.getContentTrackPref(target.contentId)
            }.onSuccess { pref ->
                if (pref != null) {
                    val exo = player ?: return@onSuccess
                    val builder = exo.trackSelectionParameters.buildUpon()
                    pref.audioLang?.let { builder.setPreferredAudioLanguage(it) }
                    if (pref.subDisabled) {
                        builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
                    } else {
                        builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                        pref.subLang?.let { builder.setPreferredTextLanguage(it) }
                    }
                    exo.trackSelectionParameters = builder.build()
                }
            }
        }
    }

    private fun startLoops() {
        tickerJob = scope.launch {
            while (isActive) {
                delay(500L)
                val exo = player ?: continue
                val pos = exo.currentPosition.coerceAtLeast(0L)
                val dur = exo.duration.takeIf { it > 0 } ?: 0L
                val buf = exo.bufferedPosition.coerceAtLeast(pos)
                val posSec = pos / 1000.0
                val cur = snapshot.value

                // Skip segment detection + auto-skip (respect skipIntroEnabled)
                val skipEnabled = app.settings.value.skipIntroEnabled
                val activeSkip = if (skipEnabled) {
                    cur.skipSegments.firstOrNull { posSec >= it.startSec && posSec < it.endSec }
                } else null
                if (skipEnabled && activeSkip != null) {
                    val autoTypes = app.settings.value.autoSkipTypes
                    if (activeSkip.kind in autoTypes && lastAppliedSkipStart != activeSkip.startSec) {
                        lastAppliedSkipStart = activeSkip.startSec
                        exo.seekTo((activeSkip.endSec * 1000.0).toLong())
                    }
                }

                // Live primary addon + dual secondary subtitle text lookup
                val delayedPosMs = pos - (cur.subtitleDelaySec * 1000.0).toLong()
                val primaryAddonText = SecondarySubtitleHelper.findActiveText(primaryAddonCues, delayedPosMs)
                val secText = SecondarySubtitleHelper.findActiveText(secondaryCues, delayedPosMs)

                // Sleep timer countdown using wall-clock time
                var sleepRem = cur.sleepTimerRemainingSec
                if (sleepDeadlineElapsedMs > 0L) {
                    val remainingMs = sleepDeadlineElapsedMs - SystemClock.elapsedRealtime()
                    if (remainingMs <= 0L) {
                        sleepDeadlineElapsedMs = 0L
                        sleepRem = 0
                        exo.pause()
                    } else {
                        sleepRem = ((remainingMs + 999L) / 1000L).toInt()
                    }
                }

                snapshot.value = cur.copy(
                    positionMs = pos,
                    durationMs = dur,
                    bufferedMs = buf,
                    activeSkipSegment = activeSkip,
                    primaryAddonSubText = primaryAddonText,
                    secondarySubText = secText,
                    sleepTimerRemainingSec = sleepRem,
                )
            }
        }

        progressJob = scope.launch {
            while (isActive) {
                delay(10_000L)
                if (snapshot.value.isPlaying) {
                    persistWatchProgress(isEnded = false)
                }
            }
        }

        if (currentTarget.p2pSessionId != null) {
            statsJob = scope.launch {
                while (isActive) {
                    val sid = currentTarget.p2pSessionId ?: break
                    runCatching { app.rust.getSessionStats(sid) }
                        .onSuccess { st -> snapshot.value = snapshot.value.copy(torrentStats = st) }
                    delay(3_000L)
                }
            }
        }
    }

    fun togglePlayPause() {
        val exo = player ?: return
        if (exo.isPlaying) exo.pause() else exo.play()
        broadcastWatchPartySync()
    }

    fun setPaused(paused: Boolean) {
        val exo = player ?: return
        if (paused) exo.pause() else exo.play()
        broadcastWatchPartySync()
    }

    fun seekTo(ms: Long, triggerSmartRewind: Boolean = false) {
        val exo = player ?: return
        if (triggerSmartRewind) {
            triggerSmartRewindSubtitles()
        }
        val clamped = ms.coerceIn(0L, exo.duration.takeIf { it > 0 } ?: Long.MAX_VALUE)
        exo.seekTo(clamped)
        snapshot.value = snapshot.value.copy(positionMs = clamped)
        broadcastWatchPartySync()
    }

    fun seekRelative(deltaMs: Long) {
        val exo = player ?: return
        seekTo(exo.currentPosition + deltaMs, triggerSmartRewind = deltaMs < 0L)
    }

    private fun applyTemporarySubtitle(track: TvTrackInfo?) {
        val exo = player ?: return
        val builder = exo.trackSelectionParameters.buildUpon()
        if (track == null) {
            builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        } else {
            builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
            val group = exo.currentTracks.groups.getOrNull(track.groupIndex)
            if (group != null) {
                builder.setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, track.trackIndex))
            }
        }
        exo.trackSelectionParameters = builder.build()
    }

    private fun cancelSmartRewindSubtitles(restorePrevious: Boolean = false) {
        smartRewindSubJob?.cancel()
        smartRewindSubJob = null
        val prevParams = preSmartRewindTrackParams
        preSmartRewindTrackParams = null
        if (restorePrevious && prevParams != null) {
            player?.trackSelectionParameters = prevParams
        }
        if (snapshot.value.smartRewindSubActive) {
            snapshot.value = snapshot.value.copy(smartRewindSubActive = false)
        }
    }

    private fun triggerSmartRewindSubtitles() {
        if (!app.settings.value.smartRewindSubtitles) return
        val cur = snapshot.value
        if (cur.smartRewindSubActive) {
            // Extend the 15s window on repeated rewinds
            smartRewindSubJob?.cancel()
            smartRewindSubJob = scope.launch {
                delay(15_000L)
                if (snapshot.value.smartRewindSubActive) {
                    cancelSmartRewindSubtitles(restorePrevious = true)
                }
            }
            return
        }
        val alreadyOn = cur.subtitleTracks.any { it.selected } || cur.activeAddonSubUrl != null
        if (alreadyOn || cur.subtitleTracks.isEmpty()) return
        val prefLang = app.settings.value.preferredSubtitleLang?.lowercase()
        val chosen = cur.subtitleTracks.firstOrNull {
            !prefLang.isNullOrBlank() && (it.language?.lowercase()?.contains(prefLang) == true || it.label.lowercase().contains(prefLang))
        } ?: cur.subtitleTracks.first()

        preSmartRewindTrackParams = player?.trackSelectionParameters
        applyTemporarySubtitle(chosen)
        snapshot.value = snapshot.value.copy(smartRewindSubActive = true)
        smartRewindSubJob?.cancel()
        smartRewindSubJob = scope.launch {
            delay(15_000L)
            if (snapshot.value.smartRewindSubActive) {
                cancelSmartRewindSubtitles(restorePrevious = true)
            }
        }
    }

    fun skipActiveSegment() {
        val seg = snapshot.value.activeSkipSegment ?: return
        seekTo((seg.endSec * 1000.0).toLong())
    }

    fun setSpeed(speed: Float) {
        val clamped = speed.coerceIn(0.25f, 4.0f)
        player?.setPlaybackSpeed(clamped)
        snapshot.value = snapshot.value.copy(speed = clamped)
        broadcastWatchPartySync()
    }

    fun setMuted(muted: Boolean) {
        if (isMuted == muted) return
        val exo = player
        if (muted) {
            if (exo != null) {
                preMuteVolume = exo.volume.coerceIn(0f, 1f)
            }
            isMuted = true
            exo?.volume = 0f
        } else {
            isMuted = false
            exo?.volume = preMuteVolume.coerceIn(0f, 1f)
        }
    }

    fun setAspectMode(mode: String) {
        snapshot.value = snapshot.value.copy(aspectMode = mode)
    }

    fun selectAudioTrack(track: TvTrackInfo) {
        val exo = player ?: return
        val group = exo.currentTracks.groups.getOrNull(track.groupIndex) ?: return
        exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon()
            .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, track.trackIndex))
            .build()
        scope.launch {
            val cur = snapshot.value
            val hasSub = cur.subtitleTracks.any { it.selected } || cur.activeAddonSubUrl != null
            app.rust.setContentTrackPref(
                contentId = currentTarget.contentId,
                audioLang = track.language,
                subLang = cur.subtitleTracks.firstOrNull { it.selected }?.language,
                subDisabled = !hasSub,
            )
        }
    }

    fun selectInternalSubtitle(track: TvTrackInfo?) {
        val exo = player ?: return
        cancelSmartRewindSubtitles()
        primaryAddonSubJob?.cancel()
        primaryAddonSubJob = null
        primaryAddonCues = emptyList()
        preAddonSubTrackParams = null

        val builder = exo.trackSelectionParameters.buildUpon()
        if (track == null) {
            builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        } else {
            builder.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
            val group = exo.currentTracks.groups.getOrNull(track.groupIndex)
            if (group != null) {
                builder.setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, track.trackIndex))
            }
        }
        exo.trackSelectionParameters = builder.build()
        if (snapshot.value.activeAddonSubUrl != null || snapshot.value.primaryAddonSubText != null) {
            snapshot.value = snapshot.value.copy(
                activeAddonSubUrl = null,
                primaryAddonSubText = null,
            )
        }
        scope.launch {
            app.rust.setContentTrackPref(
                contentId = currentTarget.contentId,
                audioLang = snapshot.value.audioTracks.firstOrNull { it.selected }?.language,
                subLang = track?.language,
                subDisabled = track == null,
            )
        }
    }

    fun selectAddonSubtitle(url: String) {
        val exo = player ?: return
        cancelSmartRewindSubtitles()
        primaryAddonSubJob?.cancel()
        if (preAddonSubTrackParams == null) {
            preAddonSubTrackParams = exo.trackSelectionParameters
        }
        exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon()
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
            .build()
        boundSubtitleView?.setCues(emptyList())
        primaryAddonCues = emptyList()
        snapshot.value = snapshot.value.copy(
            activeAddonSubUrl = url,
            primaryAddonSubText = null,
        )
        primaryAddonSubJob = scope.launch {
            val cues = SecondarySubtitleHelper.fetchAndParse(url, app.settings.value.subtitleStyle.stripSdh)
            if (!isActive || snapshot.value.activeAddonSubUrl != url) return@launch
            if (cues.isEmpty()) {
                val prev = preAddonSubTrackParams
                preAddonSubTrackParams = null
                player?.let { activeExo ->
                    val restore = activeExo.trackSelectionParameters.buildUpon()
                    val wasDisabled = prev?.disabledTrackTypes?.contains(C.TRACK_TYPE_TEXT) ?: true
                    restore.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, wasDisabled)
                    restore.clearOverridesOfType(C.TRACK_TYPE_TEXT)
                    prev?.overrides?.entries
                        ?.firstOrNull { it.key.type == C.TRACK_TYPE_TEXT }
                        ?.let { restore.setOverrideForType(it.value) }
                    activeExo.trackSelectionParameters = restore.build()
                }
                snapshot.value = snapshot.value.copy(
                    activeAddonSubUrl = null,
                    primaryAddonSubText = null,
                )
                app.showToast("Could not load addon subtitle cues")
                return@launch
            }
            primaryAddonCues = cues
            val delayedPosMs = (player?.currentPosition ?: 0L) - (snapshot.value.subtitleDelaySec * 1000.0).toLong()
            snapshot.value = snapshot.value.copy(
                primaryAddonSubText = SecondarySubtitleHelper.findActiveText(cues, delayedPosMs),
            )
        }
    }

    fun selectSecondarySubtitle(url: String?) {
        snapshot.value = snapshot.value.copy(activeSecondarySubUrl = url, secondarySubText = null)
        if (url.isNullOrBlank()) {
            secondaryCues = emptyList()
            return
        }
        scope.launch {
            secondaryCues = SecondarySubtitleHelper.fetchAndParse(url, app.settings.value.subtitleStyle.stripSdh)
        }
    }

    fun adjustAudioDelayMs(deltaMs: Long) {
        val next = (delayAudioProcessor.getDelayMs() + deltaMs).coerceIn(-2_000L, 2_000L)
        delayAudioProcessor.setDelayMs(next)
        snapshot.value = snapshot.value.copy(audioDelayMs = next)
    }

    fun adjustSubtitleDelaySec(deltaSec: Double) {
        val next = (snapshot.value.subtitleDelaySec + deltaSec).coerceIn(-30.0, 30.0)
        snapshot.value = snapshot.value.copy(subtitleDelaySec = next)
    }

    fun toggleNightMode() {
        val cur = snapshot.value
        val next = !cur.nightMode
        snapshot.value = cur.copy(nightMode = next)
        player?.audioSessionId?.let { sid ->
            nightModeController.update(sid, next, cur.dialogueBoost)
        }
    }

    fun toggleDialogueBoost() {
        val cur = snapshot.value
        val next = !cur.dialogueBoost
        snapshot.value = cur.copy(dialogueBoost = next)
        player?.audioSessionId?.let { sid ->
            nightModeController.update(sid, cur.nightMode, next)
        }
    }

    fun setSleepTimerMinutes(minutes: Int) {
        val clampedMin = minutes.coerceAtLeast(0)
        sleepDeadlineElapsedMs = if (clampedMin > 0) {
            SystemClock.elapsedRealtime() + clampedMin * 60_000L
        } else 0L
        snapshot.value = snapshot.value.copy(sleepTimerRemainingSec = clampedMin * 60)
    }

    fun applyRemoteWatchPartySync(state: WatchPartySyncPayload) {
        val exo = player ?: return
        val targetMs = (state.positionSec * 1000.0).toLong().coerceAtLeast(0L)
        if (kotlin.math.abs(exo.currentPosition - targetMs) > 1_800L) {
            exo.seekTo(targetMs)
        }
        exo.setPlaybackSpeed(state.speed.toFloat().coerceIn(0.25f, 4.0f))
        if (state.playing && !exo.isPlaying) exo.play()
        if (!state.playing && exo.isPlaying) exo.pause()
    }

    private fun broadcastWatchPartySync() {
        if (!app.watchPartyStatus.value.connected) return
        val exo = player ?: return
        scope.launch {
            app.rust.syncWatchParty(
                WatchPartySyncPayload(
                    playing = exo.isPlaying,
                    positionSec = exo.currentPosition / 1000.0,
                    speed = exo.playbackParameters.speed.toDouble(),
                    videoId = currentTarget.videoId,
                    title = currentTarget.title,
                    sentAtMs = System.currentTimeMillis(),
                )
            )
        }
    }

    fun playNextEpisode() {
        val nextEp = currentTarget.episodesQueue.firstOrNull() ?: return
        playEpisodeFromQueue(nextEp)
    }

    fun playEpisodeFromQueue(targetEp: NextEpisodeTargetInfo) {
        val idx = currentTarget.episodesQueue.indexOfFirst { it.videoId == targetEp.videoId }
        val remainingQueue = if (idx >= 0) currentTarget.episodesQueue.drop(idx + 1) else currentTarget.episodesQueue
        scope.launch {
            app.showToast("Loading ${targetEp.title}...")
            val groups = runCatching {
                app.rust.fetchStreamsProgressive(java.util.UUID.randomUUID().toString(), currentTarget.contentType, targetEp.videoId)
            }.getOrDefault(emptyList())
            val flat = groups.flatMap { it.streams }
            val picked = flat.firstOrNull {
                currentTarget.preferredBingeGroup != null && it.behaviorHints?.bingeGroup == currentTarget.preferredBingeGroup
            } ?: flat.firstOrNull()
            if (picked == null) {
                app.showToast("No stream found for ${targetEp.title}")
                return@launch
            }
            val nextTarget = app.resolveStreamToLaunchTarget(
                stream = picked,
                fallbacks = flat.filter { it !== picked },
                title = currentTarget.title,
                subtitle = "S${targetEp.seasonNumber ?: 1}E${targetEp.episodeNumber ?: 1} • ${targetEp.title}",
                contentId = currentTarget.contentId,
                contentType = currentTarget.contentType,
                videoId = targetEp.videoId,
                imdbId = currentTarget.imdbId,
                poster = currentTarget.poster,
                backdrop = targetEp.backdrop ?: currentTarget.backdrop,
                logo = currentTarget.logo,
                cast = currentTarget.cast,
                plot = currentTarget.plot,
                seasonNumber = targetEp.seasonNumber,
                episodeNumber = targetEp.episodeNumber,
                episodeTitle = targetEp.title,
                resumePositionMs = 0L,
                episodesQueue = remainingQueue,
            ) ?: return@launch

            currentTarget.p2pSessionId?.let { app.rust.stopSession(it) }
            currentTarget.localSessionId?.let { app.rust.unregisterLocalMedia(it) }
            cancelSmartRewindSubtitles(restorePrevious = false)
            primaryAddonSubJob?.cancel()
            primaryAddonSubJob = null
            primaryAddonCues = emptyList()
            preAddonSubTrackParams = null
            secondaryCues = emptyList()
            lastAppliedSkipStart = null
            lastSavedProgressMs = -1L
            currentTarget = nextTarget
            fallbackCursor = 0
            traktStarted = false
            traktPaused = false
            snapshot.value = snapshot.value.copy(
                activeAddonSubUrl = null,
                primaryAddonSubText = null,
                activeSecondarySubUrl = null,
                secondarySubText = null,
                addonSubtitles = emptyList(),
                skipSegments = emptyList(),
                activeSkipSegment = null,
                videoAspectRatio = 0f,
            )
            buildPlayer(nextTarget)
            loadSidecarMetadata(nextTarget)
        }
    }

    val hasNextSource: Boolean
        get() = fallbackCursor < currentTarget.fallbackStreams.size

    private fun formatFallbackReason(errorCode: String?, nextStream: StreamItem): String {
        val nextRes = nextStream.score?.resolution.orEmpty()
        val nextKind = when {
            nextStream.score?.isCached == true -> "Cached"
            nextStream.url?.startsWith("http", ignoreCase = true) == true -> "Direct"
            else -> "P2P"
        }
        val cause = when {
            errorCode?.contains("TIMEOUT", ignoreCase = true) == true -> "timed out"
            errorCode?.contains("BAD_HTTP", ignoreCase = true) == true -> "source unavailable"
            errorCode?.contains("NETWORK", ignoreCase = true) == true -> "network error"
            else -> "primary stream failed"
        }
        val label = listOf(nextRes, nextKind).filter { it.isNotBlank() }.joinToString(" ").ifBlank { "next source" }
        return "Switched to $label ($cause)"
    }

    fun clearFallbackReason() {
        snapshot.value = snapshot.value.copy(fallbackReason = null)
    }

    fun toggleAudioOnlyMode() {
        val next = !snapshot.value.audioOnlyMode
        player?.let { exo ->
            exo.trackSelectionParameters = exo.trackSelectionParameters
                .buildUpon()
                .setTrackTypeDisabled(C.TRACK_TYPE_VIDEO, next)
                .build()
        }
        snapshot.value = snapshot.value.copy(audioOnlyMode = next)
        app.showToast(if (next) "Audio-Only Mode ON" else "Audio-Only Mode OFF")
    }

    fun tryNextSource(): Boolean {
        val curTarget = currentTarget
        while (fallbackCursor < curTarget.fallbackStreams.size) {
            val nextStream = curTarget.fallbackStreams[fallbackCursor++]
            val direct = nextStream.url?.trim()?.takeIf { it.isNotEmpty() }
            if (direct != null) {
                val reason = formatFallbackReason(snapshot.value.error, nextStream)
                app.showToast(reason)
                val oldP2p = curTarget.p2pSessionId
                val oldLocal = curTarget.localSessionId
                if (oldP2p != null || oldLocal != null) {
                    scope.launch {
                        oldP2p?.let { app.rust.stopSession(it) }
                        oldLocal?.let { app.rust.unregisterLocalMedia(it) }
                    }
                }
                val nextTarget = curTarget.copy(
                    url = direct,
                    headers = nextStream.effectiveHeaders(),
                    linkCacheKey = null,
                    p2pSessionId = null,
                    localSessionId = null,
                    resumePositionMs = (player?.currentPosition ?: curTarget.resumePositionMs),
                )
                currentTarget = nextTarget
                snapshot.value = snapshot.value.copy(error = null, isBuffering = true, fallbackReason = reason)
                buildPlayer(nextTarget)
                return true
            }
        }
        return false
    }

    fun switchSourceStream(stream: StreamItem) {
        val exo = player ?: return
        val pos = exo.currentPosition
        scope.launch {
            val nextTarget = app.resolveStreamToLaunchTarget(
                stream = stream,
                fallbacks = currentTarget.fallbackStreams,
                title = currentTarget.title,
                subtitle = currentTarget.subtitle,
                contentId = currentTarget.contentId,
                contentType = currentTarget.contentType,
                videoId = currentTarget.videoId,
                imdbId = currentTarget.imdbId,
                poster = currentTarget.poster,
                backdrop = currentTarget.backdrop,
                logo = currentTarget.logo,
                cast = currentTarget.cast,
                plot = currentTarget.plot,
                seasonNumber = currentTarget.seasonNumber,
                episodeNumber = currentTarget.episodeNumber,
                episodeTitle = currentTarget.episodeTitle,
                resumePositionMs = pos,
                episodesQueue = currentTarget.episodesQueue,
            ) ?: return@launch
            currentTarget.p2pSessionId?.let { app.rust.stopSession(it) }
            currentTarget.localSessionId?.let { app.rust.unregisterLocalMedia(it) }
            currentTarget = nextTarget
            buildPlayer(nextTarget)
        }
    }

    private fun persistWatchProgress(isEnded: Boolean) {
        val exo = player ?: return
        val pos = exo.currentPosition.coerceAtLeast(0L)
        val dur = exo.duration.takeIf { it > 0L } ?: return
        if (!isEnded && kotlin.math.abs(pos - lastSavedProgressMs) < 3_000L) return
        lastSavedProgressMs = pos
        scope.launch {
            app.rust.upsertWatchProgress(
                UpsertWatchProgress(
                    contentId = currentTarget.contentId,
                    contentType = currentTarget.contentType,
                    videoId = currentTarget.videoId,
                    title = currentTarget.title,
                    poster = currentTarget.poster,
                    backdrop = currentTarget.backdrop,
                    seasonNumber = currentTarget.seasonNumber,
                    episodeNumber = currentTarget.episodeNumber,
                    episodeTitle = currentTarget.episodeTitle,
                    positionMs = pos,
                    durationMs = dur,
                    isEnded = isEnded,
                    lastUpdatedEpochMs = System.currentTimeMillis(),
                )
            )
        }
    }

    private fun sendTraktScrobble(action: String) {
        val imdbId = currentTarget.imdbId?.takeIf { it.isNotBlank() } ?: return
        if (!app.traktConnected.value) return
        val exo = player ?: return
        val dur = exo.duration.takeIf { it > 0L } ?: return
        val pct = ((exo.currentPosition.toDouble() / dur.toDouble()) * 100.0).coerceIn(0.0, 100.0)
        scope.launch {
            runCatching {
                app.rust.scrobbleTrakt(
                    action = action,
                    mediaType = currentTarget.contentType,
                    imdbId = imdbId,
                    season = currentTarget.seasonNumber,
                    episode = currentTarget.episodeNumber,
                    progress = pct,
                )
            }
        }
    }

    private fun requestAudioFocus() {
        val req = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build()
            )
            .setOnAudioFocusChangeListener { change ->
                if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
                    player?.pause()
                }
            }
            .build()
        audioFocusRequest = req
        audioManager.requestAudioFocus(req)
    }

    private fun abandonAudioFocus() {
        audioFocusRequest?.let {
            runCatching { audioManager.abandonAudioFocusRequest(it) }
            audioFocusRequest = null
        }
    }

    private fun releasePlayerOnly() {
        runCatching { mediaSession?.release() }
        mediaSession = null
        runCatching {
            player?.removeListener(playerListener)
            player?.release()
        }
        player = null
        nightModeController.release()
    }

    fun release() {
        val exo = player
        val target = currentTarget
        val finalPos = exo?.currentPosition?.coerceAtLeast(0L) ?: 0L
        val finalDur = exo?.duration?.takeIf { it > 0L } ?: 0L
        val shouldStopTrakt = traktStarted && app.traktConnected.value && !target.imdbId.isNullOrBlank() && finalDur > 0L
        val finalPct = if (finalDur > 0L) ((finalPos.toDouble() / finalDur.toDouble()) * 100.0).coerceIn(0.0, 100.0) else 0.0
        traktStarted = false
        traktPaused = false

        // Persist final progress and send Trakt "stop" on app.scope because the engine scope is cancelled below.
        if (finalDur > 0L) {
            lastSavedProgressMs = finalPos
            app.scope.launch {
                runCatching {
                    app.rust.upsertWatchProgress(
                        UpsertWatchProgress(
                            contentId = target.contentId,
                            contentType = target.contentType,
                            videoId = target.videoId,
                            title = target.title,
                            poster = target.poster,
                            backdrop = target.backdrop,
                            seasonNumber = target.seasonNumber,
                            episodeNumber = target.episodeNumber,
                            episodeTitle = target.episodeTitle,
                            positionMs = finalPos,
                            durationMs = finalDur,
                            isEnded = false,
                            lastUpdatedEpochMs = System.currentTimeMillis(),
                        )
                    )
                }
            }
        }
        if (shouldStopTrakt) {
            val imdbId = target.imdbId!!
            app.scope.launch {
                runCatching {
                    app.rust.scrobbleTrakt(
                        action = "stop",
                        mediaType = target.contentType,
                        imdbId = imdbId,
                        season = target.seasonNumber,
                        episode = target.episodeNumber,
                        progress = finalPct,
                    )
                }
            }
        }

        tickerJob?.cancel()
        progressJob?.cancel()
        statsJob?.cancel()
        smartRewindSubJob?.cancel()
        primaryAddonSubJob?.cancel()
        scope.cancel()
        if (isMuted) {
            setMuted(false)
        }
        DisplayFrameRateHelper.restoreDefaultMode(activity)
        runCatching { context.unregisterReceiver(noisyReceiver) }
        abandonAudioFocus()
        releasePlayerOnly()
    }
}
