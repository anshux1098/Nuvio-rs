package com.nuvio.tv.player

import androidx.annotation.OptIn
import androidx.media3.common.Effect
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Contrast
import androidx.media3.effect.HslAdjustment
import androidx.media3.effect.RgbAdjustment
import kotlin.math.pow

data class PictureAdjustments(
    val brightness: Int = 0, // -50..50
    val contrast: Int = 0,   // -50..50
    val saturation: Int = 0, // -50..50
    val gamma: Int = 0,      // -50..50
) {
    fun isNeutral(): Boolean = brightness == 0 && contrast == 0 && saturation == 0 && gamma == 0
}

@OptIn(UnstableApi::class)
object PictureEffectsController {
    fun buildEffects(adj: PictureAdjustments): List<Effect> {
        if (adj.isNeutral()) return emptyList()
        val list = mutableListOf<Effect>()

        if (adj.brightness != 0 || adj.saturation != 0) {
            val hsl = HslAdjustment.Builder()
                .adjustLightness(adj.brightness.toFloat())
                .adjustSaturation(adj.saturation.toFloat())
                .build()
            list += hsl
        }
        if (adj.contrast != 0) {
            val c = (adj.contrast.toFloat() / 50f).coerceIn(-0.9f, 1.0f)
            list += Contrast(c)
        }
        if (adj.gamma != 0) {
            val gain = 2.0f.pow(adj.gamma / 50f)
            list += RgbAdjustment.Builder()
                .setRedScale(gain)
                .setGreenScale(gain)
                .setBlueScale(gain)
                .build()
        }
        return list
    }
}
