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

    private val lock = Any()

    @Volatile
    private var delayMs: Long = 0L

    @Volatile
    private var bytesPerFrame: Int = 4

    // Positive = silence bytes to insert, negative = input bytes to drop.
    private var pendingOffsetBytes: Long = 0L

    fun setDelayMs(ms: Long) {
        val clamped = ms.coerceIn(-2_000L, 2_000L)
        synchronized(lock) {
            if (delayMs != clamped) {
                val deltaMs = clamped - delayMs
                delayMs = clamped
                val format = inputAudioFormat
                if (format.sampleRate > 0) {
                    val deltaFrames = ((deltaMs / 1000.0) * format.sampleRate).roundToLong()
                    pendingOffsetBytes += deltaFrames * bytesPerFrame
                }
            }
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
        val bpf = (inputAudioFormat.channelCount * bytesPerSample).coerceAtLeast(2)
        synchronized(lock) {
            bytesPerFrame = bpf
            recomputeAbsoluteOffsetLocked(inputAudioFormat)
        }
        return inputAudioFormat
    }

    private fun recomputeAbsoluteOffsetLocked(format: AudioProcessor.AudioFormat) {
        if (format.sampleRate <= 0 || delayMs == 0L) {
            pendingOffsetBytes = 0L
            return
        }
        val frames = ((abs(delayMs) / 1000.0) * format.sampleRate).roundToLong()
        val totalBytes = frames * bytesPerFrame
        pendingOffsetBytes = if (delayMs > 0L) totalBytes else -totalBytes
    }

    override fun queueInput(inputBuffer: ByteBuffer) {
        val remaining = inputBuffer.remaining()
        if (remaining == 0) return

        val bpf: Int
        val offsetBytes: Long
        synchronized(lock) {
            bpf = bytesPerFrame
            offsetBytes = pendingOffsetBytes
        }

        if (offsetBytes > 0L) {
            val chunk = minOf(offsetBytes, 16_384L).toInt()
            val alignedChunk = (chunk / bpf) * bpf
            if (alignedChunk > 0) {
                val out = replaceOutputBuffer(alignedChunk + remaining)
                for (i in 0 until alignedChunk) {
                    out.put(0)
                }
                out.put(inputBuffer)
                out.flip()
                synchronized(lock) {
                    pendingOffsetBytes -= alignedChunk
                }
                return
            }
        }

        if (offsetBytes < 0L) {
            val skip = minOf(-offsetBytes, remaining.toLong()).toInt()
            val alignedSkip = (skip / bpf) * bpf
            if (alignedSkip > 0) {
                inputBuffer.position(inputBuffer.position() + alignedSkip)
                synchronized(lock) {
                    pendingOffsetBytes += alignedSkip
                }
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
        synchronized(lock) {
            recomputeAbsoluteOffsetLocked(inputAudioFormat)
        }
    }

    override fun onReset() {
        synchronized(lock) {
            pendingOffsetBytes = 0L
        }
    }
}
