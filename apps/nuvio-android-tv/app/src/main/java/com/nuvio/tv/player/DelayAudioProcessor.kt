package com.nuvio.tv.player

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.BaseAudioProcessor
import androidx.media3.common.util.UnstableApi
import java.nio.ByteBuffer
import kotlin.math.abs
import kotlin.math.roundToLong

/**
 * Compensates Bluetooth/AVR A/V sync offset cleanly via PCM silence delay
 * for positive delays, and frame trimming for negative offsets.
 */
@OptIn(UnstableApi::class)
class DelayAudioProcessor : BaseAudioProcessor() {

    @Volatile
    private var delayMs: Long = 0L

    private var bytesPerFrame: Int = 4
    private var pendingSilenceBytes: Long = 0L
    private var pendingDropBytes: Long = 0L

    fun setDelayMs(ms: Long) {
        val clamped = ms.coerceIn(-2_000L, 2_000L)
        if (delayMs != clamped) {
            delayMs = clamped
            recomputeByteOffsets(inputAudioFormat)
        }
    }

    fun getDelayMs(): Long = delayMs

    override fun onConfigure(inputAudioFormat: AudioProcessor.AudioFormat): AudioProcessor.AudioFormat {
        if (inputAudioFormat.encoding == AudioProcessor.AudioFormat.NOT_SET.encoding) {
            return AudioProcessor.AudioFormat.NOT_SET
        }
        if (inputAudioFormat.encoding != C.ENCODING_PCM_16BIT && inputAudioFormat.encoding != C.ENCODING_PCM_FLOAT) {
            return AudioProcessor.AudioFormat.NOT_SET
        }
        val bytesPerSample = if (inputAudioFormat.encoding == C.ENCODING_PCM_FLOAT) 4 else 2
        bytesPerFrame = (inputAudioFormat.channelCount * bytesPerSample).coerceAtLeast(2)
        recomputeByteOffsets(inputAudioFormat)
        return inputAudioFormat
    }

    private fun recomputeByteOffsets(format: AudioProcessor.AudioFormat) {
        if (format.sampleRate <= 0 || delayMs == 0L) {
            pendingSilenceBytes = 0L
            pendingDropBytes = 0L
            return
        }
        val frames = ((abs(delayMs) / 1000.0) * format.sampleRate).roundToLong()
        val totalBytes = frames * bytesPerFrame
        if (delayMs > 0L) {
            pendingSilenceBytes = totalBytes
            pendingDropBytes = 0L
        } else {
            pendingSilenceBytes = 0L
            pendingDropBytes = totalBytes
        }
    }

    override fun queueInput(inputBuffer: ByteBuffer) {
        val remaining = inputBuffer.remaining()
        if (remaining == 0) return

        if (pendingSilenceBytes > 0L) {
            val chunk = minOf(pendingSilenceBytes, 16_384L).toInt()
            val alignedChunk = (chunk / bytesPerFrame) * bytesPerFrame
            if (alignedChunk > 0) {
                val out = replaceOutputBuffer(alignedChunk + remaining)
                for (i in 0 until alignedChunk) {
                    out.put(0)
                }
                out.put(inputBuffer)
                out.flip()
                pendingSilenceBytes -= alignedChunk
                return
            }
        }

        if (pendingDropBytes > 0L) {
            val skip = minOf(pendingDropBytes, remaining.toLong()).toInt()
            val alignedSkip = (skip / bytesPerFrame) * bytesPerFrame
            if (alignedSkip > 0) {
                inputBuffer.position(inputBuffer.position() + alignedSkip)
                pendingDropBytes -= alignedSkip
            }
            val left = inputBuffer.remaining()
            if (left == 0) return
            val out = replaceOutputBuffer(left)
            out.put(inputBuffer)
            out.flip()
            return
        }

        val out = replaceOutputBuffer(remaining)
        out.put(inputBuffer)
        out.flip()
    }

    override fun onFlush() {
        recomputeByteOffsets(inputAudioFormat)
    }

    override fun onReset() {
        pendingSilenceBytes = 0L
        pendingDropBytes = 0L
    }
}
