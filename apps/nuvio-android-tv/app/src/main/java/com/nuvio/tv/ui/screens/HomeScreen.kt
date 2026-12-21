package com.nuvio.tv.ui.screens

import android.content.Intent
import android.net.Uri
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Casino
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import com.nuvio.tv.model.MetaPreview
import com.nuvio.tv.model.WatchProgressEntry
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.abs

private fun ambientTintForId(key: String): Color {
    val palette = listOf(
        Color(0x3D3872B8),
        Color(0x38804CAC),
        Color(0x382C8684),
        Color(0x36A85C40),
        Color(0x3D4862A8),
    )
    return palette[abs(key.hashCode()) % palette.size]
}

@Composable
fun HomeScreen(app: NuvioAppState) {
    val context = LocalContext.current
    val addons by app.addons.collectAsState()
    val homeRows by app.homeCatalogRows.collectAsState()
    val discoveryFeed by app.discoveryFeed.collectAsState()
    val becauseYouWatched by app.becauseYouWatched.collectAsState()
    val surprisePick by app.surpriseModalPick.collectAsState()
    val continueWatching by app.continueWatching.collectAsState()
    val watchedKeys by app.watchedKeys.collectAsState()
    val settings by app.settings.collectAsState()
    val library by app.libraryItems.collectAsState()

    val libraryKeys = remember(library) { library.map { "${it.contentType}:${it.contentId}" }.toSet() }

    val orderedCatalogKeys = remember(addons, homeRows, settings) {
        val hidden = settings.hiddenHomeCatalogs.toSet()
        val order = settings.customHomeCatalogOrder.withIndex().associate { it.value to it.index }
        val allKeys = mutableListOf<Triple<String, String, List<MetaPreview>>>()
        addons.filter { it.addon.enabled }.forEach { addon ->
            val addonName = addon.manifest?.name ?: "Addon"
            addon.homeCatalogs.forEach { cat ->
                val key = "${addon.addon.manifestUrl}|${cat.mediaType}|${cat.catalogId}"
                if (cat.isHomeCatalog && key !in hidden) {
                    val metas = homeRows[key]?.metas.orEmpty()
                    if (metas.isNotEmpty()) {
                        allKeys += Triple(key, "${cat.name} · $addonName", metas)
                    }
                }
            }
        }
        allKeys.sortedBy { order[it.first] ?: Int.MAX_VALUE }
    }

    val heroItems = remember(orderedCatalogKeys) {
        orderedCatalogKeys.flatMap { it.third }.distinctBy { "${it.type}:${it.id}" }.take(5)
    }
    var heroIdx by remember { mutableIntStateOf(0) }
    var pendingFocusPreview by remember { mutableStateOf<MetaPreview?>(null) }
    var focusedPreview by remember { mutableStateOf<MetaPreview?>(null) }
    var quickActionItem by remember { mutableStateOf<MetaPreview?>(null) }
    var cwActionItem by remember { mutableStateOf<WatchProgressEntry?>(null) }
    var homeFilter by remember { mutableStateOf("all") }
    val trailerKeyCache = remember { mutableStateMapOf<String, String?>() }

    val matchesHomeFilter: (String) -> Boolean = remember(homeFilter) {
        { mediaType ->
            when (homeFilter) {
                "movie" -> mediaType.equals("movie", ignoreCase = true)
                "series" -> mediaType.lowercase() in listOf("series", "tv", "anime")
                else -> true
            }
        }
    }
    val filteredCw = remember(continueWatching, matchesHomeFilter) {
        continueWatching.filter { matchesHomeFilter(it.contentType) }
    }
    val filteredCatalogKeys = remember(orderedCatalogKeys, matchesHomeFilter) {
        if (homeFilter == "all") orderedCatalogKeys
        else orderedCatalogKeys.mapNotNull { (key, title, metas) ->
            val kept = metas.filter { matchesHomeFilter(it.type) }
            if (kept.isEmpty()) null else Triple(key, title, kept)
        }
    }

    // Debounce rapid D-pad card sweeps so the hero backdrop doesn't churn on every key tick
    LaunchedEffect(pendingFocusPreview) {
        val next = pendingFocusPreview ?: return@LaunchedEffect
        delay(180L)
        focusedPreview = next
    }

    val activeStageItem = focusedPreview ?: heroItems.getOrNull(heroIdx % heroItems.size.coerceAtLeast(1))
    var previewTrailerKey by remember { mutableStateOf<String?>(null) }
    var previewStageReady by remember { mutableStateOf(false) }

    // Rotate spotlight only while user hasn't focused a specific card
    LaunchedEffect(heroItems.size, focusedPreview) {
        if (heroItems.size > 1 && focusedPreview == null) {
            while (true) {
                delay(11_000L)
                heroIdx = (heroIdx + 1) % heroItems.size
            }
        }
    }

    // Apple TV 2-Stage Dwell Preview Timer (Fast 0.5s/3s vs Cinema 10s/30s vs Off)
    LaunchedEffect(activeStageItem?.id, settings.hoverPreviewMode) {
        previewTrailerKey = null
        previewStageReady = false
        val target = activeStageItem ?: return@LaunchedEffect
        val mode = settings.hoverPreviewMode
        if (mode == "off") {
            previewStageReady = true
            return@LaunchedEffect
        }
        val infoDelay = if (mode == "cinema") 10_000L else 500L
        val trailerDelay = if (mode == "cinema") 30_000L else 3_000L

        delay(infoDelay)
        previewStageReady = true
        val cacheKey = "${target.type}:${target.id}"
        val fetchedKey = if (trailerKeyCache.containsKey(cacheKey)) {
            trailerKeyCache[cacheKey]
        } else {
            val k = runCatching {
                app.rust.fetchMeta(target.type, target.id).meta.trailers.firstOrNull { it.key.isNotBlank() }?.key
            }.getOrNull()
            if (trailerKeyCache.size >= 80) {
                trailerKeyCache.keys.firstOrNull()?.let { trailerKeyCache.remove(it) }
            }
            trailerKeyCache[cacheKey] = k
            k
        }
        if (trailerDelay > infoDelay) {
            delay(trailerDelay - infoDelay)
        }
        previewTrailerKey = fetchedKey
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot),
        contentPadding = PaddingValues(top = 27.dp, bottom = 36.dp),
        verticalArrangement = Arrangement.spacedBy(26.dp),
    ) {
        // Immersive Focused Backdrop + ClearLogo Stage (48dp horizontal TV safe margins)
        if (activeStageItem != null) {
            item(key = "immersive_hero") {
                val glowColor = if (settings.ambientTintEnabled) {
                    ambientTintForId(activeStageItem.id)
                } else {
                    Color.Transparent
                }
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(290.dp)
                        .padding(horizontal = 48.dp)
                        .clip(RoundedCornerShape(22.dp))
                        .background(NuvioColors.BgSurface)
                        .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(22.dp)),
                ) {
                    Crossfade(
                        targetState = activeStageItem,
                        animationSpec = tween(durationMillis = 400),
                        label = "heroCrossfade",
                    ) { stage ->
                        val bgUrl = app.rust.resolveProxiedImageUrl(
                            stage.background ?: stage.landscapePoster ?: stage.poster
                        )
                        Box(modifier = Modifier.fillMaxSize()) {
                            if (!bgUrl.isNullOrBlank()) {
                                AsyncImage(
                                    model = bgUrl,
                                    contentDescription = stage.name,
                                    contentScale = ContentScale.Crop,
                                    modifier = Modifier.fillMaxSize(),
                                )
                            }
                            Box(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .background(
                                        Brush.horizontalGradient(
                                            0.0f to NuvioColors.BgRoot.copy(alpha = 0.96f),
                                            0.52f to NuvioColors.BgRoot.copy(alpha = 0.72f),
                                            1.0f to Color.Transparent,
                                        )
                                    )
                            )
                            if (settings.ambientTintEnabled) {
                                Box(
                                    modifier = Modifier
                                        .fillMaxSize()
                                        .background(
                                            Brush.radialGradient(
                                                colors = listOf(glowColor, Color.Transparent),
                                                radius = 900f,
                                            )
                                        )
                                )
                            }
                        }
                    }

                    Column(
                        modifier = Modifier
                            .align(Alignment.BottomStart)
                            .padding(28.dp)
                            .widthIn(max = 580.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(
                                text = activeStageItem.type.uppercase(),
                                color = Color.White,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Bold,
                            )
                            activeStageItem.releaseInfo?.let {
                                Text("· $it", color = NuvioColors.TextSecondary, fontSize = 12.sp)
                            }
                            activeStageItem.runtime?.let {
                                Text("· $it", color = NuvioColors.TextSecondary, fontSize = 12.sp)
                            }
                            activeStageItem.imdbRating?.let {
                                Text("· ★ $it", color = NuvioColors.AccentWarm, fontSize = 12.sp, fontWeight = FontWeight.Bold)
                            }
                        }

                        val logoUrl = app.rust.resolveProxiedImageUrl(activeStageItem.logo)
                        if (!logoUrl.isNullOrBlank()) {
                            AsyncImage(
                                model = logoUrl,
                                contentDescription = activeStageItem.name,
                                contentScale = ContentScale.Fit,
                                modifier = Modifier.heightIn(max = 62.dp).widthIn(max = 320.dp),
                            )
                        } else {
                            Text(
                                text = activeStageItem.name,
                                fontSize = 34.sp,
                                fontWeight = FontWeight.Bold,
                                color = Color.White,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }

                        Text(
                            text = if (previewStageReady) activeStageItem.description.orEmpty() else "",
                            fontSize = 14.sp,
                            color = NuvioColors.TextSecondary,
                            minLines = 2,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )

                        Row(
                            modifier = Modifier.padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            TvActionButton(
                                text = "Play & Details",
                                primary = true,
                                leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                                onClick = {
                                    app.openDetail(activeStageItem.type, activeStageItem.id, activeStageItem.name, activeStageItem.poster)
                                },
                            )
                            TvActionButton(
                                text = "Surprise Me",
                                leadingIcon = { Icon(Icons.Default.Casino, null) },
                                onClick = { app.openSurpriseMe() },
                            )
                            if (!previewTrailerKey.isNullOrBlank()) {
                                TvActionButton(
                                    text = "Play Trailer",
                                    leadingIcon = { Icon(Icons.Default.Info, null) },
                                    onClick = {
                                        val ytUri = Uri.parse("https://www.youtube.com/watch?v=$previewTrailerKey")
                                        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, ytUri)) }
                                    },
                                )
                            }
                        }
                    }
                }
            }
        }

        // Quick Filter Pills (All · Movies · Series)
        item(key = "home_filter_pills") {
            Row(
                modifier = Modifier.padding(horizontal = 48.dp),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                TvChip("All", homeFilter == "all", { homeFilter = "all" })
                TvChip("Movies", homeFilter == "movie", { homeFilter = "movie" })
                TvChip("Series", homeFilter == "series", { homeFilter = "series" })
            }
        }

        // Continue Watching
        if (filteredCw.isNotEmpty()) {
            item(key = "continue_watching") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "Up Next · Continue Watching",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 48.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(18.dp),
                    ) {
                        items(filteredCw.distinctBy { it.progressKey }, key = { it.progressKey }) { entry ->
                            val sub = buildString {
                                if (entry.seasonNumber != null && entry.episodeNumber != null) {
                                    append("S${entry.seasonNumber}E${entry.episodeNumber}")
                                    if (!entry.episodeTitle.isNullOrBlank()) append(" · ")
                                }
                                if (!entry.episodeTitle.isNullOrBlank()) append(entry.episodeTitle)
                            }.ifBlank { "${entry.progressPercent.toInt()}% watched" }

                            TvPosterCard(
                                title = entry.title,
                                subtitle = sub,
                                imageUrl = app.rust.resolveProxiedImageUrl(entry.backdrop ?: entry.poster),
                                badge = "${entry.progressPercent.toInt()}%",
                                progressFraction = (entry.progressPercent / 100.0).toFloat(),
                                width = 260.dp,
                                aspectRatio = 16f / 9f,
                                onFocused = {
                                    pendingFocusPreview = MetaPreview(
                                        id = entry.contentId,
                                        type = entry.contentType,
                                        name = entry.title,
                                        poster = entry.poster,
                                        background = entry.backdrop,
                                        description = sub,
                                    )
                                },
                                onLongClick = { cwActionItem = entry },
                                onClick = { app.resumeContinueWatching(entry) },
                            )
                        }
                    }
                }
            }
        }

        // Top 10 Today Ranked Shelf
        if (discoveryFeed.topTen.isNotEmpty()) {
            item(key = "top_ten") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "Top 10 Today",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 48.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(18.dp),
                    ) {
                        items(discoveryFeed.topTen.distinctBy { "${it.item.type}:${it.item.id}" }, key = { "t10_${it.item.type}:${it.item.id}" }) { pick ->
                            val m = pick.item
                            TvPosterCard(
                                title = m.name,
                                subtitle = listOfNotNull(m.releaseInfo, m.imdbRating?.let { "★ $it" }).joinToString(" · "),
                                imageUrl = app.rust.resolveProxiedImageUrl(m.poster ?: m.landscapePoster),
                                rank = pick.rank,
                                reasonLabel = pick.reasonLabel,
                                isWatched = "${m.type}:${m.id}" in watchedKeys,
                                onFocused = { pendingFocusPreview = m },
                                onLongClick = { quickActionItem = m },
                                onClick = { app.openDetail(m.type, m.id, m.name, m.poster) },
                            )
                        }
                    }
                }
            }
        }

        // Because You Watched Row (16:9 landscape rhythm)
        becauseYouWatched?.let { (seedTitle, relItems) ->
            item(key = "because_you_watched") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "Because You Watched $seedTitle",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = Color.White,
                        modifier = Modifier.padding(horizontal = 48.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.spacedBy(18.dp),
                    ) {
                        items(relItems.distinctBy { "${it.type}:${it.id}" }.take(18), key = { "byw_${it.type}:${it.id}" }) { m ->
                            TvPosterCard(
                                title = m.name,
                                subtitle = listOfNotNull(m.releaseInfo, m.imdbRating?.let { "★ $it" }).joinToString(" · "),
                                imageUrl = app.rust.resolveProxiedImageUrl(m.landscapePoster ?: m.background ?: m.poster),
                                logoUrl = app.rust.resolveProxiedImageUrl(m.logo),
                                width = 268.dp,
                                aspectRatio = 16f / 9f,
                                onFocused = { pendingFocusPreview = m },
                                onLongClick = { quickActionItem = m },
                                onClick = { app.openDetail(m.type, m.id, m.name, m.poster) },
                            )
                        }
                    }
                }
            }
        }

        // Genius Browse Mood Rows (alternating 16:9 landscape & 2:3 poster rhythm)
        itemsIndexed(discoveryFeed.moodRows.distinctBy { it.id }, key = { _, shelf -> "mood_${shelf.id}" }) { idx, shelf ->
            val landscape = idx % 2 == 0
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(modifier = Modifier.padding(horizontal = 48.dp)) {
                    Text(shelf.title, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Color.White)
                    Text(shelf.subtitle, fontSize = 12.sp, color = NuvioColors.TextSecondary)
                }
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(18.dp),
                ) {
                    items(shelf.items.distinctBy { "${it.type}:${it.id}" }, key = { "${shelf.id}_${it.type}:${it.id}" }) { m ->
                        TvPosterCard(
                            title = m.name,
                            subtitle = listOfNotNull(m.releaseInfo, m.imdbRating?.let { "★ $it" }).joinToString(" · "),
                            imageUrl = app.rust.resolveProxiedImageUrl(
                                if (landscape) m.landscapePoster ?: m.background ?: m.poster else m.poster ?: m.landscapePoster
                            ),
                            logoUrl = if (landscape) app.rust.resolveProxiedImageUrl(m.logo) else null,
                            width = if (landscape) 268.dp else 154.dp,
                            aspectRatio = if (landscape) 16f / 9f else 2f / 3f,
                            isWatched = "${m.type}:${m.id}" in watchedKeys,
                            onFocused = { pendingFocusPreview = m },
                            onLongClick = { quickActionItem = m },
                            onClick = { app.openDetail(m.type, m.id, m.name, m.poster) },
                        )
                    }
                }
            }
        }

        // Addon Catalog Rows
        itemsIndexed(filteredCatalogKeys.distinctBy { it.first }, key = { _, triple -> triple.first }) { idx, (_, title, metas) ->
            val landscape = idx % 3 == 1
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    text = title,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                    color = Color.White,
                    modifier = Modifier.padding(horizontal = 48.dp),
                )
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(18.dp),
                ) {
                    items(metas.distinctBy { "${it.type}:${it.id}" }.take(24), key = { "${it.type}:${it.id}" }) { meta ->
                        val isWatched = "${meta.type}:${meta.id}" in watchedKeys || meta.id in watchedKeys
                        TvPosterCard(
                            title = meta.name,
                            subtitle = listOfNotNull(meta.releaseInfo, meta.imdbRating?.let { "★ $it" }).joinToString(" · "),
                            imageUrl = app.rust.resolveProxiedImageUrl(
                                if (landscape) meta.landscapePoster ?: meta.background ?: meta.poster else meta.poster ?: meta.landscapePoster
                            ),
                            logoUrl = if (landscape) app.rust.resolveProxiedImageUrl(meta.logo) else null,
                            width = if (landscape) 268.dp else 154.dp,
                            aspectRatio = if (landscape) 16f / 9f else 2f / 3f,
                            isWatched = isWatched,
                            onFocused = { pendingFocusPreview = meta },
                            onLongClick = { quickActionItem = meta },
                            onClick = { app.openDetail(meta.type, meta.id, meta.name, meta.poster) },
                        )
                    }
                }
            }
        }
    }

    // Continue Watching Long-Press Quick Actions
    cwActionItem?.let { entry ->
        Dialog(onDismissRequest = { cwActionItem = null }) {
            Column(
                modifier = Modifier
                    .width(420.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(20.dp))
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(entry.title, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Color.White)
                Text("${entry.progressPercent.toInt()}% watched", fontSize = 13.sp, color = NuvioColors.TextSecondary)
                TvActionButton(
                    text = "Resume Playback",
                    primary = true,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        cwActionItem = null
                        app.resumeContinueWatching(entry)
                    },
                )
                TvActionButton(
                    text = "✓ Mark as Watched",
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        app.markWatchProgressWatched(entry)
                        cwActionItem = null
                    },
                )
                TvActionButton(
                    text = "Remove from Continue Watching",
                    danger = true,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        app.removeWatchProgressEntry(entry.progressKey)
                        cwActionItem = null
                    },
                )
                TvActionButton(
                    text = "Cancel",
                    modifier = Modifier.fillMaxWidth(),
                    onClick = { cwActionItem = null },
                )
            }
        }
    }

    // Long-press Card Quick Action Dialog
    quickActionItem?.let { item ->
        val saved = "${item.type}:${item.id}" in libraryKeys
        Dialog(onDismissRequest = { quickActionItem = null }) {
            Column(
                modifier = Modifier
                    .width(420.dp)
                    .clip(RoundedCornerShape(20.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(20.dp))
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text(item.name, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = Color.White)
                Text(
                    listOfNotNull(item.releaseInfo, item.imdbRating?.let { "IMDb ★ $it" }).joinToString(" · "),
                    fontSize = 13.sp,
                    color = NuvioColors.TextSecondary,
                )
                TvActionButton(
                    text = "Open Details & Play",
                    primary = true,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        quickActionItem = null
                        app.openDetail(item.type, item.id, item.name, item.poster)
                    },
                )
                TvActionButton(
                    text = if (saved) "Remove from Watchlist" else "+ Add to Watchlist",
                    modifier = Modifier.fillMaxWidth(),
                    onClick = {
                        app.toggleLibraryForPreview(item)
                        quickActionItem = null
                    },
                )
                TvActionButton(
                    text = "Cancel",
                    modifier = Modifier.fillMaxWidth(),
                    onClick = { quickActionItem = null },
                )
            }
        }
    }

    // Surprise Me Spotlight Modal
    surprisePick?.let { pick ->
        val item = pick.item
        val saved = "${item.type}:${item.id}" in libraryKeys
        Dialog(onDismissRequest = { app.surpriseModalPick.value = null }) {
            Row(
                modifier = Modifier
                    .width(740.dp)
                    .clip(RoundedCornerShape(22.dp))
                    .background(NuvioColors.BgSurface)
                    .border(1.5.dp, NuvioColors.BorderSubtle, RoundedCornerShape(22.dp))
                    .padding(24.dp),
                horizontalArrangement = Arrangement.spacedBy(20.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(Color.White)
                            .padding(horizontal = 10.dp, vertical = 4.dp),
                    ) {
                        Text(pick.reasonLabel, color = NuvioColors.OnWhite, fontSize = 11.sp, fontWeight = FontWeight.Bold)
                    }
                    Text(item.name, fontSize = 26.sp, fontWeight = FontWeight.Bold, color = Color.White, maxLines = 2)
                    Text(
                        item.description.orEmpty().ifBlank { "Curated pick from your active catalogs." },
                        fontSize = 13.sp,
                        color = NuvioColors.TextSecondary,
                        maxLines = 4,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvActionButton("Watch Now", primary = true, onClick = {
                            app.surpriseModalPick.value = null
                            app.openDetail(item.type, item.id, item.name, item.poster)
                        })
                        TvActionButton("Next Pick", onClick = { app.openSurpriseMe() })
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvActionButton(if (saved) "In Watchlist" else "+ Watchlist", onClick = {
                            app.toggleLibraryForPreview(item)
                        })
                        TvActionButton("Close", onClick = { app.surpriseModalPick.value = null })
                    }
                }
                val bg = app.rust.resolveProxiedImageUrl(item.background ?: item.poster)
                if (!bg.isNullOrBlank()) {
                    AsyncImage(
                        model = bg,
                        contentDescription = item.name,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.width(260.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(14.dp)),
                    )
                }
            }
        }
    }
}
