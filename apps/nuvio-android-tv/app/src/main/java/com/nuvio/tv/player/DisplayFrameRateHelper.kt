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
    ) {
        if (activity == null || fps <= 1f || modeId == AutoFrameRateMode.OFF.id) return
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

        val bestMode = candidates.minByOrNull { mode ->
            val r = mode.refreshRate
            val exactDiff = abs(r - fps)
            val doubleDiff = abs(r - fps * 2f)
            minOf(exactDiff, if (fps < 31f) doubleDiff + 0.05f else 999f)
        } ?: return

        val diff = minOf(abs(bestMode.refreshRate - fps), abs(bestMode.refreshRate - fps * 2f))
        if (diff <= 0.25f && bestMode.modeId != current.modeId) {
            val attrs: WindowManager.LayoutParams = window.attributes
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
