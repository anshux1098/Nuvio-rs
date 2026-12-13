package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import coil3.compose.AsyncImage
import com.nuvio.tv.model.MetaPreview
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun HomeScreen(app: NuvioAppState) {
    val addons by app.addons.collectAsState()
    val homeRows by app.homeCatalogRows.collectAsState()
    val continueWatching by app.continueWatching.collectAsState()
    val watchedKeys by app.watchedKeys.collectAsState()
    val settings by app.settings.collectAsState()
    val library by app.libraryItems.collectAsState()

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
                        allKeys += Triple(key, "${cat.name} • $addonName", metas)
                    }
                }
            }
        }
        allKeys.sortedBy { order[it.first] ?: Int.MAX_VALUE }
    }

    val heroItems = remember(orderedCatalogKeys, continueWatching) {
        orderedCatalogKeys.flatMap { it.third }.distinctBy { "${it.type}:${it.id}" }.take(8)
    }
    var heroIdx by remember { mutableIntStateOf(0) }
    val activeHero = heroItems.getOrNull(heroIdx % heroItems.size.coerceAtLeast(1))

    LaunchedEffect(heroItems.size) {
        if (heroItems.size > 1) {
            while (true) {
                delay(12_000L)
                heroIdx = (heroIdx + 1) % heroItems.size
            }
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot),
        contentPadding = PaddingValues(bottom = 36.dp),
        verticalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        if (activeHero != null) {
            item(key = "hero") {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(330.dp)
                        .padding(horizontal = 24.dp, vertical = 12.dp)
                        .clip(RoundedCornerShape(20.dp))
                        .background(NuvioColors.BgSurface),
                ) {
                    val heroBackdrop = app.rust.resolveProxiedImageUrl(
                        activeHero.background ?: activeHero.landscapePoster ?: activeHero.poster
                    )
                    if (!heroBackdrop.isNullOrBlank()) {
                        AsyncImage(
                            model = heroBackdrop,
                            contentDescription = activeHero.name,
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
                                    0.55f to NuvioColors.BgRoot.copy(alpha = 0.72f),
                                    1.0f to Color.Transparent,
                                )
                            )
                    )
                    Column(
                        modifier = Modifier
                            .align(Alignment.BottomStart)
                            .padding(28.dp)
                            .widthIn(max = 560.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Text(
                                text = activeHero.type.uppercase(),
                                color = NuvioColors.Accent,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Bold,
                            )
                            activeHero.releaseInfo?.let {
                                Text(text = "• $it", color = NuvioColors.TextSecondary, fontSize = 12.sp)
                            }
                            activeHero.imdbRating?.let {
                                Text(text = "• IMDb $it", color = NuvioColors.AccentWarm, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
                            }
                        }
                        Text(
                            text = activeHero.name,
                            fontSize = 32.sp,
                            fontWeight = FontWeight.Bold,
                            color = NuvioColors.TextPrimary,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        activeHero.description?.takeIf { it.isNotBlank() }?.let { desc ->
                            Text(
                                text = desc,
                                fontSize = 14.sp,
                                color = NuvioColors.TextSecondary,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Row(
                            modifier = Modifier.padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            TvActionButton(
                                text = "Watch & Details",
                                primary = true,
                                leadingIcon = { Icon(Icons.Default.PlayArrow, null) },
                                onClick = {
                                    app.openDetail(activeHero.type, activeHero.id, activeHero.name, activeHero.poster)
                                },
                            )
                            if (heroItems.size > 1) {
                                TvActionButton(
                                    text = "Next Spotlight",
                                    leadingIcon = { Icon(Icons.Default.Info, null) },
                                    onClick = { heroIdx = (heroIdx + 1) % heroItems.size },
                                )
                            }
                            TvActionButton(
                                text = "Refresh",
                                leadingIcon = { Icon(Icons.Default.Refresh, null) },
                                onClick = {
                                    app.scope.launch { app.refreshBootstrap(forceRefresh = true) }
                                },
                            )
                        }
                    }
                }
            }
        }

        if (continueWatching.isNotEmpty()) {
            item(key = "continue_watching") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "Continue Watching",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = NuvioColors.TextPrimary,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 24.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        items(continueWatching, key = { it.progressKey }) { entry ->
                            val sub = buildString {
                                if (entry.seasonNumber != null && entry.episodeNumber != null) {
                                    append("S${entry.seasonNumber}E${entry.episodeNumber}")
                                    if (!entry.episodeTitle.isNullOrBlank()) append(" • ")
                                }
                                if (!entry.episodeTitle.isNullOrBlank()) append(entry.episodeTitle)
                            }.ifBlank { "${entry.progressPercent.toInt()}% watched" }

                            TvPosterCard(
                                title = entry.title,
                                subtitle = sub,
                                imageUrl = app.rust.resolveProxiedImageUrl(entry.backdrop ?: entry.poster),
                                badge = "${entry.progressPercent.toInt()}%",
                                progressFraction = (entry.progressPercent / 100.0).toFloat(),
                                width = 230.dp,
                                aspectRatio = 16f / 9f,
                                onClick = { app.resumeContinueWatching(entry) },
                            )
                        }
                    }
                }
            }
        }

        items(orderedCatalogKeys, key = { it.first }) { (_, title, metas) ->
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    text = title,
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                    color = NuvioColors.TextPrimary,
                    modifier = Modifier.padding(horizontal = 24.dp),
                )
                LazyRow(
                    contentPadding = PaddingValues(horizontal = 24.dp),
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    items(metas.take(24), key = { "${it.type}:${it.id}" }) { meta ->
                        val isWatched = "${meta.type}:${meta.id}" in watchedKeys || meta.id in watchedKeys
                        TvPosterCard(
                            title = meta.name,
                            subtitle = listOfNotNull(meta.releaseInfo, meta.imdbRating?.let { "★ $it" }).joinToString(" • "),
                            imageUrl = app.rust.resolveProxiedImageUrl(meta.poster ?: meta.landscapePoster),
                            isWatched = isWatched,
                            onClick = { app.openDetail(meta.type, meta.id, meta.name, meta.poster) },
                        )
                    }
                }
            }
        }

        if (library.isNotEmpty()) {
            item(key = "library_row") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(
                        text = "Your Saved Library",
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold,
                        color = NuvioColors.TextPrimary,
                        modifier = Modifier.padding(horizontal = 24.dp),
                    )
                    LazyRow(
                        contentPadding = PaddingValues(horizontal = 24.dp),
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        items(library.take(18), key = { it.itemKey }) { item ->
                            TvPosterCard(
                                title = item.name,
                                subtitle = item.releaseInfo ?: item.contentType.uppercase(),
                                imageUrl = app.rust.resolveProxiedImageUrl(item.poster ?: item.banner),
                                onClick = { app.openDetail(item.contentType, item.contentId, item.name, item.poster) },
                            )
                        }
                    }
                }
            }
        }
    }
}
