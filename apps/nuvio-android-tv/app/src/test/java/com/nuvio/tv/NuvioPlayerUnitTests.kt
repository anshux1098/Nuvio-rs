package com.nuvio.tv

import com.nuvio.tv.player.PictureAdjustments
import com.nuvio.tv.player.PictureEffectsController
import com.nuvio.tv.player.SecondarySubtitleHelper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NuvioPlayerUnitTests {

    @Test
    fun parsesSrtAndStripsSdhAnnotations() {
        val sample = """
            1
            00:00:01,000 --> 00:00:04,500
            [Door slams] Hello world!

            2
            00:00:05,000 --> 00:00:08,000
            (SIGHS) Second line
        """.trimIndent()

        val cues = SecondarySubtitleHelper.parseCues(sample, stripSdh = true)
        assertEquals(2, cues.size)
        assertEquals("Hello world!", cues[0].text)
        assertEquals("Second line", cues[1].text)
        assertEquals("Hello world!", SecondarySubtitleHelper.findActiveText(cues, 2_000L))
        assertEquals(null, SecondarySubtitleHelper.findActiveText(cues, 4_750L))
    }

    @Test
    fun pictureEffectsSkipNeutralAndEmitWhenAdjusted() {
        assertTrue(PictureEffectsController.buildEffects(PictureAdjustments()).isEmpty())
        val active = PictureEffectsController.buildEffects(
            PictureAdjustments(brightness = 10, contrast = 15, saturation = -10, gamma = 5)
        )
        assertEquals(3, active.size)
    }
}
