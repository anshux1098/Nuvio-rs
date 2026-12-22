package com.nuvio.tv.ui.screens

import android.app.Activity
import android.graphics.Color as AndroidColor
import android.graphics.Typeface
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.SurfaceView
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.activity.compose.BackHandler
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.*
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.SubtitleView
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import com.nuvio.tv.model.PlayerLaunchTarget
import com.nuvio.tv.player.NuvioExoPlayerEngine
import com.nuvio.tv.player.PlayerUiSnapshot
import com.nuvio.tv.player.TimelineSegmentHelper
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.formatDurationMs
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.Locale

private enum class PlayerDrawer(val title: String) {
    NONE(""),
    AUDIO("Audio Tracks"),
    SUBTITLES("Subtitles & Dual Sub"),
    SOURCES("Switch Source"),
    EPISODES("Up Next Episodes"),
    SYNC_AUDIO("Audio & Sub Sync / Night Mode"),
    SPEED_ASPECT("Speed, Aspect & Sleep"),
    STATS("Stats for Nerds"),
    INSIGHT("InSight · Cast & Info"),
    HANDOFF("LAN Playback Handoff"),
    WATCH_PARTY("Watch Party"),
}

@OptIn(UnstableApi::class)
@Composable
fun PlayerScreen(
    app: NuvioAppState,
    initialTarget: PlayerLaunchTarget,
) {
    val context = LocalContext.current
    val activity = context as? Activity
    val settings by app.settings.collectAsState()

    val engine = remember(initialTarget.videoId, initialTarget.url, initialTarget.launchNonce) {
        NuvioExoPlayerEngine(context, activity, app, initialTarget)
    }
    DisposableEffect(engine) {
        onDispose { engine.release() }
    }

    LaunchedEffect(engine) {
        app.remoteWatchPartySync.collect { (_, sync) ->
            engine.applyRemoteWatchPartySync(sync)
        }
    }

    val snap by engine.snapshot.collectAsState()
    var hudVisible by remember { mutableStateOf(true) }
    var activeDrawer by remember { mutableStateOf(PlayerDrawer.NONE) }
    var scrubPreviewMs by remember { mutableStateOf<Long?>(null) }
    var trickPlayRate by remember { mutableStateOf<Float?>(null) }
    var dpadRightStartedHidden by remember { mutableStateOf(false) }
    var preTrickPlaySpeed by remember { mutableFloatStateOf(1.0f) }
    var hudInteractionSeq by remember { mutableIntStateOf(0) }
    var selectedSleepTimerMin by remember { mutableIntStateOf(0) }
    val rootFocusRequester = remember { FocusRequester() }

    LaunchedEffect(snap.sleepTimerRemainingSec) {
        if (snap.sleepTimerRemainingSec == 0) {
            selectedSleepTimerMin = 0
        }
    }

    LaunchedEffect(snap.fallbackReason) {
        if (snap.fallbackReason != null) {
            delay(9_000L)
            engine.clearFallbackReason()
        }
    }

    // Reclaim focus on root container whenever HUD auto-hides so D-pad events stay captured
    LaunchedEffect(hudVisible, activeDrawer) {
        if (!hudVisible && activeDrawer == PlayerDrawer.NONE) {
            runCatching { rootFocusRequester.requestFocus() }
        }
    }

    // Auto-hide HUD after 5 seconds when no drawer is open and video is playing
    LaunchedEffect(hudVisible, activeDrawer, snap.isPlaying, hudInteractionSeq) {
        if (hudVisible && activeDrawer == PlayerDrawer.NONE && snap.isPlaying) {
            delay(5_000L)
            hudVisible = false
        }
    }

    // Debounced TV remote scrub commit
    LaunchedEffect(scrubPreviewMs) {
        val pending = scrubPreviewMs ?: return@LaunchedEffect
        delay(500L)
        engine.seekTo(pending, triggerSmartRewind = pending < snap.positionMs)
        scrubPreviewMs = null
    }

    BackHandler {
        when {
            activeDrawer != PlayerDrawer.NONE -> activeDrawer = PlayerDrawer.NONE
            hudVisible -> hudVisible = false
            else -> app.closePlayer()
        }
    }

    val displayedPosMs = scrubPreviewMs ?: snap.positionMs
    val progressFrac = if (snap.durationMs > 0L) {
        (displayedPosMs.toFloat() / snap.durationMs.toFloat()).coerceIn(0f, 1f)
    } else 0f
    val bufferedFrac = if (snap.durationMs > 0L) {
        (snap.bufferedMs.toFloat() / snap.durationMs.toFloat()).coerceIn(0f, 1f)
    } else 0f
    val normalizedSegments = remember(snap.skipSegments, snap.durationMs) {
        TimelineSegmentHelper.normalizeSegments(snap.skipSegments, snap.durationMs)
    }
    val activeTimelineSegment = remember(snap.skipSegments, displayedPosMs) {
        TimelineSegmentHelper.findSegmentAt(snap.skipSegments, displayedPosMs)
    }

    val showNextEpisodePrompt = remember(snap.positionMs, snap.durationMs, engine.currentTarget.episodesQueue.size) {
        engine.currentTarget.episodesQueue.isNotEmpty() &&
            snap.durationMs > 60_000L &&
            (snap.durationMs - snap.positionMs) in 1L..35_000L
    }

    val showSkipPill = settings.skipIntroEnabled && snap.activeSkipSegment != null
    val skipPillBottomPadding = if (hudVisible) 170.dp else 44.dp
    val upNextBottomPadding = if (showSkipPill) skipPillBottomPadding + 64.dp else if (hudVisible) 170.dp else 44.dp

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black)
            .focusRequester(rootFocusRequester)
            .focusable()
            .onPreviewKeyEvent { keyEvent ->
                val native = keyEvent.nativeKeyEvent
                if (native.action == KeyEvent.ACTION_UP &&
                    (native.keyCode == KeyEvent.KEYCODE_DPAD_RIGHT || native.keyCode == KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)
                ) {
                    dpadRightStartedHidden = false
                    if (trickPlayRate != null) {
                        trickPlayRate = null
                        engine.setSpeed(preTrickPlaySpeed)
                        engine.setMuted(false)
                        return@onPreviewKeyEvent true
                    }
                    return@onPreviewKeyEvent false
                }
                if (native.action != KeyEvent.ACTION_DOWN) return@onPreviewKeyEvent false
                hudInteractionSeq++
                when (native.keyCode) {
                    KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
                    KeyEvent.KEYCODE_SPACE -> {
                        engine.togglePlayPause()
                        hudVisible = true
                        true
                    }
                    KeyEvent.KEYCODE_DPAD_LEFT,
                    KeyEvent.KEYCODE_MEDIA_REWIND -> {
                        if (!hudVisible && activeDrawer == PlayerDrawer.NONE) {
                            hudVisible = true
                            val base = scrubPreviewMs ?: snap.positionMs
                            scrubPreviewMs = (base - 10_000L).coerceAtLeast(0L)
                            true
                        } else if (native.keyCode == KeyEvent.KEYCODE_MEDIA_REWIND && activeDrawer == PlayerDrawer.NONE) {
                            hudVisible = true
                            engine.seekRelative(-10_000L)
                            true
                        } else false
                    }
                    KeyEvent.KEYCODE_DPAD_RIGHT,
                    KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> {
                        if (native.repeatCount == 0) {
                            dpadRightStartedHidden = !hudVisible && activeDrawer == PlayerDrawer.NONE
                        }
                        val continuingTrickPlay = (trickPlayRate != null || dpadRightStartedHidden) && activeDrawer == PlayerDrawer.NONE
                        if (continuingTrickPlay || (!hudVisible && activeDrawer == PlayerDrawer.NONE)) {
                            hudVisible = true
                            if (native.repeatCount >= 2 || trickPlayRate != null) {
                                scrubPreviewMs = null
                                if (trickPlayRate == null) {
                                    preTrickPlaySpeed = snap.speed
                                    engine.setMuted(true)
                                }
                                val nextRate = when (trickPlayRate) {
                                    null -> 2.0f
                                    2.0f -> if (native.repeatCount >= 6) 3.0f else 2.0f
                                    3.0f -> if (native.repeatCount >= 10) 4.0f else 3.0f
                                    else -> 4.0f
                                }
                                if (trickPlayRate != nextRate) {
                                    trickPlayRate = nextRate
                                    engine.setSpeed(nextRate)
                                }
                            } else {
                                val base = scrubPreviewMs ?: snap.positionMs
                                val max = snap.durationMs.takeIf { it > 0L } ?: Long.MAX_VALUE
                                scrubPreviewMs = (base + 10_000L).coerceAtMost(max)
                            }
                            true
                        } else if (native.keyCode == KeyEvent.KEYCODE_MEDIA_FAST_FORWARD && activeDrawer == PlayerDrawer.NONE) {
                            hudVisible = true
                            if (native.repeatCount >= 2) {
                                scrubPreviewMs = null
                                preTrickPlaySpeed = snap.speed
                                engine.setMuted(true)
                                trickPlayRate = 2.0f
                                engine.setSpeed(2.0f)
                            } else {
                                engine.seekRelative(10_000L)
                            }
                            true
                        } else false
                    }
                    KeyEvent.KEYCODE_DPAD_DOWN -> {
                        if (!hudVisible && activeDrawer == PlayerDrawer.NONE) {
                            hudVisible = true
                            true
                        } else false
                    }
                    KeyEvent.KEYCODE_DPAD_CENTER,
                    KeyEvent.KEYCODE_ENTER -> {
                        if (scrubPreviewMs != null) {
                            val pending = scrubPreviewMs!!
                            engine.seekTo(pending, triggerSmartRewind = pending < snap.positionMs)
                            scrubPreviewMs = null
                            true
                        } else if (!hudVisible) {
                            hudVisible = true
                            true
                        } else false
                    }
                    KeyEvent.KEYCODE_DPAD_UP,
                    KeyEvent.KEYCODE_MENU -> {
                        if (!hudVisible) {
                            hudVisible = true
                            true
                        } else false
                    }
                    else -> false
                }
            },
    ) {
        // Video SurfaceView wrapped in AspectRatioFrameLayout so FIT / ZOOM / STRETCH work natively
        AndroidView(
            factory = { ctx ->
                AspectRatioFrameLayout(ctx).apply {
                    layoutParams = FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        Gravity.CENTER,
                    )
                    resizeMode = AspectRatioFrameLayout.RESIZE_MODE_FIT
                    val surface = SurfaceView(ctx).apply {
                        layoutParams = FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.MATCH_PARENT,
                        )
                        keepScreenOn = true
                        engine.attachSurfaceView(this)
                    }
                    addView(surface)
                }
            },
            update = { frame ->
                if (snap.videoAspectRatio > 0f) {
                    frame.setAspectRatio(snap.videoAspectRatio)
                }
                frame.resizeMode = when (snap.aspectMode.lowercase(Locale.US)) {
                    "zoom", "crop" -> AspectRatioFrameLayout.RESIZE_MODE_ZOOM
                    "stretch", "fill" -> AspectRatioFrameLayout.RESIZE_MODE_FILL
                    else -> AspectRatioFrameLayout.RESIZE_MODE_FIT
                }
            },
            modifier = Modifier.fillMaxSize(),
        )

        // Primary SubtitleView
        AndroidView(
            factory = { ctx ->
                SubtitleView(ctx).apply {
                    setApplyEmbeddedStyles(settings.subtitleStyle.assOverride != "force")
                    setApplyEmbeddedFontSizes(settings.subtitleStyle.assOverride == "no")
                    engine.attachSubtitleView(this)
                }
            },
            update = { view ->
                val textColor = runCatching { AndroidColor.parseColor(settings.subtitleStyle.textColor) }.getOrDefault(AndroidColor.WHITE)
                val bgColor = runCatching { AndroidColor.parseColor(settings.subtitleStyle.backgroundColor) }.getOrDefault(AndroidColor.TRANSPARENT)
                val edgeColor = runCatching { AndroidColor.parseColor(settings.subtitleStyle.outlineColor) }.getOrDefault(AndroidColor.BLACK)
                val style = CaptionStyleCompat(
                    textColor,
                    bgColor,
                    AndroidColor.TRANSPARENT,
                    CaptionStyleCompat.EDGE_TYPE_OUTLINE,
                    edgeColor,
                    if (settings.subtitleStyle.bold) Typeface.DEFAULT_BOLD else Typeface.DEFAULT,
                )
                view.setStyle(style)
                view.setFixedTextSize(TypedValue.COMPLEX_UNIT_SP, settings.subtitleStyle.fontSize)
                view.setBottomPaddingFraction((settings.subtitleStyle.bottomOffset.coerceIn(2, 40)) / 100f)
            },
            modifier = Modifier.fillMaxSize(),
        )

        // Live Primary Addon Subtitle Overlay (zero stream teardown / re-buffer)
        snap.primaryAddonSubText?.takeIf { it.isNotBlank() }?.let { subText ->
            val subStyle = settings.subtitleStyle
            val textColor = remember(subStyle.textColor) {
                Color(runCatching { AndroidColor.parseColor(subStyle.textColor) }.getOrDefault(AndroidColor.WHITE))
            }
            val bgColor = remember(subStyle.backgroundColor) {
                val parsed = runCatching { AndroidColor.parseColor(subStyle.backgroundColor) }.getOrDefault(AndroidColor.TRANSPARENT)
                Color(parsed)
            }
            val outlineColor = remember(subStyle.outlineColor) {
                Color(runCatching { AndroidColor.parseColor(subStyle.outlineColor) }.getOrDefault(AndroidColor.BLACK))
            }
            val screenHeightDp = LocalConfiguration.current.screenHeightDp.coerceAtLeast(360)
            val bottomPadDp = (screenHeightDp * (subStyle.bottomOffset.coerceIn(2, 40) / 100f)).dp
            val boxModifier = Modifier
                .align(Alignment.BottomCenter)
                .padding(start = 64.dp, end = 64.dp, bottom = bottomPadDp)
                .clip(RoundedCornerShape(8.dp))
                .then(if (bgColor.alpha > 0f) Modifier.background(bgColor) else Modifier)
                .padding(horizontal = 14.dp, vertical = 6.dp)
            Box(modifier = boxModifier) {
                Text(
                    text = subText,
                    fontSize = subStyle.fontSize.sp,
                    fontWeight = if (subStyle.bold) FontWeight.Bold else FontWeight.Medium,
                    color = textColor,
                    textAlign = TextAlign.Center,
                    style = TextStyle(
                        shadow = Shadow(
                            color = outlineColor,
                            offset = Offset(1.5f, 1.5f),
                            blurRadius = (subStyle.outlineWidth.coerceAtLeast(1f) * 1.5f),
                        ),
                    ),
                )
            }
        }

        // Dual Secondary Subtitle Banner at Top
        snap.secondarySubText?.takeIf { it.isNotBlank() }?.let { secText ->
            Box(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = 28.dp, start = 80.dp, end = 80.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(Color.Black.copy(alpha = 0.72f))
                    .padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Text(
                    text = secText,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = Color(0xFFFDE68A),
                )
            }
        }

        // Skip Intro / Recap / Outro Floating Pill (respects skipIntroEnabled)
        if (showSkipPill) {
            val seg = snap.activeSkipSegment!!
            Box(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = 36.dp, bottom = skipPillBottomPadding),
            ) {
                TvActionButton(
                    text = "Skip ${seg.kind.replace('_', ' ').replaceFirstChar { it.uppercase() }}",
                    primary = true,
                    onClick = { engine.skipActiveSegment() },
                )
            }
        }

        // Next Episode Floating Prompt (offset above Skip pill when both are visible)
        if (showNextEpisodePrompt) {
            val nextEp = engine.currentTarget.episodesQueue.first()
            Row(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .padding(end = 36.dp, bottom = upNextBottomPadding)
                    .clip(RoundedCornerShape(14.dp))
                    .background(NuvioColors.BgGlass)
                    .border(1.5.dp, NuvioColors.Accent, RoundedCornerShape(14.dp))
                    .padding(14.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column {
                    Text("UP NEXT", fontSize = 11.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
                    Text(
                        text = "S${nextEp.seasonNumber ?: 1}E${nextEp.episodeNumber ?: 1} • ${nextEp.title}",
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = NuvioColors.TextPrimary,
                    )
                }
                TvActionButton(text = "Play Now", primary = true, onClick = { engine.playNextEpisode() })
            }
        }

        // Audio-Only Background Mode Cover
        if (snap.audioOnlyMode && snap.error == null) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(NuvioColors.BgRoot),
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier.padding(48.dp),
                ) {
                    Text("HEADPHONES / AUDIO-ONLY", fontSize = 12.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
                    Text(engine.currentTarget.title, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    engine.currentTarget.subtitle?.let {
                        Text(it, fontSize = 14.sp, color = NuvioColors.TextSecondary)
                    }
                    if (snap.sleepTimerRemainingSec > 0) {
                        Text("Sleep timer: ${snap.sleepTimerRemainingSec / 60}m left", fontSize = 13.sp, color = NuvioColors.AccentWarm)
                    }
                    TvActionButton(
                        text = "Return to Video",
                        primary = true,
                        onClick = { engine.toggleAudioOnlyMode() },
                    )
                }
            }
        }

        // Error Banner
        snap.error?.let { err ->
            Column(
                modifier = Modifier
                    .align(Alignment.Center)
                    .widthIn(max = 580.dp)
                    .clip(RoundedCornerShape(16.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.Danger, RoundedCornerShape(16.dp))
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Playback Error", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Danger)
                Text(err, fontSize = 14.sp, color = NuvioColors.TextPrimary)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    if (engine.hasNextSource) {
                        TvActionButton("Try Next Source", primary = true, onClick = {
                            if (!engine.tryNextSource()) {
                                activeDrawer = PlayerDrawer.SOURCES
                                hudVisible = true
                            }
                        })
                    }
                    TvActionButton("Switch Source", primary = !engine.hasNextSource, onClick = { activeDrawer = PlayerDrawer.SOURCES; hudVisible = true })
                    TvActionButton("Exit Player", onClick = { app.closePlayer() })
                }
            }
        }

        // Bottom + Top TV OSD Controls
        if (hudVisible) {
            // Top bar
            Row(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .fillMaxWidth()
                    .background(Brush.verticalGradient(0f to Color.Black.copy(alpha = 0.82f), 1f to Color.Transparent))
                    .padding(horizontal = 28.dp, vertical = 20.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                    TvActionButton(
                        text = "Exit",
                        leadingIcon = { Icon(Icons.AutoMirrored.Filled.ArrowBack, null) },
                        onClick = { app.closePlayer() },
                    )
                    Column {
                        Text(
                            text = engine.currentTarget.title,
                            fontSize = 20.sp,
                            fontWeight = FontWeight.Bold,
                            color = NuvioColors.TextPrimary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val subLine = listOfNotNull(
                            engine.currentTarget.subtitle,
                            snap.torrentStats?.let { "P2P ${it.peers} peers • ${(it.downloadSpeedBps / 1024.0 / 1024.0).let { mb -> String.format(Locale.US, "%.1f MB/s", mb) }}" },
                            if (snap.sleepTimerRemainingSec > 0) "Sleep ${snap.sleepTimerRemainingSec / 60}m" else null,
                        ).joinToString(" • ")
                        if (subLine.isNotBlank()) {
                            Text(subLine, fontSize = 13.sp, color = NuvioColors.Accent)
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    snap.fallbackReason?.let { reason ->
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color(0xB3422006))
                                .border(1.dp, Color(0x80F59E0B), RoundedCornerShape(999.dp))
                                .padding(horizontal = 12.dp, vertical = 4.dp),
                        ) {
                            Text("⇄ $reason", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = Color(0xFFFDE68A))
                        }
                    }
                    if (snap.smartRewindSubActive) {
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color.White.copy(alpha = 0.2f))
                                .padding(horizontal = 12.dp, vertical = 4.dp),
                        ) {
                            Text("CC Smart Rewind (15s)", fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Color.White)
                        }
                    }
                    trickPlayRate?.let { rate ->
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color.White)
                                .padding(horizontal = 14.dp, vertical = 4.dp),
                        ) {
                            Text("⏩ ${rate.toInt()}x (Muted)", fontSize = 13.sp, fontWeight = FontWeight.Black, color = NuvioColors.OnWhite)
                        }
                    }
                    Text(
                        text = if (snap.isBuffering) "Buffering..." else "${snap.stats.width}x${snap.stats.height}",
                        fontSize = 13.sp,
                        color = NuvioColors.TextSecondary,
                    )
                }
            }

            // Bottom timeline + actions
            Column(
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .fillMaxWidth()
                    .background(Brush.verticalGradient(0f to Color.Transparent, 0.35f to Color.Black.copy(alpha = 0.88f)))
                    .padding(horizontal = 28.dp, vertical = 22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = formatDurationMs(displayedPosMs) + if (scrubPreviewMs != null) " (Seeking)" else "",
                            fontSize = 14.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = if (scrubPreviewMs != null) NuvioColors.Accent else NuvioColors.TextPrimary,
                        )
                        activeTimelineSegment?.let { seg ->
                            Text(
                                text = "· ${TimelineSegmentHelper.formatLabel(seg.kind)}",
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold,
                                color = segmentMarkerColor(seg.kind),
                            )
                        }
                    }
                    Text(
                        text = formatDurationMs(snap.durationMs),
                        fontSize = 14.sp,
                        color = NuvioColors.TextSecondary,
                    )
                }

                BoxWithConstraints(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(12.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    val trackHeight = 8.dp
                    val totalWidth = maxWidth
                    // Base track
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(trackHeight)
                            .clip(RoundedCornerShape(4.dp))
                            .background(Color.White.copy(alpha = 0.14f)),
                    )
                    // Buffered region
                    if (bufferedFrac > 0f) {
                        Box(
                            modifier = Modifier
                                .width((totalWidth * bufferedFrac).coerceIn(0.dp, totalWidth))
                                .height(trackHeight)
                                .clip(RoundedCornerShape(4.dp))
                                .background(Color.White.copy(alpha = 0.28f)),
                        )
                    }
                    // Playback progress
                    if (progressFrac > 0f) {
                        Box(
                            modifier = Modifier
                                .width((totalWidth * progressFrac).coerceIn(0.dp, totalWidth))
                                .height(trackHeight)
                                .clip(RoundedCornerShape(4.dp))
                                .background(NuvioColors.Accent),
                        )
                    }
                    // Colored skip segment marker bands (intro / recap / outro / credits / post_credits)
                    if (snap.durationMs > 0L && normalizedSegments.isNotEmpty()) {
                        normalizedSegments.forEach { seg ->
                            val startOffset = totalWidth * seg.startFrac
                            val rawWidth = totalWidth * (seg.endFrac - seg.startFrac)
                            val maxAvailable = (totalWidth - startOffset).coerceAtLeast(0.dp)
                            val bandWidth = rawWidth.coerceAtLeast(3.dp).coerceAtMost(maxAvailable)
                            if (bandWidth > 0.dp) {
                                Box(
                                    modifier = Modifier
                                        .offset(x = startOffset)
                                        .width(bandWidth)
                                        .height(trackHeight)
                                        .clip(RoundedCornerShape(3.dp))
                                        .background(segmentMarkerColor(seg.kind).copy(alpha = 0.82f)),
                                )
                            }
                        }
                    }
                    // Playhead dot so current position stays legible over segment bands
                    val thumbSize = 12.dp
                    val maxThumbOffset = (totalWidth - thumbSize).coerceAtLeast(0.dp)
                    Box(
                        modifier = Modifier
                            .offset(x = (totalWidth * progressFrac - thumbSize / 2).coerceIn(0.dp, maxThumbOffset))
                            .size(thumbSize)
                            .clip(CircleShape)
                            .background(Color.White),
                    )
                }

                LazyRow(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    item(key = "btn_play") {
                        TvActionButton(
                            text = if (snap.isPlaying) "Pause" else "Play",
                            primary = true,
                            leadingIcon = { Icon(if (snap.isPlaying) Icons.Default.Pause else Icons.Default.PlayArrow, null) },
                            onClick = { engine.togglePlayPause() },
                        )
                    }
                    item(key = "btn_rew") { TvActionButton("-10s", onClick = { engine.seekRelative(-10_000L) }) }
                    item(key = "btn_fwd") { TvActionButton("+10s", onClick = { engine.seekRelative(10_000L) }) }
                    item(key = "btn_audio") { TvActionButton("Audio", onClick = { activeDrawer = PlayerDrawer.AUDIO }) }
                    item(key = "btn_subs") { TvActionButton("Subtitles", onClick = { activeDrawer = PlayerDrawer.SUBTITLES }) }
                    item(key = "btn_sources") { TvActionButton("Sources", onClick = { activeDrawer = PlayerDrawer.SOURCES }) }
                    if (engine.currentTarget.episodesQueue.isNotEmpty()) {
                        item(key = "btn_upnext") { TvActionButton("Up Next", onClick = { activeDrawer = PlayerDrawer.EPISODES }) }
                    }
                    item(key = "btn_sync") { TvActionButton("Sync & Night", onClick = { activeDrawer = PlayerDrawer.SYNC_AUDIO }) }
                    item(key = "btn_more") { TvActionButton("More", onClick = { activeDrawer = PlayerDrawer.SPEED_ASPECT }) }
                    item(key = "btn_insight") { TvActionButton("InSight", onClick = { activeDrawer = PlayerDrawer.INSIGHT }) }
                    item(key = "btn_handoff") { TvActionButton("Handoff", onClick = { activeDrawer = PlayerDrawer.HANDOFF }) }
                    item(key = "btn_stats") { TvActionButton("Stats", onClick = { activeDrawer = PlayerDrawer.STATS }) }
                    item(key = "btn_party") { TvActionButton("Party", onClick = { activeDrawer = PlayerDrawer.WATCH_PARTY }) }
                }
            }
        }

        // Right-side D-pad Drawer
        if (activeDrawer != PlayerDrawer.NONE) {
            PlayerSideDrawer(
                app = app,
                engine = engine,
                snap = snap,
                drawer = activeDrawer,
                selectedSleepTimerMin = selectedSleepTimerMin,
                onSelectSleepTimer = { mins ->
                    selectedSleepTimerMin = mins
                    engine.setSleepTimerMinutes(mins)
                },
                onSelectDrawer = { activeDrawer = it },
                onClose = { activeDrawer = PlayerDrawer.NONE },
                modifier = Modifier
                    .align(Alignment.CenterEnd)
                    .fillMaxHeight()
                    .width(420.dp),
            )
        }
    }
}

private fun segmentMarkerColor(kind: String): Color = when (kind.lowercase(Locale.US)) {
    "intro" -> Color(0xFFF59E0B)
    "recap" -> Color(0xFF38BDF8)
    "outro", "credits" -> Color(0xFF10B981)
    "post_credits" -> Color(0xFFA855F7)
    else -> Color(0xFFF59E0B)
}

@Composable
private fun PlayerSideDrawer(
    app: NuvioAppState,
    engine: NuvioExoPlayerEngine,
    snap: PlayerUiSnapshot,
    drawer: PlayerDrawer,
    selectedSleepTimerMin: Int,
    onSelectSleepTimer: (Int) -> Unit,
    onSelectDrawer: (PlayerDrawer) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val settings by app.settings.collectAsState()
    val wpStatus by app.watchPartyStatus.collectAsState()
    val wpChat by app.watchPartyChat.collectAsState()
    var wpRoomInput by remember { mutableStateOf("") }
    var wpUrlInput by remember(settings.watchPartyRelayUrl) { mutableStateOf(settings.watchPartyRelayUrl.orEmpty()) }
    var wpChatInput by remember { mutableStateOf("") }

    Column(
        modifier = modifier
            .background(NuvioColors.BgSurface.copy(alpha = 0.96f))
            .border(1.dp, NuvioColors.BorderSubtle)
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(drawer.title, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
            TvActionButton("Close", onClick = onClose)
        }

        LazyColumn(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            when (drawer) {
                PlayerDrawer.AUDIO -> {
                    if (snap.audioTracks.isEmpty()) {
                        item(key = "audio_empty") {
                            Text(
                                text = "No audio tracks reported for this stream.",
                                fontSize = 13.sp,
                                color = NuvioColors.TextSecondary,
                            )
                        }
                    } else {
                        items(snap.audioTracks.distinctBy { it.id }, key = { it.id }) { t ->
                            TvChip(
                                label = t.label + if (t.selected) " ✓" else "",
                                selected = t.selected,
                                onClick = { engine.selectAudioTrack(t) },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
                PlayerDrawer.SUBTITLES -> {
                    item(key = "sub_size_controls") {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            val currentSize = settings.subtitleStyle.fontSize
                            Text(
                                text = "Text Size: ${currentSize.toInt()}sp",
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Bold,
                                color = NuvioColors.Accent,
                            )
                            val applySize: (Float) -> Unit = { raw ->
                                val clamped = raw.coerceIn(14f, 48f)
                                app.saveSettings(
                                    settings.copy(
                                        subtitleStyle = settings.subtitleStyle.copy(fontSize = clamped)
                                    )
                                )
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TvActionButton("−", onClick = { applySize(currentSize - 2f) })
                                TvChip("S", currentSize <= 19f, { applySize(18f) })
                                TvChip("M", currentSize in 20f..26f, { applySize(24f) })
                                TvChip("L", currentSize in 27f..33f, { applySize(30f) })
                                TvChip("XL", currentSize >= 34f, { applySize(38f) })
                                TvActionButton("+", onClick = { applySize(currentSize + 2f) })
                            }
                        }
                    }
                    item {
                        TvChip(
                            label = "Disable Subtitles",
                            selected = snap.subtitleTracks.none { it.selected } && snap.activeAddonSubUrl == null,
                            onClick = { engine.selectInternalSubtitle(null) },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    items(snap.subtitleTracks.distinctBy { it.id }, key = { it.id }) { t ->
                        TvChip(
                            label = t.label + if (t.selected) " ✓" else "",
                            selected = t.selected,
                            onClick = { engine.selectInternalSubtitle(t) },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    if (snap.addonSubtitles.isNotEmpty()) {
                        item {
                            Text("Addon Subtitles (Click = Primary)", fontSize = 13.sp, color = NuvioColors.Accent, modifier = Modifier.padding(top = 6.dp))
                        }
                        snap.addonSubtitles.forEach { grp ->
                            items(grp.subtitles.distinctBy { "${grp.addonId}:${it.id}:${it.url}" }.take(15), key = { "${grp.addonId}:${it.id}:${it.url}" }) { sub ->
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    TvChip(
                                        label = "${sub.lang.uppercase()} • ${sub.label ?: grp.addonName}",
                                        selected = snap.activeAddonSubUrl == sub.url,
                                        onClick = { engine.selectAddonSubtitle(sub.url) },
                                        modifier = Modifier.weight(1f),
                                    )
                                    TvActionButton(
                                        text = if (snap.activeSecondarySubUrl == sub.url) "2nd OFF" else "2nd Top",
                                        onClick = {
                                            val next = if (snap.activeSecondarySubUrl == sub.url) null else sub.url
                                            engine.selectSecondarySubtitle(next)
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
                PlayerDrawer.SOURCES -> {
                    if (engine.currentTarget.fallbackStreams.isEmpty()) {
                        item(key = "sources_empty") {
                            Text(
                                text = "No alternate sources available for this title.",
                                fontSize = 13.sp,
                                color = NuvioColors.TextSecondary,
                            )
                        }
                    } else {
                        items(engine.currentTarget.fallbackStreams.size, key = { "alt_$it" }) { idx ->
                            val s = engine.currentTarget.fallbackStreams[idx]
                            TvActionButton(
                                text = "${s.score?.resolution ?: ""} ${s.displayTitle()}".trim(),
                                onClick = {
                                    engine.switchSourceStream(s)
                                    onClose()
                                },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
                PlayerDrawer.EPISODES -> {
                    items(engine.currentTarget.episodesQueue.distinctBy { it.videoId }, key = { it.videoId }) { ep ->
                        TvActionButton(
                            text = "S${ep.seasonNumber ?: 1}E${ep.episodeNumber ?: 1} • ${ep.title}",
                            onClick = {
                                engine.playEpisodeFromQueue(ep)
                                onClose()
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
                PlayerDrawer.SYNC_AUDIO -> {
                    item {
                        Text("Audio Delay: ${snap.audioDelayMs} ms", color = NuvioColors.TextPrimary, fontSize = 14.sp)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            TvActionButton("-100ms", onClick = { engine.adjustAudioDelayMs(-100L) })
                            TvActionButton("Reset", onClick = { engine.adjustAudioDelayMs(-snap.audioDelayMs) })
                            TvActionButton("+100ms", onClick = { engine.adjustAudioDelayMs(100L) })
                        }
                    }
                    item {
                        Text("Subtitle Delay: ${String.format(Locale.US, "%.1f", snap.subtitleDelaySec)} s", color = NuvioColors.TextPrimary, fontSize = 14.sp)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            TvActionButton("-0.5s", onClick = { engine.adjustSubtitleDelaySec(-0.5) })
                            TvActionButton("Reset", onClick = { engine.adjustSubtitleDelaySec(-snap.subtitleDelaySec) })
                            TvActionButton("+0.5s", onClick = { engine.adjustSubtitleDelaySec(0.5) })
                        }
                    }
                    item {
                        TvChip(
                            label = "Night Mode DRC: ${if (snap.nightMode) "ON" else "OFF"}",
                            selected = snap.nightMode,
                            onClick = { engine.toggleNightMode() },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    item {
                        TvChip(
                            label = "Dialogue Boost: ${if (snap.dialogueBoost) "ON" else "OFF"}",
                            selected = snap.dialogueBoost,
                            onClick = { engine.toggleDialogueBoost() },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
                PlayerDrawer.SPEED_ASPECT -> {
                    item { Text("Playback Speed", color = NuvioColors.Accent, fontSize = 14.sp) }
                    item {
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            items(listOf(0.75f, 1.0f, 1.25f, 1.5f, 2.0f), key = { it }) { spd ->
                                TvChip("${spd}x", snap.speed == spd, { engine.setSpeed(spd) })
                            }
                        }
                    }
                    item { Text("Aspect Ratio", color = NuvioColors.Accent, fontSize = 14.sp) }
                    item {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf("fit", "zoom", "stretch").forEach { mode ->
                                TvChip(mode.uppercase(Locale.US), snap.aspectMode == mode, { engine.setAspectMode(mode) })
                            }
                        }
                    }
                    item { Text("Sleep Timer", color = NuvioColors.Accent, fontSize = 14.sp) }
                    item {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf(0, 15, 30, 60).forEach { m ->
                                val isActive = if (m == 0) snap.sleepTimerRemainingSec == 0 else selectedSleepTimerMin == m
                                TvChip(if (m == 0) "Off" else "${m}m", isActive, { onSelectSleepTimer(m) })
                            }
                        }
                    }
                    item {
                        TvChip(
                            label = if (snap.audioOnlyMode) "Audio-Only Mode: ON" else "Audio-Only Mode: OFF",
                            selected = snap.audioOnlyMode,
                            onClick = { engine.toggleAudioOnlyMode() },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    item {
                        TvActionButton("Watch Party Drawer", onClick = { onSelectDrawer(PlayerDrawer.WATCH_PARTY) })
                    }
                }
                PlayerDrawer.STATS -> {
                    val st = snap.stats
                    item { Text("Resolution: ${st.width}x${st.height} @ ${String.format(Locale.US, "%.2f", st.fps)} fps", color = NuvioColors.TextPrimary, fontSize = 14.sp) }
                    item { Text("Video Codec: ${st.videoCodec} (${st.decoderName})", color = NuvioColors.TextPrimary, fontSize = 14.sp) }
                    item { Text("Video Bitrate: ${st.videoBitrateKbps} kbps", color = NuvioColors.TextPrimary, fontSize = 14.sp) }
                    item { Text("Audio: ${st.audioCodec} (${st.audioChannels}ch)", color = NuvioColors.TextPrimary, fontSize = 14.sp) }
                    item { Text("Dropped Frames: ${st.droppedFrames}", color = NuvioColors.TextPrimary, fontSize = 14.sp) }
                    item { Text("Buffer Tier: ${st.bufferProfile}", color = NuvioColors.Accent, fontSize = 14.sp) }
                    snap.torrentStats?.let { ts ->
                        item { Text("P2P Peers: ${ts.peers} • ${String.format(Locale.US, "%.1f", ts.progressPercent)}%", color = NuvioColors.Accent, fontSize = 14.sp) }
                    }
                }
                PlayerDrawer.INSIGHT -> {
                    val curTarget = engine.currentTarget
                    item {
                        Text(curTarget.title, fontSize = 18.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    }
                    curTarget.plot?.takeIf { it.isNotBlank() }?.let { plot ->
                        item { Text(plot, fontSize = 13.sp, color = NuvioColors.TextSecondary) }
                    }
                    if (curTarget.cast.isNotEmpty()) {
                        item { Text("Cast & Characters", fontSize = 14.sp, fontWeight = FontWeight.Bold, color = Color.White) }
                        itemsIndexed(curTarget.cast.take(12), key = { idx, member -> "${idx}_${member.name}_${member.role.orEmpty()}" }) { _, member ->
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(NuvioColors.BgCard)
                                    .padding(10.dp),
                            ) {
                                Text(member.name, fontSize = 14.sp, fontWeight = FontWeight.Bold, color = Color.White)
                                member.role?.let { Text(it, fontSize = 12.sp, color = NuvioColors.TextSecondary) }
                            }
                        }
                    } else {
                        item { Text("No cast credits provided for this stream.", fontSize = 13.sp, color = NuvioColors.TextSecondary) }
                    }
                }
                PlayerDrawer.HANDOFF -> {
                    item {
                        val hoInfo by app.handoffInfo.collectAsState()
                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            Text(
                                text = hoInfo?.let { "This TV Receiver is listening on:\n${it.receiveUrl}" }
                                    ?: "Start receiver so Desktop or another device can beam streams directly to this TV.",
                                fontSize = 13.sp,
                                color = NuvioColors.TextSecondary,
                            )
                            TvActionButton(
                                text = if (hoInfo != null) "Stop TV Receiver" else "Start TV Receiver",
                                primary = hoInfo == null,
                                onClick = { app.toggleHandoffReceiver() },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    }
                }
                PlayerDrawer.WATCH_PARTY -> {
                    if (!wpStatus.connected) {
                        item {
                            TvActionButton(
                                text = "Host Watch Party Room",
                                primary = true,
                                onClick = {
                                    app.scope.launch {
                                        runCatching {
                                            app.rust.hostWatchParty(wpRoomInput.ifBlank { null }, app.settings.value.watchPartyNickname)
                                        }.onFailure { err ->
                                            app.showToast("Watch Party host failed: ${err.message}")
                                        }
                                    }
                                },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        item {
                            OutlinedTextField(
                                value = wpUrlInput,
                                onValueChange = { wpUrlInput = it },
                                placeholder = { Text("ws://host:port or relay URL", color = NuvioColors.TextMuted) },
                                singleLine = true,
                                colors = OutlinedTextFieldDefaults.colors(focusedTextColor = NuvioColors.TextPrimary, unfocusedTextColor = NuvioColors.TextPrimary),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        item {
                            OutlinedTextField(
                                value = wpRoomInput,
                                onValueChange = { wpRoomInput = it },
                                placeholder = { Text("Room code", color = NuvioColors.TextMuted) },
                                singleLine = true,
                                colors = OutlinedTextFieldDefaults.colors(focusedTextColor = NuvioColors.TextPrimary, unfocusedTextColor = NuvioColors.TextPrimary),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        item {
                            TvActionButton(
                                text = "Join Room",
                                onClick = {
                                    app.scope.launch {
                                        runCatching {
                                            app.rust.joinWatchParty(wpUrlInput.trim(), wpRoomInput.trim(), app.settings.value.watchPartyNickname)
                                        }.onFailure { err ->
                                            app.showToast("Watch Party join failed: ${err.message}")
                                        }
                                    }
                                },
                            )
                        }
                    } else {
                        item {
                            Text("Room: ${wpStatus.roomCode} (${wpStatus.peerCount} peers)", color = NuvioColors.Success, fontWeight = FontWeight.Bold)
                            wpStatus.shareUrl?.let { Text(it, color = NuvioColors.Accent, fontSize = 12.sp) }
                        }
                        item {
                            OutlinedTextField(
                                value = wpChatInput,
                                onValueChange = { wpChatInput = it },
                                placeholder = { Text("Send chat message...", color = NuvioColors.TextMuted) },
                                singleLine = true,
                                colors = OutlinedTextFieldDefaults.colors(focusedTextColor = NuvioColors.TextPrimary, unfocusedTextColor = NuvioColors.TextPrimary),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        item {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TvActionButton("Send", primary = true, onClick = {
                                    val msg = wpChatInput.trim()
                                    if (msg.isNotEmpty()) {
                                        wpChatInput = ""
                                        app.scope.launch {
                                            runCatching { app.rust.sendWatchPartyChat(msg) }
                                                .onFailure { err -> app.showToast("Chat send failed: ${err.message}") }
                                        }
                                    }
                                })
                                TvActionButton("Leave", danger = true, onClick = {
                                    app.scope.launch {
                                        runCatching { app.rust.leaveWatchParty() }
                                            .onFailure { err -> app.showToast("Leave failed: ${err.message}") }
                                    }
                                })
                            }
                        }
                        items(wpChat) { line ->
                            Text("${line.senderName}: ${line.text}", fontSize = 13.sp, color = NuvioColors.TextPrimary)
                        }
                    }
                }
                PlayerDrawer.NONE -> {}
            }
        }
    }
}
