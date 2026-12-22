package com.nuvio.tv.ui.screens

import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Bookmark
import androidx.compose.material.icons.filled.BookmarkBorder
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Movie
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.*
import coil3.compose.AsyncImage
import com.nuvio.tv.model.StreamItem
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.components.formatBytes
import com.nuvio.tv.ui.theme.NuvioColors

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun DetailScreen(app: NuvioAppState) {
    val context = LocalContext.current
    val stateNullable by app.detail.collectAsState()
    val state = stateNullable ?: return
    val library by app.libraryItems.collectAsState()
    val watchedKeys by app.watchedKeys.collectAsState()
    val settings by app.settings.collectAsState()

    val meta = state.meta
    val resolvingInstant by app.resolvingInstantPlay.collectAsState()
    var showInfoDialog by remember { mutableStateOf(false) }
    var instantCurtainDismissed by remember { mutableStateOf(false) }
    var streamFilter by remember { mutableStateOf("all") }
    val inLibrary = remember(library, state.id, state.mediaType) {
        library.any { it.contentId == state.id && it.contentType == state.mediaType }
    }
    val seasons = remember(meta?.videos) {
        meta?.videos.orEmpty().mapNotNull { it.season }.distinct().sorted()
    }
    val seasonEpisodes = remember(meta?.videos, state.selectedSeason) {
        meta?.videos.orEmpty()
            .filter { state.selectedSeason == null || it.season == state.selectedSeason }
            .sortedBy { it.episode ?: 0 }
    }
    val isHeroWatched = remember(meta, state.activeVideoId, watchedKeys) {
        if (meta == null) false
        else if (meta.videos.isEmpty()) {
            meta.id in watchedKeys || (meta.imdbId != null && meta.imdbId in watchedKeys)
        } else {
            val activeEp = state.activeVideoId?.let { vid -> meta.videos.firstOrNull { it.id == vid } }
            if (activeEp?.season != null && activeEp.episode != null) {
                "${meta.id}_s${activeEp.season}e${activeEp.episode}" in watchedKeys || activeEp.id in watchedKeys
            } else {
                watchedKeys.any { it == meta.id || it.startsWith("${meta.id}_s") }
            }
        }
    }
    val allSeasonWatched = remember(meta, seasonEpisodes, watchedKeys) {
        meta != null && seasonEpisodes.isNotEmpty() && seasonEpisodes.all { ep ->
            (ep.season != null && ep.episode != null && "${meta.id}_s${ep.season}e${ep.episode}" in watchedKeys) ||
                ep.id in watchedKeys
        }
    }

    val flattenedStreams = remember(state.streamGroups) {
        state.streamGroups.flatMap { grp -> grp.streams.map { grp.addonName to it } }
    }
    val filteredStreams = remember(flattenedStreams, streamFilter) {
        when (streamFilter) {
            "4k" -> flattenedStreams.filter { (_, s) ->
                val res = s.score?.resolution?.lowercase().orEmpty()
                val text = "${s.displayTitle()} ${s.detailLine()}".lowercase()
                res == "2160p" || res == "4k" || "2160p" in text || "4k" in text || "uhd" in text
            }
            "1080p" -> flattenedStreams.filter { (_, s) ->
                val res = s.score?.resolution?.lowercase().orEmpty()
                val text = "${s.displayTitle()} ${s.detailLine()}".lowercase()
                res == "1080p" || "1080p" in text
            }
            "cached" -> flattenedStreams.filter { (_, s) -> s.score?.isCached == true }
            "direct" -> flattenedStreams.filter { (_, s) ->
                val u = s.url?.lowercase().orEmpty()
                s.score?.isDirect == true || u.startsWith("http://") || u.startsWith("https://")
            }
            else -> flattenedStreams
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot),
        contentPadding = PaddingValues(bottom = 44.dp),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        item(key = "hero_detail") {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(340.dp)
                    .background(NuvioColors.BgSurface),
            ) {
                val bgUrl = app.rust.resolveProxiedImageUrl(meta?.background ?: meta?.poster ?: state.initialPoster)
                if (!bgUrl.isNullOrBlank()) {
                    AsyncImage(
                        model = bgUrl,
                        contentDescription = meta?.name ?: state.initialTitle,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.horizontalGradient(
                                0.0f to NuvioColors.BgRoot,
                                0.6f to NuvioColors.BgRoot.copy(alpha = 0.78f),
                                1.0f to NuvioColors.BgRoot.copy(alpha = 0.35f),
                            )
                        )
                )
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.verticalGradient(
                                0.4f to Color.Transparent,
                                1.0f to NuvioColors.BgRoot,
                            )
                        )
                )

                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(horizontal = 28.dp, vertical = 22.dp),
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    Column(
                        modifier = Modifier.widthIn(max = 680.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        val logoUrl = app.rust.resolveProxiedImageUrl(meta?.logo)
                        if (!logoUrl.isNullOrBlank()) {
                            AsyncImage(
                                model = logoUrl,
                                contentDescription = meta?.name ?: state.initialTitle,
                                contentScale = ContentScale.Fit,
                                modifier = Modifier.heightIn(max = 68.dp).widthIn(max = 340.dp),
                            )
                        } else {
                            Text(
                                text = meta?.name ?: state.initialTitle,
                                fontSize = 34.sp,
                                fontWeight = FontWeight.Bold,
                                color = NuvioColors.TextPrimary,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        val infoLine = listOfNotNull(
                            meta?.releaseInfo,
                            meta?.runtime,
                            meta?.imdbRating?.let { "IMDb ★ $it" },
                            meta?.genres?.take(3)?.joinToString(", ")?.takeIf { it.isNotBlank() },
                        ).joinToString(" • ")
                        if (infoLine.isNotBlank()) {
                            Text(text = infoLine, fontSize = 13.sp, color = NuvioColors.Accent)
                        }
                        meta?.description?.takeIf { it.isNotBlank() }?.let { desc ->
                            Text(
                                text = desc,
                                fontSize = 14.sp,
                                color = NuvioColors.TextSecondary,
                                maxLines = 3,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(
                            modifier = Modifier.padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            TvActionButton(
                                text = if (meta?.type == "series") "Play Episode" else "Play Best Stream",
                                primary = true,
                                leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                                onClick = {
                                    instantCurtainDismissed = false
                                    app.playAutoSelectedFromDetail()
                                },
                            )
                            if (meta != null) {
                                TvActionButton(
                                    text = "Info",
                                    onClick = { showInfoDialog = true },
                                )
                                TvActionButton(
                                    text = if (inLibrary) "In Library" else "Add to Library",
                                    leadingIcon = {
                                        Icon(if (inLibrary) Icons.Default.Bookmark else Icons.Default.BookmarkBorder, null)
                                    },
                                    onClick = { app.toggleLibraryForMeta(meta) },
                                )
                                TvActionButton(
                                    text = if (isHeroWatched) "✓ Watched" else "Mark Watched",
                                    onClick = {
                                        app.toggleWatchedForMeta(meta, isHeroWatched, state.activeVideoId)
                                    },
                                )
                                val firstTrailer = meta.trailers.firstOrNull { it.key.isNotBlank() }
                                if (firstTrailer != null) {
                                    TvActionButton(
                                        text = "Trailer",
                                        leadingIcon = { Icon(Icons.Default.Movie, null) },
                                        onClick = {
                                            val ytUri = Uri.parse("https://www.youtube.com/watch?v=${firstTrailer.key}")
                                            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, ytUri)) }
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        if (state.loadingMeta) {
            item {
                Row(
                    modifier = Modifier.padding(horizontal = 28.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(18.dp),
                        strokeWidth = 2.dp,
                        color = NuvioColors.Accent,
                    )
                    Text(
                        text = "Loading metadata...",
                        color = NuvioColors.TextSecondary,
                        fontSize = 14.sp,
                    )
                }
            }
        }

        if (state.error != null) {
            item {
                Text(
                    text = state.error,
                    color = NuvioColors.Danger,
                    modifier = Modifier.padding(horizontal = 28.dp),
                )
            }
        }

        if (seasons.isNotEmpty()) {
            item(key = "seasons_bar") {
                Column(
                    modifier = Modifier.padding(horizontal = 28.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Episodes", fontSize = 20.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
                        if (meta != null && seasonEpisodes.isNotEmpty()) {
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                TvActionButton(
                                    text = if (allSeasonWatched) "✓ Season Watched" else "Mark Season Watched",
                                    onClick = { app.toggleWatchedForSeason(meta, seasonEpisodes, !allSeasonWatched) },
                                )
                                TvActionButton(
                                    text = "Download Season",
                                    leadingIcon = { Icon(Icons.Default.Download, null) },
                                    onClick = { app.downloadSeason(meta, seasonEpisodes) },
                                )
                            }
                        }
                    }
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        items(seasons) { s ->
                            TvChip(
                                label = if (s == 0) "Specials" else "Season $s",
                                selected = state.selectedSeason == s,
                                onClick = { app.selectSeason(s) },
                            )
                        }
                    }
                }
            }

            item(key = "episodes_row") {
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 28.dp),
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    items(seasonEpisodes.distinctBy { it.id }, key = { it.id }) { ep ->
                        val isSelected = ep.id == state.activeVideoId
                        val epWatched = ep.id in watchedKeys
                        val hideSpoiler = settings.blurUnwatchedEpisodes && !epWatched
                        Surface(
                            onClick = {
                                if (meta != null) app.loadStreamsAndSubtitles(meta.type, ep.id)
                            },
                            modifier = Modifier.width(260.dp),
                            shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(12.dp)),
                            colors = ClickableSurfaceDefaults.colors(
                                containerColor = if (isSelected) NuvioColors.BgElevated else NuvioColors.BgCard,
                                focusedContainerColor = NuvioColors.BgElevated,
                            ),
                            border = ClickableSurfaceDefaults.border(
                                border = androidx.tv.material3.Border(
                                    androidx.compose.foundation.BorderStroke(
                                        1.5.dp,
                                        if (isSelected) NuvioColors.Accent else NuvioColors.BorderSubtle,
                                    )
                                ),
                                focusedBorder = androidx.tv.material3.Border(
                                    androidx.compose.foundation.BorderStroke(2.5.dp, NuvioColors.Accent)
                                ),
                            ),
                            scale = ClickableSurfaceDefaults.scale(focusedScale = 1.04f),
                        ) {
                            Column {
                                Box(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .aspectRatio(16f / 9f)
                                        .background(NuvioColors.BgSurface),
                                ) {
                                    val thumb = app.rust.resolveProxiedImageUrl(ep.thumbnail ?: meta?.background)
                                    if (!thumb.isNullOrBlank()) {
                                        AsyncImage(
                                            model = thumb,
                                            contentDescription = ep.title,
                                            contentScale = ContentScale.Crop,
                                            modifier = Modifier
                                                .fillMaxSize()
                                                .then(
                                                    if (hideSpoiler && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                                                        Modifier.blur(14.dp)
                                                    } else Modifier
                                                ),
                                        )
                                    }
                                    if (hideSpoiler && Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
                                        Box(
                                            modifier = Modifier
                                                .fillMaxSize()
                                                .background(Color(0xF20B0D12)),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Text(
                                                text = "SPOILER HIDDEN",
                                                color = NuvioColors.TextSecondary,
                                                fontSize = 11.sp,
                                                fontWeight = FontWeight.Bold,
                                            )
                                        }
                                    }
                                    Box(
                                        modifier = Modifier
                                            .align(Alignment.TopStart)
                                            .padding(8.dp)
                                            .clip(RoundedCornerShape(6.dp))
                                            .background(Color.Black.copy(alpha = 0.78f))
                                            .padding(horizontal = 7.dp, vertical = 3.dp),
                                    ) {
                                        Text(
                                            text = "S${ep.season ?: 0}E${ep.episode ?: 0}",
                                            color = NuvioColors.Accent,
                                            fontSize = 11.sp,
                                            fontWeight = FontWeight.Bold,
                                        )
                                    }
                                    if (epWatched) {
                                        Box(
                                            modifier = Modifier
                                                .align(Alignment.TopEnd)
                                                .padding(8.dp)
                                                .clip(RoundedCornerShape(6.dp))
                                                .background(NuvioColors.Success)
                                                .padding(horizontal = 6.dp, vertical = 2.dp),
                                        ) {
                                            Text("WATCHED", color = Color.Black, fontSize = 9.sp, fontWeight = FontWeight.Bold)
                                        }
                                    }
                                }
                                Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    Text(
                                        text = ep.title.ifBlank { "Episode ${ep.episode ?: ""}" },
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.SemiBold,
                                        color = NuvioColors.TextPrimary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        text = if (hideSpoiler) "Spoiler hidden (Unwatched)" else ep.overview.orEmpty(),
                                        fontSize = 12.sp,
                                        color = NuvioColors.TextSecondary,
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }

        item(key = "streams_header") {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 28.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = if (state.loadingStreams) "Streams (Resolving addons...)" else "Available Streams (${filteredStreams.size} / ${flattenedStreams.size})",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = NuvioColors.TextPrimary,
                    )
                    if (state.subtitles.isNotEmpty()) {
                        val totalSubs = state.subtitles.sumOf { it.subtitles.size }
                        Text(
                            text = "$totalSubs external subtitles indexed",
                            fontSize = 12.sp,
                            color = NuvioColors.Accent,
                        )
                    }
                }
                if (flattenedStreams.isNotEmpty()) {
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        item { TvChip("All", streamFilter == "all", { streamFilter = "all" }) }
                        item { TvChip("4K", streamFilter == "4k", { streamFilter = "4k" }) }
                        item { TvChip("1080p", streamFilter == "1080p", { streamFilter = "1080p" }) }
                        item { TvChip("Cached", streamFilter == "cached", { streamFilter = "cached" }) }
                        item { TvChip("Direct", streamFilter == "direct", { streamFilter = "direct" }) }
                    }
                }
            }
        }

        if (filteredStreams.isEmpty() && !state.loadingStreams) {
            item {
                Text(
                    text = if (flattenedStreams.isEmpty()) {
                        "No streams returned by enabled addons for this selection."
                    } else {
                        "No streams match the selected filter."
                    },
                    color = NuvioColors.TextSecondary,
                    modifier = Modifier.padding(horizontal = 28.dp),
                )
            }
        }

        items(filteredStreams.size, key = { idx -> "stream_${streamFilter}_$idx" }) { idx ->
            val (addonName, stream) = filteredStreams[idx]
            val isEpisodic = !meta?.videos.isNullOrEmpty()
            val packKind = if (isEpisodic && meta != null) {
                val (lastHash, lastBinge) = app.getLastPackHint(meta.id)
                val streamHash = stream.infoHash?.trim()?.lowercase().orEmpty()
                val streamBinge = stream.behaviorHints?.bingeGroup?.trim().orEmpty()
                val text = "${stream.displayTitle()} ${stream.detailLine()} ${stream.behaviorHints?.filename.orEmpty()}"
                when {
                    (lastHash.isNotEmpty() && streamHash == lastHash) ||
                        (lastBinge.isNotEmpty() && streamBinge == lastBinge) -> "instant_pack"
                    (streamHash.isNotEmpty() && stream.fileIdx != null) ||
                        Regex("""\b(s\d{1,2}(?!\s*e\d{1,3})\b|season\s*\d{1,2}|complete\s*(?:series|season|collection)|batch|pack)\b""", RegexOption.IGNORE_CASE).containsMatchIn(text) -> "pack"
                    else -> null
                }
            } else null
            StreamRowCard(
                addonName = addonName,
                stream = stream,
                packKind = packKind,
                onPlay = { app.playStreamFromDetail(stream) },
                onDownload = {
                    val targetMeta = meta ?: return@StreamRowCard
                    val vid = state.activeVideoId ?: targetMeta.id
                    app.startOfflineDownload(stream, targetMeta, vid)
                },
            )
        }

        if (state.related.isNotEmpty()) {
            item(key = "related_section") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "More Like This",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = NuvioColors.TextPrimary,
                        modifier = Modifier.padding(horizontal = 28.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 28.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        items(state.related.distinctBy { "${it.type}:${it.id}" }, key = { "${it.type}:${it.id}" }) { rel ->
                            TvPosterCard(
                                title = rel.name,
                                subtitle = listOfNotNull(rel.releaseInfo, rel.imdbRating?.let { "★ $it" }).joinToString(" • "),
                                imageUrl = app.rust.resolveProxiedImageUrl(rel.poster),
                                onClick = { app.openDetail(rel.type, rel.id, rel.name, rel.poster) },
                            )
                        }
                    }
                }
            }
        }
    }

    if (resolvingInstant && settings.instantPlayMode && !instantCurtainDismissed && meta != null) {
        Dialog(onDismissRequest = { instantCurtainDismissed = true }) {
            Column(
                modifier = Modifier
                    .width(520.dp)
                    .clip(RoundedCornerShape(22.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(22.dp))
                    .padding(28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Text(meta.name, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = Color.White)
                Text("Resolving best stream...", fontSize = 14.sp, color = NuvioColors.TextSecondary)
                TvActionButton(
                    text = "Choose Source Manually",
                    onClick = { instantCurtainDismissed = true },
                )
            }
        }
    }

    if (showInfoDialog && meta != null) {
        Dialog(onDismissRequest = { showInfoDialog = false }) {
            Column(
                modifier = Modifier
                    .width(680.dp)
                    .clip(RoundedCornerShape(22.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(22.dp))
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(meta.name, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    TvActionButton("Close", primary = true, onClick = { showInfoDialog = false })
                }
                if (!meta.description.isNullOrBlank()) {
                    Text(meta.description, fontSize = 14.sp, color = NuvioColors.TextSecondary)
                }
                if (meta.director.isNotEmpty()) {
                    Text("Director: ${meta.director.joinToString(", ")}", fontSize = 13.sp, color = Color.White)
                }
                if (meta.cast.isNotEmpty()) {
                    Text("Cast", fontSize = 15.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        itemsIndexed(meta.cast.take(10), key = { idx, c -> "${idx}_${c.name}_${c.role.orEmpty()}" }) { _, c ->
                            Column(
                                modifier = Modifier
                                    .width(120.dp)
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(NuvioColors.BgCard)
                                    .padding(10.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                Text(c.name, fontSize = 12.sp, fontWeight = FontWeight.Bold, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                c.role?.let { Text(it, fontSize = 11.sp, color = NuvioColors.TextSecondary, maxLines = 1, overflow = TextOverflow.Ellipsis) }
                            }
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
private fun StreamRowCard(
    addonName: String,
    stream: StreamItem,
    packKind: String? = null,
    onPlay: () -> Unit,
    onDownload: () -> Unit,
) {
    val badges = buildList {
        if (packKind == "instant_pack") add("⚡ INSTANT PACK")
        else if (packKind == "pack") add("PACK")
        stream.score?.resolution?.let { add(it) }
        if (stream.score?.isCached == true) add("CACHED")
        if (stream.score?.isP2p == true || !stream.infoHash.isNullOrBlank()) add("P2P")
        stream.score?.badges?.take(4)?.forEach { b -> if (b !in this) add(b) }
        val sizeStr = formatBytes(stream.score?.sizeBytes ?: stream.behaviorHints?.videoSize)
        if (sizeStr.isNotBlank()) add(sizeStr)
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 28.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(NuvioColors.BgCard)
            .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(12.dp))
            .padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(text = addonName, color = NuvioColors.Accent, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                badges.forEach { badge ->
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(4.dp))
                            .background(NuvioColors.BgElevated)
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(text = badge, color = NuvioColors.TextPrimary, fontSize = 10.sp, fontWeight = FontWeight.SemiBold)
                    }
                }
            }
            Text(
                text = stream.displayTitle(),
                color = NuvioColors.TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            val detailLine = stream.detailLine()
            if (detailLine.isNotBlank()) {
                Text(
                    text = detailLine,
                    color = NuvioColors.TextSecondary,
                    fontSize = 12.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        TvActionButton(
            text = "Play",
            primary = true,
            leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
            onClick = onPlay,
        )
        if (!stream.url.isNullOrBlank() || !stream.infoHash.isNullOrBlank()) {
            TvActionButton(
                text = "Save Offline",
                leadingIcon = { Icon(Icons.Default.Download, null) },
                onClick = onDownload,
            )
        }
    }
}
