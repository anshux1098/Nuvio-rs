package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import com.nuvio.tv.model.CalendarEpisodeItem
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.launch
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter

@Composable
fun CalendarScreen(app: NuvioAppState) {
    val episodes by app.calendarEpisodes.collectAsState()
    val zone = remember { ZoneId.systemDefault() }
    val today = remember(zone) { LocalDate.now(zone) }
    val dateFmt = remember { DateTimeFormatter.ofPattern("EEE, MMM d") }

    val grouped = remember(episodes, today, zone) {
        val todayList = mutableListOf<CalendarEpisodeItem>()
        val upcomingList = mutableListOf<CalendarEpisodeItem>()
        val recentList = mutableListOf<CalendarEpisodeItem>()

        episodes.forEach { ep ->
            val date = Instant.ofEpochMilli(ep.releasedEpochMs).atZone(zone).toLocalDate()
            when {
                date.isEqual(today) -> todayList += ep
                date.isAfter(today) -> upcomingList += ep
                else -> recentList += ep
            }
        }
        listOf(
            "Today" to todayList.sortedBy { it.releasedEpochMs },
            "Upcoming" to upcomingList.sortedBy { it.releasedEpochMs },
            "Recently Released" to recentList.sortedByDescending { it.releasedEpochMs },
        ).filter { it.second.isNotEmpty() }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
        contentPadding = PaddingValues(bottom = 32.dp),
    ) {
        item {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Release Calendar", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
                TvActionButton(
                    text = "Refresh Schedule",
                    onClick = { app.scope.launch { app.loadCalendar() } },
                )
            }
        }

        if (grouped.isEmpty()) {
            item {
                Text(
                    text = "Save series to your Library to track Today, Upcoming, and Recently Released episodes.",
                    color = NuvioColors.TextSecondary,
                    fontSize = 15.sp,
                )
            }
        }

        grouped.forEach { (bucketTitle, list) ->
            item(key = "header_$bucketTitle") {
                Text(
                    text = bucketTitle,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                    color = NuvioColors.Accent,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
            item(key = "row_$bucketTitle") {
                androidx.compose.foundation.lazy.LazyRow(
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    items(list.distinctBy { it.videoId }, key = { it.videoId }) { ep ->
                        val localDate = Instant.ofEpochMilli(ep.releasedEpochMs).atZone(zone).toLocalDate()
                        TvPosterCard(
                            title = ep.seriesTitle,
                            subtitle = "S${ep.seasonNumber}E${ep.episodeNumber} • ${ep.episodeTitle}",
                            imageUrl = app.rust.resolveProxiedImageUrl(ep.thumbnail ?: ep.seriesPoster),
                            badge = localDate.format(dateFmt),
                            width = 230.dp,
                            aspectRatio = 16f / 9f,
                            onClick = { app.openDetail(ep.contentType, ep.contentId, ep.seriesTitle, ep.seriesPoster) },
                        )
                    }
                }
            }
        }
    }
}
