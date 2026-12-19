package com.nuvio.tv.player

import com.nuvio.tv.model.AddonSubtitleGroup
import com.nuvio.tv.model.SkipSegment
import com.nuvio.tv.model.TorrentStats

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
