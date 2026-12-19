package com.nuvio.tv.player

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

data class DualSubCue(
    val startMs: Long,
    val endMs: Long,
    val text: String,
)

object SecondarySubtitleHelper {
    internal const val MAX_SUBTITLE_BYTES = 2 * 1024 * 1024 // 2 MB cap to prevent OOM on malformed files

    private val http = OkHttpClient.Builder()
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    private val timeRegex = Regex("""(\d{1,2}:)?(\d{2}):(\d{2})[.,](\d{3})""")
    private val sdhRegex = Regex("""\[[^]]*]|\([^)]*\)""")

    suspend fun fetchAndParse(url: String, stripSdh: Boolean): List<DualSubCue> = withContext(Dispatchers.IO) {
        val raw = runCatching {
            val req = Request.Builder().url(url).build()
            http.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return@use ""
                val body = resp.body ?: return@use ""
                val declaredLen = body.contentLength()
                if (declaredLen > MAX_SUBTITLE_BYTES) return@use ""
                readBodyCapped(body.byteStream(), MAX_SUBTITLE_BYTES)
            }
        }.getOrDefault("")
        if (raw.isBlank()) return@withContext emptyList()
        parseCues(raw, stripSdh)
    }

    internal fun readBodyCapped(stream: java.io.InputStream, maxBytes: Int): String {
        val probe = ByteArray(1)
        val buffer = ByteArray(8 * 1024)
        val out = java.io.ByteArrayOutputStream()
        var total = 0
        while (true) {
            val remaining = maxBytes - total
            if (remaining <= 0) {
                return if (stream.read(probe) == -1) out.toString(Charsets.UTF_8.name()) else ""
            }
            val read = stream.read(buffer, 0, minOf(buffer.size, remaining))
            if (read == -1) break
            out.write(buffer, 0, read)
            total += read
        }
        return out.toString(Charsets.UTF_8.name())
    }

    fun parseCues(raw: String, stripSdh: Boolean): List<DualSubCue> {
        val lines = raw.replace("\r\n", "\n").replace('\r', '\n').lines()
        val cues = mutableListOf<DualSubCue>()
        var idx = 0
        while (idx < lines.size) {
            val line = lines[idx].trim()
            if (line.contains("-->")) {
                val parts = line.split("-->")
                val startMs = parseTimestampMs(parts.getOrNull(0).orEmpty())
                val endMs = parseTimestampMs(parts.getOrNull(1).orEmpty())
                idx++
                val textLines = mutableListOf<String>()
                while (idx < lines.size && lines[idx].isNotBlank()) {
                    textLines += lines[idx].replace(Regex("<[^>]*>"), "").trim()
                    idx++
                }
                if (startMs != null && endMs != null && textLines.isNotEmpty()) {
                    var combined = textLines.joinToString("\n").trim()
                    if (stripSdh) combined = combined.replace(sdhRegex, "").trim()
                    if (combined.isNotEmpty()) {
                        cues += DualSubCue(startMs, endMs, combined)
                    }
                }
            }
            idx++
        }
        return cues
    }

    fun findActiveText(cues: List<DualSubCue>, positionMs: Long): String? {
        if (cues.isEmpty()) return null
        return cues.firstOrNull { positionMs in it.startMs..it.endMs }?.text
    }

    private fun parseTimestampMs(raw: String): Long? {
        val match = timeRegex.find(raw) ?: return null
        val h = match.groupValues[1].trimEnd(':').toLongOrNull() ?: 0L
        val m = match.groupValues[2].toLongOrNull() ?: 0L
        val s = match.groupValues[3].toLongOrNull() ?: 0L
        val ms = match.groupValues[4].toLongOrNull() ?: 0L
        return ((h * 3600L) + (m * 60L) + s) * 1000L + ms
    }
}
