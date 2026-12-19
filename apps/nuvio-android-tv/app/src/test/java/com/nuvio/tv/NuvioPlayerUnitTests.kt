package com.nuvio.tv

import com.nuvio.tv.player.DelayAudioProcessor
import com.nuvio.tv.player.DolbyVisionSafeCodecSelector
import com.nuvio.tv.player.SecondarySubtitleHelper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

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
    fun secondarySubtitleBodyCapRejectsOversizedPayload() {
        val small = ByteArrayInputStream("ok".toByteArray(Charsets.UTF_8))
        assertEquals("ok", SecondarySubtitleHelper.readBodyCapped(small, 2))

        val oversized = ByteArrayInputStream("toolarge".toByteArray(Charsets.UTF_8))
        assertEquals("", SecondarySubtitleHelper.readBodyCapped(oversized, 4))
    }

    @Test
    fun dolbyVisionProfile7DetectionExcludesProfile5() {
        assertTrue(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7("dvhe.07.06"))
        assertTrue(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7("DVH1.07.06"))
        assertFalse(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7("dvhe.05.06"))
        assertFalse(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7("dvh1.05.06"))
        assertFalse(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7("dvhe.08.06"))
        assertFalse(DolbyVisionSafeCodecSelector.isDolbyVisionProfile7(null))
    }

    @Test
    fun delayAudioProcessorTracksClampedDelay() {
        val processor = DelayAudioProcessor()
        processor.setDelayMs(200L)
        assertEquals(200L, processor.getDelayMs())
        processor.setDelayMs(100L)
        assertEquals(100L, processor.getDelayMs())
        processor.setDelayMs(5_000L)
        assertEquals(2_000L, processor.getDelayMs())
        processor.setDelayMs(-5_000L)
        assertEquals(-2_000L, processor.getDelayMs())
    }
}
