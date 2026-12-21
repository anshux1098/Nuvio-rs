package com.nuvio.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDownward
import androidx.compose.material.icons.filled.ArrowUpward
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.QrCode2
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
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
import com.nuvio.tv.ui.theme.NuvioColors

private data class StarterAddon(
    val name: String,
    val category: String,
    val manifestUrl: String,
)

private val STARTER_PUBLIC_ADDONS = listOf(
    StarterAddon("Cinemeta", "Metadata", "https://v3-cinemeta.strem.io/manifest.json"),
    StarterAddon("OpenSubtitles v3", "Subtitles", "https://opensubtitles-v3.strem.io/manifest.json"),
    StarterAddon("Public Domain Movies", "Free Streams", "https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json"),
    StarterAddon("WatchHub", "Where to Watch", "https://watchhub.strem.io/manifest.json"),
)

@Composable
fun AddonsScreen(app: NuvioAppState) {
    val addons by app.addons.collectAsState()
    var manifestUrlInput by remember { mutableStateOf("") }
    var showManualUrl by remember { mutableStateOf(false) }
    val installedLower = remember(addons) { addons.map { it.addon.manifestUrl.trim().lowercase() }.toSet() }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text("Stremio Addons", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TvActionButton(
                text = "QR Pair from Phone",
                primary = true,
                leadingIcon = { Icon(Icons.Default.QrCode2, null) },
                onClick = { app.startQrPairing("Install Addon via Phone Browser") },
            )
            TvActionButton(
                text = if (showManualUrl) "Hide Manual URL" else "+ Manual URL",
                onClick = { showManualUrl = !showManualUrl },
            )
        }

        if (showManualUrl) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedTextField(
                    value = manifestUrlInput,
                    onValueChange = { manifestUrlInput = it },
                    placeholder = { Text("https://.../manifest.json or stremio://...", color = NuvioColors.TextMuted) },
                    singleLine = true,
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
                    text = "Install",
                    primary = true,
                    leadingIcon = { Icon(Icons.Default.Add, null) },
                    onClick = {
                        val trimmed = manifestUrlInput.trim()
                        if (trimmed.isNotEmpty()) {
                            app.installAddon(trimmed)
                            manifestUrlInput = ""
                            showManualUrl = false
                        }
                    },
                )
            }
        }

        // Starter Public Addons quick-install row (legal public addons only)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Starter Public Addons", fontSize = 15.sp, fontWeight = FontWeight.SemiBold, color = NuvioColors.TextSecondary)
            androidx.compose.foundation.lazy.LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(STARTER_PUBLIC_ADDONS.size) { idx ->
                    val starter = STARTER_PUBLIC_ADDONS[idx]
                    val alreadyInstalled = starter.manifestUrl.lowercase() in installedLower
                    TvActionButton(
                        text = if (alreadyInstalled) "${starter.name} ✓" else "+ ${starter.name} (${starter.category})",
                        enabled = !alreadyInstalled,
                        onClick = { app.installAddon(starter.manifestUrl) },
                    )
                }
            }
        }

        LazyColumn(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(12.dp),
            contentPadding = PaddingValues(bottom = 32.dp),
        ) {
            itemsIndexed(addons, key = { _, a -> a.addon.manifestUrl }) { index, item ->
                val manifest = item.manifest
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
                    Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                text = manifest?.name ?: item.addon.manifestUrl,
                                fontSize = 17.sp,
                                fontWeight = FontWeight.Bold,
                                color = NuvioColors.TextPrimary,
                            )
                            manifest?.version?.let {
                                Text(text = "v$it", fontSize = 12.sp, color = NuvioColors.Accent)
                            }
                            if (!item.addon.enabled) {
                                Text(text = "DISABLED", fontSize = 11.sp, color = NuvioColors.AccentWarm, fontWeight = FontWeight.Bold)
                            }
                        }
                        if (!manifest?.description.isNullOrBlank()) {
                            Text(text = manifest?.description.orEmpty(), fontSize = 13.sp, color = NuvioColors.TextSecondary, maxLines = 2)
                        }
                        Text(text = item.addon.manifestUrl, fontSize = 11.sp, color = NuvioColors.TextMuted)
                        if (!item.error.isNullOrBlank()) {
                            Text(text = "Error: ${item.error}", fontSize = 12.sp, color = NuvioColors.Danger)
                        }
                    }

                    TvActionButton(
                        text = "Up",
                        enabled = index > 0,
                        leadingIcon = { Icon(Icons.Default.ArrowUpward, null) },
                        onClick = { app.moveAddon(index, -1) },
                    )
                    TvActionButton(
                        text = "Down",
                        enabled = index < addons.lastIndex,
                        leadingIcon = { Icon(Icons.Default.ArrowDownward, null) },
                        onClick = { app.moveAddon(index, 1) },
                    )
                    TvActionButton(
                        text = if (item.addon.enabled) "Disable" else "Enable",
                        primary = !item.addon.enabled,
                        onClick = { app.toggleAddon(item.addon.manifestUrl, !item.addon.enabled) },
                    )
                    TvActionButton(
                        text = "Remove",
                        danger = true,
                        leadingIcon = { Icon(Icons.Default.Delete, null) },
                        onClick = { app.removeAddon(item.addon.manifestUrl) },
                    )
                }
            }
        }
    }
}
