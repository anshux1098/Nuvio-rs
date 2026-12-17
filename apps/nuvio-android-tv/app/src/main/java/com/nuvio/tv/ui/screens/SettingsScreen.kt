package com.nuvio.tv.ui.screens

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Text
import com.nuvio.tv.BuildConfig
import com.nuvio.tv.model.AutoFrameRateMode
import com.nuvio.tv.model.TvBufferProfile
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.components.TvChip
import com.nuvio.tv.ui.components.formatBytes
import com.nuvio.tv.ui.theme.NuvioColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun SettingsScreen(app: NuvioAppState) {
    val context = LocalContext.current
    val settings by app.settings.collectAsState()
    val tvPrefs by app.tvPrefs.collectAsState()
    val profiles by app.profiles.collectAsState()
    val activeProfile by app.activeProfile.collectAsState()
    val traktConnected by app.traktConnected.collectAsState()
    val traktDevice by app.traktDeviceCode.collectAsState()
    val traktPollMsg by app.traktDevicePollState.collectAsState()
    val traktReport by app.traktSyncReport.collectAsState()
    val cacheStats by app.torrentCacheStats.collectAsState()
    val dlSnap by app.downloads.collectAsState()
    val updateInfo by app.updateInfo.collectAsState()

    var newProfileName by remember { mutableStateOf("") }
    var sharePrimaryAddons by remember { mutableStateOf(true) }
    var audioLang by remember(settings.preferredAudioLang) { mutableStateOf(settings.preferredAudioLang ?: "eng") }
    var subLang by remember(settings.preferredSubtitleLang) { mutableStateOf(settings.preferredSubtitleLang ?: "eng") }
    var customPkg by remember(settings.externalPlayerPath) { mutableStateOf(settings.externalPlayerPath.orEmpty()) }
    var traktClientId by remember { mutableStateOf("") }
    var traktClientSecret by remember { mutableStateOf("") }
    var wpRelay by remember(settings.watchPartyRelayUrl) { mutableStateOf(settings.watchPartyRelayUrl.orEmpty()) }
    var wpNick by remember(settings.watchPartyNickname) { mutableStateOf(settings.watchPartyNickname.orEmpty()) }

    val exportBackupLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.CreateDocument("application/json")
    ) { uri: Uri? ->
        if (uri != null) {
            app.scope.launch {
                runCatching {
                    val payload = app.rust.exportBackupJson().toString()
                    withContext(Dispatchers.IO) {
                        context.contentResolver.openOutputStream(uri)?.use { it.write(payload.toByteArray()) }
                    }
                }.onSuccess { app.showToast("Exported Nuvio backup JSON") }
                    .onFailure { app.showToast("Export failed: ${it.message}") }
            }
        }
    }

    val importBackupLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.OpenDocument()
    ) { uri: Uri? ->
        if (uri != null) {
            app.scope.launch {
                runCatching {
                    val text = withContext(Dispatchers.IO) {
                        context.contentResolver.openInputStream(uri)?.bufferedReader()?.readText().orEmpty()
                    }
                    app.rust.importBackupJson(text)
                }.onSuccess {
                    app.refreshBootstrap(forceRefresh = true)
                    app.showToast("Imported Nuvio backup")
                }.onFailure { app.showToast("Import failed: ${it.message}") }
            }
        }
    }

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(horizontal = 24.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
        contentPadding = PaddingValues(bottom = 44.dp),
    ) {
        item {
            Text("Settings", fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
        }

        // 1. Profiles
        item(key = "sec_profiles") {
            SettingsCard("Profiles (Up to 6)") {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                    items(profiles, key = { it.profileIndex }) { p ->
                        TvChip(
                            label = if (p.profileIndex == activeProfile.profileIndex) "${p.name} (Active)" else p.name,
                            selected = p.profileIndex == activeProfile.profileIndex,
                            onClick = { app.switchProfile(p.profileIndex) },
                        )
                    }
                }
                if (activeProfile.profileIndex != 1) {
                    TvActionButton(
                        text = "Delete Active Profile (${activeProfile.name})",
                        danger = true,
                        onClick = { app.deleteProfile(activeProfile.profileIndex) },
                    )
                }
                if (profiles.size < 6) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        TvTextField(
                            value = newProfileName,
                            onValueChange = { newProfileName = it },
                            placeholder = "New profile name",
                            modifier = Modifier.weight(1f),
                        )
                        TvChip(
                            label = if (sharePrimaryAddons) "Share Primary Addons: ON" else "Share Primary Addons: OFF",
                            selected = sharePrimaryAddons,
                            onClick = { sharePrimaryAddons = !sharePrimaryAddons },
                        )
                        TvActionButton(
                            text = "Create Profile",
                            primary = true,
                            onClick = {
                                val name = newProfileName.trim()
                                if (name.isNotEmpty()) {
                                    app.createProfile(name, sharePrimaryAddons)
                                    newProfileName = ""
                                }
                            },
                        )
                    }
                }
            }
        }

        // 2. TV Stream Optimization & Playback
        item(key = "sec_tv_playback") {
            SettingsCard("TV Playback & Hardware Acceleration") {
                Text("Streaming Buffer Profile", fontSize = 14.sp, color = NuvioColors.TextSecondary)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(TvBufferProfile.entries, key = { it.id }) { profile ->
                        TvChip(
                            label = profile.label,
                            selected = tvPrefs.bufferProfileId == profile.id,
                            onClick = { app.updateTvPrefs { it.copy(bufferProfileId = profile.id) } },
                        )
                    }
                }

                Text("Auto Frame Rate (HDMI 24Hz / 23.976Hz Match)", fontSize = 14.sp, color = NuvioColors.TextSecondary)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(AutoFrameRateMode.entries, key = { it.id }) { mode ->
                        TvChip(
                            label = mode.label,
                            selected = tvPrefs.autoFrameRateModeId == mode.id,
                            onClick = { app.updateTvPrefs { it.copy(autoFrameRateModeId = mode.id) } },
                        )
                    }
                }

                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        TvChip(
                            label = "DV Profile 7 -> HEVC Fallback: ${if (settings.mapDv7ToHevc) "ON" else "OFF"}",
                            selected = settings.mapDv7ToHevc,
                            onClick = { app.saveSettings(settings.copy(mapDv7ToHevc = !settings.mapDv7ToHevc)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "Hardware Tunneled Mode: ${if (tvPrefs.tunnelingEnabled) "ON" else "OFF"}",
                            selected = tvPrefs.tunnelingEnabled,
                            onClick = { app.updateTvPrefs { it.copy(tunnelingEnabled = !it.tunnelingEnabled) } },
                        )
                    }
                    item {
                        TvChip(
                            label = "Blur Unwatched Spoilers: ${if (settings.blurUnwatchedEpisodes) "ON" else "OFF"}",
                            selected = settings.blurUnwatchedEpisodes,
                            onClick = { app.saveSettings(settings.copy(blurUnwatchedEpisodes = !settings.blurUnwatchedEpisodes)) },
                        )
                    }
                }

                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        TvChip(
                            label = "Auto-Skip Intro/Recap: ${if (settings.skipIntroEnabled) "ON" else "OFF"}",
                            selected = settings.skipIntroEnabled,
                            onClick = { app.saveSettings(settings.copy(skipIntroEnabled = !settings.skipIntroEnabled)) },
                        )
                    }
                    items(listOf("fit", "zoom", "stretch"), key = { it }) { mode ->
                        TvChip(
                            label = "Aspect: ${mode.uppercase()}",
                            selected = settings.defaultAspectMode == mode,
                            onClick = { app.saveSettings(settings.copy(defaultAspectMode = mode)) },
                        )
                    }
                }

                Text("Apple TV Experience & Preview Timing", fontSize = 14.sp, color = NuvioColors.TextSecondary)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    items(
                        listOf("fast" to "Preview: Fast (0.5s/3s)", "cinema" to "Preview: Cinema (10s/30s)", "off" to "Preview: Off"),
                        key = { it.first },
                    ) { (id, label) ->
                        TvChip(
                            label = label,
                            selected = settings.hoverPreviewMode == id,
                            onClick = { app.saveSettings(settings.copy(hoverPreviewMode = id)) },
                        )
                    }
                }
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        TvChip(
                            label = "Smart Rewind Subtitles (15s): ${if (settings.smartRewindSubtitles) "ON" else "OFF"}",
                            selected = settings.smartRewindSubtitles,
                            onClick = { app.saveSettings(settings.copy(smartRewindSubtitles = !settings.smartRewindSubtitles)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "Instant-Play Curtain: ${if (settings.instantPlayMode) "ON" else "OFF"}",
                            selected = settings.instantPlayMode,
                            onClick = { app.saveSettings(settings.copy(instantPlayMode = !settings.instantPlayMode)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "Ambient Glow Tint: ${if (settings.ambientTintEnabled) "ON" else "OFF"}",
                            selected = settings.ambientTintEnabled,
                            onClick = { app.saveSettings(settings.copy(ambientTintEnabled = !settings.ambientTintEnabled)) },
                        )
                    }
                }
                val hoInfo by app.handoffInfo.collectAsState()
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = hoInfo?.let { "LAN Handoff Listening: ${it.receiveUrl}" }
                            ?: "LAN Handoff Receiver: Off (start to receive streams from Nuvio Desktop)",
                        fontSize = 13.sp,
                        color = NuvioColors.TextSecondary,
                        modifier = Modifier.weight(1f),
                    )
                    TvActionButton(
                        text = if (hoInfo != null) "Stop Handoff" else "Start Handoff Receiver",
                        primary = hoInfo == null,
                        onClick = { app.toggleHandoffReceiver() },
                    )
                }
            }
        }

        // 3. Stream Auto-Select & P2P Engine
        item(key = "sec_autoselect") {
            SettingsCard("Stream Auto-Select & P2P Engine") {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    item {
                        TvChip(
                            label = "Auto-Select Best Stream: ${if (settings.autoSelectEnabled) "ON" else "OFF"}",
                            selected = settings.autoSelectEnabled,
                            onClick = { app.saveSettings(settings.copy(autoSelectEnabled = !settings.autoSelectEnabled)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "Prefer Cached: ${if (settings.autoSelectPreferCached) "ON" else "OFF"}",
                            selected = settings.autoSelectPreferCached,
                            onClick = { app.saveSettings(settings.copy(autoSelectPreferCached = !settings.autoSelectPreferCached)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "Exclude DV: ${if (settings.autoSelectExcludeDv) "ON" else "OFF"}",
                            selected = settings.autoSelectExcludeDv,
                            onClick = { app.saveSettings(settings.copy(autoSelectExcludeDv = !settings.autoSelectExcludeDv)) },
                        )
                    }
                    item {
                        TvChip(
                            label = "P2P Torrents: ${if (settings.p2pEnabled) "ON" else "OFF"}",
                            selected = settings.p2pEnabled,
                            onClick = { app.saveSettings(settings.copy(p2pEnabled = !settings.p2pEnabled)) },
                        )
                    }
                }

                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    listOf("2160p", "1080p", "720p").forEach { res ->
                        TvChip(
                            label = "Max Res: $res",
                            selected = settings.autoSelectMaxResolution == res,
                            onClick = { app.saveSettings(settings.copy(autoSelectMaxResolution = res)) },
                        )
                    }
                }

                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = "P2P Cache: ${formatBytes(cacheStats.sizeBytes).ifBlank { "0 MB" }} (${cacheStats.cacheDir})",
                        fontSize = 13.sp,
                        color = NuvioColors.TextSecondary,
                        modifier = Modifier.weight(1f),
                    )
                    TvActionButton(
                        text = "Clear P2P Cache",
                        danger = true,
                        onClick = { app.clearTorrentCache() },
                    )
                }
            }
        }

        // 4. External Player & Subtitles
        item(key = "sec_subs_external") {
            SettingsCard("Languages, Subtitles & External Player") {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    TvTextField(audioLang, { audioLang = it }, "Audio Lang (eng)", Modifier.width(170.dp))
                    TvTextField(subLang, { subLang = it }, "Sub Lang (eng)", Modifier.width(170.dp))
                    TvActionButton(
                        text = "Save Languages",
                        primary = true,
                        onClick = {
                            app.saveSettings(
                                settings.copy(
                                    preferredAudioLang = audioLang.trim().ifBlank { null },
                                    preferredSubtitleLang = subLang.trim().ifBlank { null },
                                )
                            )
                            app.showToast("Saved track language defaults")
                        },
                    )
                    TvChip(
                        label = "Strip SDH: ${if (settings.subtitleStyle.stripSdh) "ON" else "OFF"}",
                        selected = settings.subtitleStyle.stripSdh,
                        onClick = {
                            app.saveSettings(
                                settings.copy(
                                    subtitleStyle = settings.subtitleStyle.copy(stripSdh = !settings.subtitleStyle.stripSdh)
                                )
                            )
                        },
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(18f, 22f, 26f, 32f).forEach { sz ->
                        TvChip(
                            label = "Sub ${sz.toInt()}sp",
                            selected = settings.subtitleStyle.fontSize == sz,
                            onClick = {
                                app.saveSettings(settings.copy(subtitleStyle = settings.subtitleStyle.copy(fontSize = sz)))
                            },
                        )
                    }
                    TvChip(
                        label = "Bold: ${if (settings.subtitleStyle.bold) "ON" else "OFF"}",
                        selected = settings.subtitleStyle.bold,
                        onClick = {
                            app.saveSettings(settings.copy(subtitleStyle = settings.subtitleStyle.copy(bold = !settings.subtitleStyle.bold)))
                        },
                    )
                }

                Text("External Player Preset", fontSize = 14.sp, color = NuvioColors.TextSecondary)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(listOf("none", "vlc", "kodi", "just_player", "mx_player", "nova"), key = { it }) { preset ->
                        TvChip(
                            label = preset.uppercase(),
                            selected = settings.externalPlayerPreset == preset,
                            onClick = { app.saveSettings(settings.copy(externalPlayerPreset = preset)) },
                        )
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    TvTextField(customPkg, { customPkg = it }, "Optional Android Package (e.g. org.videolan.vlc)", Modifier.weight(1f))
                    TvActionButton(
                        text = "Save Package",
                        onClick = {
                            app.saveSettings(settings.copy(externalPlayerPath = customPkg.trim().ifBlank { null }))
                            app.showToast("Saved external package")
                        },
                    )
                }
            }
        }

        // 5. Storage & Backup
        item(key = "sec_storage_backup") {
            SettingsCard("Storage & JSON Backup") {
                val dlDir = dlSnap.downloadsDir
                var freeSpaceLabel by remember(dlDir) { mutableStateOf("checking...") }
                LaunchedEffect(dlDir) {
                    freeSpaceLabel = withContext(Dispatchers.IO) { app.getFreeSpaceLabel(dlDir) }
                }
                Text(
                    text = "Downloads Directory: $dlDir ($freeSpaceLabel)",
                    fontSize = 13.sp,
                    color = NuvioColors.TextSecondary,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    TvActionButton(
                        text = "Export Backup JSON",
                        primary = true,
                        onClick = { exportBackupLauncher.launch("nuvio-tv-backup.json") },
                    )
                    TvActionButton(
                        text = "Import Backup JSON",
                        onClick = { importBackupLauncher.launch(arrayOf("application/json", "*/*")) },
                    )
                }
            }
        }

        // 6. Trakt.tv Sync
        item(key = "sec_trakt") {
            SettingsCard("Trakt.tv Two-Way Sync & Scrobbling") {
                Text(
                    text = if (traktConnected) "Connected to Trakt.tv" else "Not connected",
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = if (traktConnected) NuvioColors.Success else NuvioColors.TextSecondary,
                )
                if (!traktConnected) {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        TvTextField(traktClientId, { traktClientId = it }, "Trakt Client ID (optional if built-in)", Modifier.weight(1f))
                        TvTextField(traktClientSecret, { traktClientSecret = it }, "Trakt Client Secret", Modifier.weight(1f))
                        TvActionButton(
                            text = "Start Device Pairing",
                            primary = true,
                            onClick = {
                                app.startTraktDeviceAuth(traktClientId.trim(), traktClientSecret.trim())
                            },
                        )
                    }
                    traktDevice?.let { code ->
                        Text(
                            text = "Open ${code.verificationUrl} on your phone/PC and enter code: ${code.userCode}",
                            fontSize = 18.sp,
                            fontWeight = FontWeight.Bold,
                            color = NuvioColors.Accent,
                        )
                    }
                    traktPollMsg?.let { Text(text = it, fontSize = 13.sp, color = NuvioColors.AccentWarm) }
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        TvActionButton(text = "Sync Trakt Now", primary = true, onClick = { app.syncTraktNow() })
                        TvActionButton(text = "Disconnect Trakt", danger = true, onClick = { app.disconnectTrakt() })
                    }
                    traktReport?.let { rep ->
                        Text(
                            text = "Last sync: pulled ${rep.pulledWatchedMovies}m/${rep.pulledWatchedEpisodes}e, pushed ${rep.pushedWatchedMovies}m/${rep.pushedWatchedEpisodes}e",
                            fontSize = 12.sp,
                            color = NuvioColors.TextSecondary,
                        )
                    }
                }
            }
        }

        // 7. Watch Party & Updates
        item(key = "sec_wp_updates") {
            SettingsCard("Watch Party & App Updates") {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    TvTextField(wpNick, { wpNick = it }, "Watch Party Nickname", Modifier.width(220.dp))
                    TvTextField(wpRelay, { wpRelay = it }, "Optional Relay URL", Modifier.weight(1f))
                    TvActionButton(
                        text = "Save Defaults",
                        onClick = {
                            app.saveSettings(
                                settings.copy(
                                    watchPartyNickname = wpNick.trim().ifBlank { null },
                                    watchPartyRelayUrl = wpRelay.trim().ifBlank { null },
                                )
                            )
                            app.showToast("Saved Watch Party defaults")
                        },
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = "Nuvio Android TV v${BuildConfig.VERSION_NAME}",
                        fontSize = 14.sp,
                        color = NuvioColors.TextPrimary,
                        modifier = Modifier.weight(1f),
                    )
                    TvActionButton(text = "Check for APK Updates", primary = true, onClick = { app.checkTvUpdates() })
                    updateInfo?.takeIf { it.updateAvailable }?.let { upd ->
                        TvActionButton(
                            text = "Open Release v${upd.latestVersion}",
                            onClick = {
                                val targetUrl = upd.apkDownloadUrl ?: upd.releaseUrl
                                runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(targetUrl))) }
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsCard(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(NuvioColors.BgCard)
            .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(14.dp))
            .padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(text = title, fontSize = 18.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
        content()
    }
}

@Composable
private fun TvTextField(
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
) {
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        placeholder = { Text(placeholder, color = NuvioColors.TextMuted, fontSize = 13.sp) },
        singleLine = true,
        shape = RoundedCornerShape(10.dp),
        colors = OutlinedTextFieldDefaults.colors(
            focusedBorderColor = NuvioColors.Accent,
            unfocusedBorderColor = NuvioColors.BorderSubtle,
            focusedTextColor = NuvioColors.TextPrimary,
            unfocusedTextColor = NuvioColors.TextPrimary,
            focusedContainerColor = NuvioColors.BgSurface,
            unfocusedContainerColor = NuvioColors.BgSurface,
        ),
        modifier = modifier,
    )
}
