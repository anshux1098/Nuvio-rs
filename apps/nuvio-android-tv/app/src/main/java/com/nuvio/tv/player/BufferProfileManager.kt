package com.nuvio.tv.player

import android.app.ActivityManager
import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.LoadControl
import androidx.media3.exoplayer.upstream.DefaultAllocator
import com.nuvio.tv.model.TvBufferProfile

data class BufferProfileSpec(
    val minBufferMs: Int,
    val maxBufferMs: Int,
    val bufferForPlaybackMs: Int,
    val bufferForPlaybackAfterRebufferMs: Int,
    val backBufferDurationMs: Int,
    val targetBufferBytes: Int,
)

object BufferProfileManager {

    fun resolveSpec(
        context: Context,
        profileId: String,
        isOfflineOrLoopback: Boolean,
    ): BufferProfileSpec {
        if (isOfflineOrLoopback) {
            return BufferProfileSpec(
                minBufferMs = 4_000,
                maxBufferMs = 15_000,
                bufferForPlaybackMs = 1_200,
                bufferForPlaybackAfterRebufferMs = 2_500,
                backBufferDurationMs = 15_000,
                targetBufferBytes = 24 * 1024 * 1024,
            )
        }

        val effective = when (profileId) {
            TvBufferProfile.LOW_RAM.id -> TvBufferProfile.LOW_RAM
            TvBufferProfile.STANDARD.id -> TvBufferProfile.STANDARD
            TvBufferProfile.HIGH_END_4K.id -> TvBufferProfile.HIGH_END_4K
            else -> detectAutoTier(context)
        }

        return when (effective) {
            TvBufferProfile.LOW_RAM -> BufferProfileSpec(
                minBufferMs = 12_000,
                maxBufferMs = 32_000,
                bufferForPlaybackMs = 2_500,
                bufferForPlaybackAfterRebufferMs = 5_000,
                backBufferDurationMs = 15_000,
                targetBufferBytes = 48 * 1024 * 1024,
            )
            TvBufferProfile.STANDARD -> BufferProfileSpec(
                minBufferMs = 18_000,
                maxBufferMs = 45_000,
                bufferForPlaybackMs = 2_500,
                bufferForPlaybackAfterRebufferMs = 5_000,
                backBufferDurationMs = 25_000,
                targetBufferBytes = 96 * 1024 * 1024,
            )
            TvBufferProfile.HIGH_END_4K, TvBufferProfile.AUTO -> BufferProfileSpec(
                minBufferMs = 25_000,
                maxBufferMs = 75_000,
                bufferForPlaybackMs = 3_000,
                bufferForPlaybackAfterRebufferMs = 6_000,
                backBufferDurationMs = 40_000,
                targetBufferBytes = 160 * 1024 * 1024,
            )
        }
    }

    fun detectAutoTier(context: Context): TvBufferProfile {
        val am = context.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return TvBufferProfile.STANDARD
        val info = ActivityManager.MemoryInfo()
        am.getMemoryInfo(info)
        val totalGiB = info.totalMem.toDouble() / (1024.0 * 1024.0 * 1024.0)
        return when {
            am.isLowRamDevice || totalGiB < 2.6 -> TvBufferProfile.LOW_RAM
            totalGiB < 3.8 -> TvBufferProfile.STANDARD
            else -> TvBufferProfile.HIGH_END_4K
        }
    }

    @OptIn(UnstableApi::class)
    fun buildLoadControl(spec: BufferProfileSpec): LoadControl {
        return DefaultLoadControl.Builder()
            .setAllocator(DefaultAllocator(true, C.DEFAULT_BUFFER_SEGMENT_SIZE))
            .setBufferDurationsMs(
                spec.minBufferMs,
                spec.maxBufferMs,
                spec.bufferForPlaybackMs,
                spec.bufferForPlaybackAfterRebufferMs,
            )
            .setBackBuffer(spec.backBufferDurationMs, true)
            .setTargetBufferBytes(spec.targetBufferBytes)
            .setPrioritizeTimeOverSizeThresholds(true)
            .build()
    }
}
