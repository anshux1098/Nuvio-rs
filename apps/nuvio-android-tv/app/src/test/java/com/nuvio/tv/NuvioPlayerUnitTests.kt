package com.nuvio.tv

import com.nuvio.tv.model.SkipSegment
import com.nuvio.tv.player.DelayAudioProcessor
import com.nuvio.tv.player.DolbyVisionSafeCodecSelector
import com.nuvio.tv.player.SecondarySubtitleHelper
import com.nuvio.tv.player.TimelineSegmentHelper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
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

    @Test
    fun timelineSegmentHelperClampsAndFiltersSegments() {
        val segments = listOf(
            SkipSegment(kind = "intro", startSec = -10.0, endSec = 30.0),
            SkipSegment(kind = "recap", startSec = 50.0, endSec = 50.0),
            SkipSegment(kind = "outro", startSec = 80.0, endSec = 140.0),
            SkipSegment(kind = "credits", startSec = 90.0, endSec = 60.0),
            SkipSegment(kind = "post_credits", startSec = Double.NaN, endSec = 95.0),
        )

        assertTrue(TimelineSegmentHelper.normalizeSegments(segments, 0L).isEmpty())
        assertTrue(TimelineSegmentHelper.normalizeSegments(emptyList(), 100_000L).isEmpty())

        val normalized = TimelineSegmentHelper.normalizeSegments(segments, 100_000L)
        assertEquals(2, normalized.size)
        assertEquals("Intro", normalized[0].label)
        assertEquals(0.0f, normalized[0].startFrac, 0.0001f)
        assertEquals(0.3f, normalized[0].endFrac, 0.0001f)
        assertEquals("Outro", normalized[1].label)
        assertEquals(0.8f, normalized[1].startFrac, 0.0001f)
        assertEquals(1.0f, normalized[1].endFrac, 0.0001f)

        assertEquals("Recap", TimelineSegmentHelper.formatLabel("recap"))
        assertEquals("Credits", TimelineSegmentHelper.formatLabel("credits"))
        assertEquals("Post-Credits", TimelineSegmentHelper.formatLabel("post_credits"))
    }

    @Test
    fun timelineSegmentHelperFindsActiveSegmentAtPosition() {
        val segments = listOf(
            SkipSegment(kind = "intro", startSec = 10.0, endSec = 45.0),
            SkipSegment(kind = "outro", startSec = 100.0, endSec = 130.0),
        )
        assertNull(TimelineSegmentHelper.findSegmentAt(segments, 9_999L))
        assertEquals("intro", TimelineSegmentHelper.findSegmentAt(segments, 10_000L)?.kind)
        assertEquals("intro", TimelineSegmentHelper.findSegmentAt(segments, 44_999L)?.kind)
        assertNull(TimelineSegmentHelper.findSegmentAt(segments, 45_000L))
        assertEquals("outro", TimelineSegmentHelper.findSegmentAt(segments, 110_000L)?.kind)
    }
}
