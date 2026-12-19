package com.nuvio.tv.ui.screens

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.QrCode2
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Icon
import androidx.tv.material3.Text
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.TvPosterCard
import com.nuvio.tv.ui.theme.NuvioColors

@Composable
fun LibraryScreen(app: NuvioAppState) {
    val context = LocalContext.current
    val library by app.libraryItems.collectAsState()
    var filterType by remember { mutableStateOf("all") }
    var sortBy by remember { mutableStateOf("recent") }

    val openLocalMediaLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        if (uri != null) {
            val name = runCatching {
                context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            }.getOrNull()
            app.playSafOrLocalUri(uri, name)
        }
    }

    val filtered = remember(library, filterType, sortBy) {
        val base = when (filterType) {
            "movie" -> library.filter { it.contentType == "movie" }
            "series" -> library.filter { it.contentType == "series" }
            else -> library
        }
        when (sortBy) {
            "az" -> base.sortedBy { it.name.lowercase() }
            else -> base.sortedByDescending { it.savedAtEpochMs }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text("Library & Local Media", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                TvActionButton(
                    text = "Open USB / Local Video",
                    leadingIcon = { Icon(Icons.Default.FolderOpen, null) },
                    primary = true,
                    onClick = {
                        runCatching { openLocalMediaLauncher.launch(arrayOf("video/*", "*/*")) }
                            .onFailure { app.showToast("No file picker available on this device") }
                    },
                )
                TvActionButton(
                    text = "Play URL via QR",
                    leadingIcon = { Icon(Icons.Default.QrCode2, null) },
                    onClick = { app.startQrPairing("Send Network Stream or WebDAV URL") },
                )
            }
        }

        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            TvChip("All (${library.size})", filterType == "all", { filterType = "all" })
            TvChip("Movies", filterType == "movie", { filterType = "movie" })
            TvChip("Series", filterType == "series", { filterType = "series" })
            Spacer(modifier = Modifier.width(12.dp))
            TvChip("Recent", sortBy == "recent", { sortBy = "recent" })
            TvChip("A - Z", sortBy == "az", { sortBy = "az" })
        }

        if (filtered.isEmpty()) {
            Text(
                text = "Your library is empty. Save shows/movies from Detail view or open a local USB video file.",
                color = NuvioColors.TextSecondary,
                fontSize = 15.sp,
            )
        } else {
            LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 152.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
                horizontalArrangement = Arrangement.spacedBy(14.dp),
                contentPadding = PaddingValues(bottom = 32.dp),
                modifier = Modifier.weight(1f),
            ) {
                items(filtered.distinctBy { it.itemKey }, key = { it.itemKey }) { item ->
                    TvPosterCard(
                        title = item.name,
                        subtitle = item.releaseInfo ?: item.contentType.uppercase(),
                        imageUrl = app.rust.resolveProxiedImageUrl(item.poster ?: item.banner),
                        badge = item.imdbRating?.let { "★ $it" },
                        onClick = { app.openDetail(item.contentType, item.contentId, item.name, item.poster) },
                    )
                }
            }
        }
    }
}
