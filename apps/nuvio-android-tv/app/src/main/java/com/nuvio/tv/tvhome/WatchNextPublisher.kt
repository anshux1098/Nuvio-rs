package com.nuvio.tv.tvhome

import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.BaseColumns
import com.nuvio.tv.model.WatchProgressEntry

/**
 * Lightweight Android TV Home "Play Next" publisher using pure Android framework
 * ContentValues against the Watch Next provider URI (no extra Gradle dependencies).
 * All provider operations are wrapped in runCatching so non-TV devices and launchers
 * that reject writes safely no-op.
 */
object WatchNextPublisher {
    private val WATCH_NEXT_CONTENT_URI: Uri =
        Uri.parse("content://android.media.tv/watch_next_program")

    private const val MAX_ITEMS = 8

    // Standard Android TV WatchNextPrograms contract column names and enum values.
    private const val COL_PACKAGE_NAME = "package_name"
    private const val COL_INTERNAL_PROVIDER_ID = "internal_provider_id"
    private const val COL_TYPE = "type"
    private const val COL_WATCH_NEXT_TYPE = "watch_next_type"
    private const val COL_TITLE = "title"
    private const val COL_EPISODE_TITLE = "episode_title"
    private const val COL_SEASON_DISPLAY_NUMBER = "season_display_number"
    private const val COL_EPISODE_DISPLAY_NUMBER = "episode_display_number"
    private const val COL_POSTER_ART_URI = "poster_art_uri"
    private const val COL_THUMBNAIL_URI = "thumbnail_uri"
    private const val COL_DURATION_MILLIS = "duration_millis"
    private const val COL_LAST_PLAYBACK_POSITION_MILLIS = "last_playback_position_millis"
    private const val COL_LAST_ENGAGEMENT_TIME_UTC_MILLIS = "last_engagement_time_utc_millis"
    private const val COL_INTENT_URI = "intent_uri"
    private const val COL_BROWSABLE = "browsable"
    private const val COL_SEARCHABLE = "searchable"

    private const val TYPE_MOVIE = 0
    private const val TYPE_TV_EPISODE = 3
    private const val WATCH_NEXT_TYPE_CONTINUE = 0

    fun syncContinueWatching(context: Context, entries: List<WatchProgressEntry>) {
        runCatching {
            val resolver = context.contentResolver
            val pkg = context.packageName
            val desired = entries
                .filter { !it.isCompleted && it.title.isNotBlank() }
                .take(MAX_ITEMS)

            val existing = HashMap<String, Long>()
            val projection = arrayOf(BaseColumns._ID, COL_INTERNAL_PROVIDER_ID)
            val cursor = resolver.query(
                WATCH_NEXT_CONTENT_URI,
                projection,
                "$COL_PACKAGE_NAME = ?",
                arrayOf(pkg),
                null,
            )
            cursor?.use { c ->
                val idIdx = c.getColumnIndex(BaseColumns._ID)
                val providerIdx = c.getColumnIndex(COL_INTERNAL_PROVIDER_ID)
                if (idIdx >= 0 && providerIdx >= 0) {
                    while (c.moveToNext()) {
                        val rowId = c.getLong(idIdx)
                        val providerId = c.getString(providerIdx)
                        if (!providerId.isNullOrBlank()) {
                            existing[providerId] = rowId
                        }
                    }
                }
            }

            val desiredIds = desired.map { providerIdFor(it) }.toSet()

            // Remove stale entries no longer in the top Continue Watching list.
            existing.forEach { (providerId, rowId) ->
                if (providerId !in desiredIds) {
                    runCatching {
                        resolver.delete(
                            ContentUris.withAppendedId(WATCH_NEXT_CONTENT_URI, rowId),
                            null,
                            null,
                        )
                    }
                }
            }

            val launchIntentUri = runCatching {
                (context.packageManager.getLaunchIntentForPackage(pkg)
                    ?: Intent(Intent.ACTION_MAIN)
                        .addCategory(Intent.CATEGORY_LEANBACK_LAUNCHER)
                        .setPackage(pkg))
                    .toUri(Intent.URI_INTENT_SCHEME)
            }.getOrNull()

            val nowMs = System.currentTimeMillis()
            desired.forEach { entry ->
                val providerId = providerIdFor(entry)
                val values = buildContentValues(entry, pkg, providerId, launchIntentUri, nowMs)
                val existingRowId = existing[providerId]
                runCatching {
                    if (existingRowId != null) {
                        resolver.update(
                            ContentUris.withAppendedId(WATCH_NEXT_CONTENT_URI, existingRowId),
                            values,
                            null,
                            null,
                        )
                    } else {
                        resolver.insert(WATCH_NEXT_CONTENT_URI, values)
                    }
                }
            }
        }
    }

    private fun providerIdFor(entry: WatchProgressEntry): String =
        entry.progressKey.ifBlank { entry.contentId }

    private fun buildContentValues(
        entry: WatchProgressEntry,
        packageName: String,
        providerId: String,
        launchIntentUri: String?,
        fallbackNowMs: Long,
    ): ContentValues {
        val isEpisode = entry.contentType.equals("series", ignoreCase = true) ||
            entry.seasonNumber != null ||
            entry.episodeNumber != null
        val artUri = entry.backdrop?.takeIf { it.isNotBlank() }
            ?: entry.poster?.takeIf { it.isNotBlank() }

        return ContentValues().apply {
            put(COL_PACKAGE_NAME, packageName)
            put(COL_INTERNAL_PROVIDER_ID, providerId)
            put(COL_TYPE, if (isEpisode) TYPE_TV_EPISODE else TYPE_MOVIE)
            put(COL_WATCH_NEXT_TYPE, WATCH_NEXT_TYPE_CONTINUE)
            put(COL_TITLE, entry.title)
            entry.episodeTitle?.takeIf { it.isNotBlank() }?.let { put(COL_EPISODE_TITLE, it) }
            entry.seasonNumber?.let { put(COL_SEASON_DISPLAY_NUMBER, it.toString()) }
            entry.episodeNumber?.let { put(COL_EPISODE_DISPLAY_NUMBER, it.toString()) }
            artUri?.let {
                put(COL_POSTER_ART_URI, it)
                put(COL_THUMBNAIL_URI, it)
            }
            if (entry.durationMs > 0L) {
                put(COL_DURATION_MILLIS, entry.durationMs)
            }
            put(COL_LAST_PLAYBACK_POSITION_MILLIS, entry.positionMs.coerceAtLeast(0L))
            put(
                COL_LAST_ENGAGEMENT_TIME_UTC_MILLIS,
                entry.lastUpdatedEpochMs.takeIf { it > 0L } ?: fallbackNowMs,
            )
            launchIntentUri?.let { put(COL_INTENT_URI, it) }
            put(COL_BROWSABLE, 1)
            put(COL_SEARCHABLE, 1)
        }
    }
}
