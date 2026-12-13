package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.QrCode2
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors

@Composable
fun SearchScreen(app: NuvioAppState) {
    val state by app.search.collectAsState()
    var input by remember(state.query) { mutableStateOf(state.query) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(horizontal = 24.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text("Search Catalogs & Local Index", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedTextField(
                value = input,
                onValueChange = { input = it },
                placeholder = { Text("Search movies, series, actors, cached titles...", color = NuvioColors.TextMuted) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { app.runSearch(input) }),
                shape = RoundedCornerShape(12.dp),
                colors = OutlinedTextFieldDefaults.colors(
                    focusedBorderColor = NuvioColors.Accent,
                    unfocusedBorderColor = NuvioColors.BorderSubtle,
                    focusedTextColor = NuvioColors.TextPrimary,
                    unfocusedTextColor = NuvioColors.TextPrimary,
                    focusedContainerColor = NuvioColors.BgCard,
                    unfocusedContainerColor = NuvioColors.BgCard,
                ),
                modifier = Modifier.weight(1f),
            )
            TvActionButton(
                text = if (state.loading) "Searching..." else "Search",
                primary = true,
                leadingIcon = { Icon(Icons.Default.Search, null) },
                onClick = { app.runSearch(input) },
            )
            TvActionButton(
                text = "QR Input",
                leadingIcon = { Icon(Icons.Default.QrCode2, null) },
                onClick = { app.startQrPairing("Send URL from Phone") },
            )
        }

        LazyColumn(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(20.dp),
            contentPadding = PaddingValues(bottom = 32.dp),
        ) {
            if (state.localResults.isNotEmpty()) {
                item(key = "local_fts") {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "Instant Local Library & Cache Matches",
                            fontSize = 18.sp,
                            fontWeight = FontWeight.Bold,
                            color = NuvioColors.Accent,
                        )
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                            items(state.localResults, key = { "${it.mediaType}:${it.contentId}" }) { hit ->
                                TvPosterCard(
                                    title = hit.name,
                                    subtitle = hit.releaseInfo ?: hit.sourceKind,
                                    imageUrl = app.rust.resolveProxiedImageUrl(hit.poster),
                                    badge = hit.mediaType.uppercase(),
                                    onClick = { app.openDetail(hit.mediaType, hit.contentId, hit.name, hit.poster) },
                                )
                            }
                        }
                    }
                }
            }

            items(state.addonGroups, key = { "${it.manifestUrl}:${it.mediaType}:${it.catalogId}" }) { group ->
                if (group.metas.isNotEmpty()) {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "${group.catalogName} • ${group.addonName}",
                            fontSize = 18.sp,
                            fontWeight = FontWeight.Bold,
                            color = NuvioColors.TextPrimary,
                        )
                        LazyRow(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                            items(group.metas, key = { "${it.type}:${it.id}" }) { meta ->
                                TvPosterCard(
                                    title = meta.name,
                                    subtitle = listOfNotNull(meta.releaseInfo, meta.imdbRating?.let { "★ $it" }).joinToString(" • "),
                                    imageUrl = app.rust.resolveProxiedImageUrl(meta.poster ?: meta.landscapePoster),
                                    onClick = { app.openDetail(meta.type, meta.id, meta.name, meta.poster) },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
