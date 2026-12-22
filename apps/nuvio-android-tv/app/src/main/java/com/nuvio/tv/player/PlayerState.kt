package com.nuvio.tv.player

import com.nuvio.tv.model.AddonSubtitleGroup
import com.nuvio.tv.model.SkipSegment
import com.nuvio.tv.model.TorrentStats
import java.util.Locale

data class NormalizedTimelineSegment(
    val kind: String,
    val label: String,
    val startFrac: Float,
    val endFrac: Float,
)

object TimelineSegmentHelper {
    fun normalizeSegments(
        segments: List<SkipSegment>,
        durationMs: Long,
    ): List<NormalizedTimelineSegment> {
        if (durationMs <= 0L || segments.isEmpty()) return emptyList()
        val durationSec = durationMs / 1000.0
        if (durationSec <= 0.0 || !durationSec.isFinite()) return emptyList()
        return segments.mapNotNull { seg ->
            if (!seg.startSec.isFinite() || !seg.endSec.isFinite()) return@mapNotNull null
            val startFrac = (seg.startSec / durationSec).toFloat().coerceIn(0f, 1f)
            val endFrac = (seg.endSec / durationSec).toFloat().coerceIn(0f, 1f)
            if (endFrac <= startFrac) return@mapNotNull null
            NormalizedTimelineSegment(
                kind = seg.kind,
                label = formatLabel(seg.kind),
                startFrac = startFrac,
                endFrac = endFrac,
            )
        }
    }

    fun findSegmentAt(segments: List<SkipSegment>, positionMs: Long): SkipSegment? {
        if (segments.isEmpty() || positionMs < 0L) return null
        val posSec = positionMs / 1000.0
        return segments.firstOrNull { posSec >= it.startSec && posSec < it.endSec }
    }

    fun formatLabel(kind: String): String = when (kind.lowercase(Locale.US)) {
        "intro" -> "Intro"
        "recap" -> "Recap"
        "outro" -> "Outro"
        "credits" -> "Credits"
        "post_credits" -> "Post-Credits"
        else -> kind.replace('_', ' ')
            .split(' ')
            .filter { it.isNotBlank() }
            .joinToString(" ") { w -> w.replaceFirstChar { it.uppercase(Locale.US) } }
            .ifBlank { "Segment" }
    }
}

data class TvTrackInfo(
    val groupIndex: Int,
    val trackIndex: Int,
    val id: String,
    val label: String,
    val language: String?,
    val selected: Boolean,
    val isForced: Boolean = false,
)

data class TvChapterMarker(
    val title: String,
    val startMs: Long,
)

data class TvPlaybackStats(
    val videoCodec: String = "",
    val width: Int = 0,
    val height: Int = 0,
    val fps: Float = 0f,
    val videoBitrateKbps: Int = 0,
    val audioCodec: String = "",
    val audioChannels: Int = 0,
    val droppedFrames: Int = 0,
    val decoderName: String = "",
    val bufferProfile: String = "",
)

data class PlayerUiSnapshot(
    val isPlaying: Boolean = false,
    val isBuffering: Boolean = true,
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
    val bufferedMs: Long = 0L,
    val speed: Float = 1.0f,
    val aspectMode: String = "fit",
    val videoAspectRatio: Float = 0f,
    val subtitleDelaySec: Double = 0.0,
    val audioDelayMs: Long = 0L,
    val nightMode: Boolean = false,
    val dialogueBoost: Boolean = false,
    val smartRewindSubActive: Boolean = false,
    val audioOnlyMode: Boolean = false,
    val fallbackReason: String? = null,
    val sleepTimerRemainingSec: Int = 0,
    val audioTracks: List<TvTrackInfo> = emptyList(),
    val subtitleTracks: List<TvTrackInfo> = emptyList(),
    val addonSubtitles: List<AddonSubtitleGroup> = emptyList(),
    val activeAddonSubUrl: String? = null,
    val primaryAddonSubText: String? = null,
    val activeSecondarySubUrl: String? = null,
    val secondarySubText: String? = null,
    val skipSegments: List<SkipSegment> = emptyList(),
    val activeSkipSegment: SkipSegment? = null,
    val chapters: List<TvChapterMarker> = emptyList(),
    val torrentStats: TorrentStats? = null,
    val stats: TvPlaybackStats = TvPlaybackStats(),
    val error: String? = null,
)
