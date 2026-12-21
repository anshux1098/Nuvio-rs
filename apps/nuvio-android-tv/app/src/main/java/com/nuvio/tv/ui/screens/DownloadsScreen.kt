package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.formatBytes
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun DownloadsScreen(app: NuvioAppState) {
    val snapshot by app.downloads.collectAsState()
    var freeSpace by remember { mutableStateOf("") }
    var confirmDeleteId by remember { mutableStateOf<String?>(null) }
    val samples = remember { mutableStateMapOf<String, Pair<Long, Long>>() }
    val speedBps = remember { mutableStateMapOf<String, Long>() }

    LaunchedEffect(snapshot.items) {
        val now = System.currentTimeMillis()
        snapshot.items.forEach { rec ->
            if (rec.status == "downloading") {
                val prev = samples[rec.id]
                if (prev != null && now - prev.second >= 400L) {
                    val deltaBytes = (rec.bytesDownloaded - prev.first).coerceAtLeast(0L)
                    val deltaMs = (now - prev.second).coerceAtLeast(1L)
                    speedBps[rec.id] = (deltaBytes * 1000L) / deltaMs
                    samples[rec.id] = rec.bytesDownloaded to now
                } else if (prev == null) {
                    samples[rec.id] = rec.bytesDownloaded to now
                }
            } else {
                samples.remove(rec.id)
                speedBps.remove(rec.id)
            }
        }
    }

    LaunchedEffect(snapshot.downloadsDir, snapshot.totalDiskBytes) {
        freeSpace = if (snapshot.downloadsDir.isNotBlank()) {
            withContext(Dispatchers.IO) { app.getFreeSpaceLabel(snapshot.downloadsDir) }
        } else ""
    }

    val activeCount = snapshot.items.count { it.status == "downloading" || it.status == "queued" }
    val pausedOrFailedCount = snapshot.items.count { it.status == "paused" || it.status == "failed" }
    val completedCount = snapshot.items.count { it.status == "completed" }
    val totalExpected = snapshot.items.sumOf { it.totalBytes ?: it.bytesDownloaded }
    val storageFrac = if (totalExpected > 0L) (snapshot.totalDiskBytes.toFloat() / totalExpected.coerceAtLeast(snapshot.totalDiskBytes).toFloat()).coerceIn(0f, 1f) else 0f

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column {
                Text("Offline Downloads", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
                Text(
                    text = "Used: ${formatBytes(snapshot.totalDiskBytes).ifBlank { "0 MB" }} • $freeSpace",
                    fontSize = 13.sp,
                    color = NuvioColors.TextSecondary,
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (activeCount > 0) {
                    TvActionButton(
                        text = "Pause All ($activeCount)",
                        onClick = { app.pauseAllDownloads() },
                    )
                }
                if (pausedOrFailedCount > 0) {
                    TvActionButton(
                        text = "Resume All ($pausedOrFailedCount)",
                        onClick = { app.resumeAllDownloads() },
                    )
                }
                if (completedCount > 0) {
                    TvActionButton(
                        text = "Clear Completed",
                        danger = true,
                        onClick = { app.clearCompletedDownloads() },
                    )
                }
                TvActionButton(
                    text = "Refresh",
                    leadingIcon = { Icon(Icons.Default.Refresh, null) },
                    onClick = { app.scope.launch { app.refreshDownloads() } },
                )
            }
        }

        if (snapshot.items.isNotEmpty()) {
            LinearProgressIndicator(
                progress = { storageFrac.coerceAtLeast(if (snapshot.totalDiskBytes > 0L) 0.04f else 0f) },
                modifier = Modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
                color = NuvioColors.Accent,
                trackColor = NuvioColors.BgElevated,
            )
        }

        if (snapshot.items.isEmpty()) {
            Text(
                text = "No offline downloads yet. Open any title and select Save Offline on a stream.",
                color = NuvioColors.TextSecondary,
                fontSize = 15.sp,
            )
        } else {
            LazyColumn(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                contentPadding = PaddingValues(bottom = 32.dp),
            ) {
                items(snapshot.items.distinctBy { it.id }, key = { it.id }) { item ->
                    val pct = item.totalBytes?.takeIf { it > 0 }?.let { (item.bytesDownloaded.toFloat() / it.toFloat()).coerceIn(0f, 1f) }
                        ?: if (item.status == "completed") 1f else 0f

                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(NuvioColors.BgCard)
                            .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(12.dp))
                            .padding(16.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            val epLabel = if (item.seasonNumber != null && item.episodeNumber != null) {
                                " • S${item.seasonNumber}E${item.episodeNumber}"
                            } else ""
                            Text(
                                text = "${item.title}$epLabel",
                                fontSize = 16.sp,
                                fontWeight = FontWeight.Bold,
                                color = NuvioColors.TextPrimary,
                            )
                            val bps = speedBps[item.id] ?: 0L
                            val speedLabel = if (item.status == "downloading" && bps > 0L) " • ${formatBytes(bps)}/s" else ""
                            val etaLabel = if (item.status == "downloading" && bps > 1024L && item.totalBytes != null && item.totalBytes > item.bytesDownloaded) {
                                val secs = ((item.totalBytes - item.bytesDownloaded) / bps).coerceAtLeast(1L)
                                if (secs < 60L) " • ${secs}s left" else " • ${secs / 60L}m ${secs % 60L}s left"
                            } else ""
                            Text(
                                text = "${item.status.uppercase()} • ${formatBytes(item.bytesDownloaded)}${item.totalBytes?.let { " / ${formatBytes(it)}" }.orEmpty()}$speedLabel$etaLabel",
                                fontSize = 12.sp,
                                color = if (item.status == "failed") NuvioColors.Danger else NuvioColors.Accent,
                            )
                            if (!item.error.isNullOrBlank()) {
                                Text(text = item.error, fontSize = 12.sp, color = NuvioColors.Danger)
                            }
                            LinearProgressIndicator(
                                progress = { pct },
                                modifier = Modifier.fillMaxWidth().height(5.dp).clip(RoundedCornerShape(3.dp)),
                                color = if (item.status == "completed") NuvioColors.Success else NuvioColors.Accent,
                                trackColor = NuvioColors.BgElevated,
                            )
                        }

                        if (item.status == "completed") {
                            TvActionButton(
                                text = "Play Offline",
                                primary = true,
                                leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                                onClick = { app.playOfflineDownload(item) },
                            )
                        } else if (item.status == "downloading" || item.status == "queued") {
                            TvActionButton(
                                text = "Pause",
                                leadingIcon = { Icon(Icons.Default.Pause, null) },
                                onClick = { app.pauseDownload(item.id) },
                            )
                        } else {
                            TvActionButton(
                                text = if (item.status == "failed") "Retry" else "Resume",
                                primary = true,
                                leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                                onClick = { app.resumeDownload(item.id) },
                            )
                        }
                        if (confirmDeleteId == item.id) {
                            TvActionButton(
                                text = "Confirm",
                                danger = true,
                                onClick = {
                                    confirmDeleteId = null
                                    app.removeDownload(item.id)
                                },
                            )
                            TvActionButton(
                                text = "Cancel",
                                onClick = { confirmDeleteId = null },
                            )
                        } else {
                            TvActionButton(
                                text = "Delete",
                                danger = true,
                                leadingIcon = { Icon(Icons.Default.Delete, null) },
                                onClick = { confirmDeleteId = item.id },
                            )
                        }
                    }
                }
            }
        }
    }
}
