package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors

@Composable
fun DiscoverScreen(app: NuvioAppState) {
    val addons by app.addons.collectAsState()
    val state by app.discover.collectAsState()
    val watchedKeys by app.watchedKeys.collectAsState()

    val availableTypes = remember(addons) {
        val types = addons.filter { it.addon.enabled }
            .flatMap { it.manifest?.catalogs.orEmpty().map { c -> c.type } }
            .distinct()
        if (types.isEmpty()) listOf("movie", "series") else types
    }

    val catalogsForType = remember(addons, state.mediaType) {
        addons.filter { it.addon.enabled }.flatMap { addon ->
            val m = addon.manifest ?: return@flatMap emptyList()
            m.catalogs.filter { it.type == state.mediaType }.map { cat ->
                val key = "${addon.addon.manifestUrl}|${cat.type}|${cat.id}"
                Triple(key, "${cat.name ?: cat.id} (${m.name})", cat.extra)
            }
        }
    }

    val genres = remember(catalogsForType, state.selectedCatalogKey) {
        val selected = catalogsForType.firstOrNull { it.first == state.selectedCatalogKey }
        selected?.third?.firstOrNull { it.name == "genre" }?.options.orEmpty()
    }

    LaunchedEffect(catalogsForType) {
        if (state.selectedCatalogKey.isBlank() && catalogsForType.isNotEmpty()) {
            app.updateDiscoverFilter(catalogKey = catalogsForType.first().first, genre = "")
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text("Discover", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)

        LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            items(availableTypes) { mediaType ->
                TvChip(
                    label = mediaType.replaceFirstChar { it.uppercase() },
                    selected = state.mediaType == mediaType,
                    onClick = {
                        val firstForType = addons.filter { it.addon.enabled }
                            .flatMap { a ->
                                a.manifest?.catalogs.orEmpty()
                                    .filter { it.type == mediaType }
                                    .map { "${a.addon.manifestUrl}|${it.type}|${it.id}" }
                            }
                            .firstOrNull()
                            .orEmpty()
                        app.updateDiscoverFilter(mediaType = mediaType, catalogKey = firstForType, genre = "")
                    },
                )
            }
        }

        if (catalogsForType.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(catalogsForType.distinctBy { it.first }, key = { it.first }) { (key, label, _) ->
                    TvChip(
                        label = label,
                        selected = state.selectedCatalogKey == key,
                        onClick = { app.updateDiscoverFilter(catalogKey = key, genre = "") },
                    )
                }
            }
        }

        if (genres.isNotEmpty()) {
            LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                item {
                    TvChip(
                        label = "All Genres",
                        selected = state.selectedGenre.isBlank(),
                        onClick = { app.updateDiscoverFilter(genre = "") },
                    )
                }
                items(genres) { genre ->
                    TvChip(
                        label = genre,
                        selected = state.selectedGenre == genre,
                        onClick = { app.updateDiscoverFilter(genre = genre) },
                    )
                }
            }
        }

        if (state.error != null) {
            Text(text = state.error.orEmpty(), color = NuvioColors.Danger, fontSize = 14.sp)
        }

        LazyVerticalGrid(
            columns = GridCells.Adaptive(minSize = 152.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            horizontalArrangement = Arrangement.spacedBy(14.dp),
            contentPadding = PaddingValues(bottom = 32.dp),
            modifier = Modifier.weight(1f),
        ) {
            items(state.items.distinctBy { "${it.type}:${it.id}" }, key = { "${it.type}:${it.id}" }) { meta ->
                val isWatched = "${meta.type}:${meta.id}" in watchedKeys || meta.id in watchedKeys
                TvPosterCard(
                    title = meta.name,
                    subtitle = listOfNotNull(meta.releaseInfo, meta.imdbRating?.let { "★ $it" }).joinToString(" • "),
                    imageUrl = app.rust.resolveProxiedImageUrl(meta.poster ?: meta.landscapePoster),
                    isWatched = isWatched,
                    onClick = { app.openDetail(meta.type, meta.id, meta.name, meta.poster) },
                )
            }
            if (state.nextSkip != null) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    Box(modifier = Modifier.padding(top = 8.dp)) {
                        TvActionButton(
                            text = if (state.loading) "Loading..." else "Load More",
                            enabled = !state.loading,
                            primary = true,
                            onClick = { app.loadDiscoverCatalog(reset = false) },
                        )
                    }
                }
            }
        }
    }
}
