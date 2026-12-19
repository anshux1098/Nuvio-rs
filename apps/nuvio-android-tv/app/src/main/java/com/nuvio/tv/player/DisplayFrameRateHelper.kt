package com.nuvio.tv.player

import android.app.Activity
import android.os.Build
import android.view.Display
import android.view.WindowManager
import com.nuvio.tv.model.AutoFrameRateMode
import kotlin.math.abs

object DisplayFrameRateHelper {

    fun applyRefreshRateForVideo(
        activity: Activity?,
        fps: Float,
        modeId: String,
        isStart: Boolean = true,
    ) {
        if (activity == null || fps <= 1f || modeId == AutoFrameRateMode.OFF.id) return
        if (modeId == AutoFrameRateMode.START_ONLY.id && !isStart) return
        val window = activity.window ?: return
        val display: Display = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            activity.display ?: return
        } else {
            @Suppress("DEPRECATION")
            activity.windowManager.defaultDisplay ?: return
        }

        val supported = display.supportedModes
        val current = display.mode
        val candidates = supported.filter {
            it.physicalWidth == current.physicalWidth && it.physicalHeight == current.physicalHeight
        }.ifEmpty { supported.toList() }

        val matchDiff = { rate: Float ->
            val exactDiff = abs(rate - fps)
            val doubleDiff = if (fps < 31f) abs(rate - fps * 2f) + 0.05f else 999f
            // 120Hz pulldown matching for 23.976 / 24 fps content (fps * 5 = 119.88 / 120.0 Hz)
            val fiveXDiff = if (fps in 23.5f..24.5f) abs(rate - fps * 5f) + 0.1f else 999f
            minOf(exactDiff, doubleDiff, fiveXDiff)
        }

        val bestMode = candidates.minByOrNull { mode -> matchDiff(mode.refreshRate) } ?: return
        val rawDiff = listOfNotNull(
            abs(bestMode.refreshRate - fps),
            if (fps < 31f) abs(bestMode.refreshRate - fps * 2f) else null,
            if (fps in 23.5f..24.5f) abs(bestMode.refreshRate - fps * 5f) else null,
        ).minOrNull() ?: return

        if (rawDiff <= 0.25f && bestMode.modeId != current.modeId) {
            val attrs: WindowManager.LayoutParams = window.attributes
            if (modeId == AutoFrameRateMode.START_ONLY.id && attrs.preferredDisplayModeId != 0) {
                return
            }
            attrs.preferredDisplayModeId = bestMode.modeId
            window.attributes = attrs
        }
    }

    fun restoreDefaultMode(activity: Activity?) {
        val window = activity?.window ?: return
        val attrs = window.attributes
        if (attrs.preferredDisplayModeId != 0) {
            attrs.preferredDisplayModeId = 0
            window.attributes = attrs
        }
    }
}
