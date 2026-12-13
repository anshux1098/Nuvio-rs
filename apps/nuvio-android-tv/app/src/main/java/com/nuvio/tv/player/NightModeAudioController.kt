package com.nuvio.tv.player

import android.media.audiofx.DynamicsProcessing
import android.os.Build

/**
 * Applies Night Mode dynamic compression and Dialogue Boost mid-range clarity
 * via Android DynamicsProcessing (API 28+).
 */
class NightModeAudioController {
    private var processor: DynamicsProcessing? = null
    private var attachedSessionId: Int = 0
    private var nightModeEnabled: Boolean = false
    private var dialogueBoostEnabled: Boolean = false

    fun update(audioSessionId: Int, nightMode: Boolean, dialogueBoost: Boolean) {
        nightModeEnabled = nightMode
        dialogueBoostEnabled = dialogueBoost

        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P || audioSessionId <= 0) {
            release()
            return
        }

        if (!nightMode && !dialogueBoost) {
            processor?.enabled = false
            return
        }

        if (processor == null || attachedSessionId != audioSessionId) {
            release()
            attachedSessionId = audioSessionId
            runCatching {
                val cfg = DynamicsProcessing.Config.Builder(
                    DynamicsProcessing.VARIANT_FAVOR_FREQUENCY_RESOLUTION,
                    2,
                    false, 0,
                    true, 4,
                    true, 1,
                    true,
                ).build()
                processor = DynamicsProcessing(0, audioSessionId, cfg)
            }
        }

        val dp = processor ?: return
        runCatching {
            val preEq = DynamicsProcessing.Eq(true, dialogueBoost, 4)
            val speechBoostDb = if (dialogueBoost) 4.5f else 0f
            preEq.getBand(0).apply { isEnabled = true; cutoffFrequency = 180f; gain = if (nightMode) -2.5f else 0f }
            preEq.getBand(1).apply { isEnabled = true; cutoffFrequency = 1100f; gain = speechBoostDb }
            preEq.getBand(2).apply { isEnabled = true; cutoffFrequency = 3200f; gain = speechBoostDb }
            preEq.getBand(3).apply { isEnabled = true; cutoffFrequency = 10_000f; gain = if (nightMode) -1.5f else 0f }
            dp.setPreEqAllChannelsTo(preEq)

            val mbc = DynamicsProcessing.Mbc(true, nightMode, 1)
            mbc.getBand(0).apply {
                isEnabled = nightMode
                cutoffFrequency = 20_000f
                attackTime = 8f
                releaseTime = 140f
                ratio = if (nightMode) 4.5f else 1f
                threshold = if (nightMode) -22f else -2f
                kneeWidth = 6f
                noiseGateThreshold = -70f
                expanderRatio = 1f
                preGain = if (nightMode) 4.0f else 0f
                postGain = 0f
            }
            dp.setMbcAllChannelsTo(mbc)

            val limiter = DynamicsProcessing.Limiter(
                true,
                nightMode || dialogueBoost,
                0,
                5f,
                80f,
                4f,
                if (nightMode) -3.5f else -0.8f,
                0f,
            )
            dp.setLimiterAllChannelsTo(limiter)
            dp.enabled = true
        }
    }

    fun release() {
        runCatching { processor?.release() }
        processor = null
        attachedSessionId = 0
    }
}
