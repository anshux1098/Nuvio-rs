package com.nuvio.tv.ui.screens

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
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
import androidx.compose.ui.graphics.Color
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
import com.nuvio.tv.util.QrCodeGenerator
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private enum class TvSettingsTab(val label: String, val hint: String) {
    GENERAL("General", "Playback & browsing"),
    SUBTITLES("Subtitles & Audio", "Languages & text size"),
    ACCOUNTS("Accounts & Profiles", "Profiles & Trakt"),
    ABOUT("About & Updates", "Version & storage"),
    ADVANCED("Advanced", "Troubleshooting & TV tuning"),
}

private val TV_LANGUAGE_PRESETS = listOf(
    null to "Auto",
    "eng" to "English",
    "spa" to "Spanish",
    "fre" to "French",
    "ger" to "German",
    "ita" to "Italian",
    "por" to "Portuguese",
    "jpn" to "Japanese",
    "kor" to "Korean",
    "hin" to "Hindi",
    "rus" to "Russian",
    "ara" to "Arabic",
    "chi" to "Chinese",
)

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
    val hoInfo by app.handoffInfo.collectAsState()

    var activeTab by remember { mutableStateOf(TvSettingsTab.GENERAL) }
    var showCustomTraktKeys by remember { mutableStateOf(false) }
    var showAddProfile by remember { mutableStateOf(false) }
    var newProfileName by remember { mutableStateOf("") }
    var sharePrimaryAddons by remember { mutableStateOf(true) }
    var customPkg by remember(settings.externalPlayerPath) { mutableStateOf(settings.externalPlayerPath.orEmpty()) }
    var traktClientId by remember { mutableStateOf("") }
    var traktClientSecret by remember { mutableStateOf("") }
    var wpNick by remember(settings.watchPartyNickname) { mutableStateOf(settings.watchPartyNickname.orEmpty()) }
    var wpRelay by remember(settings.watchPartyRelayUrl) { mutableStateOf(settings.watchPartyRelayUrl.orEmpty()) }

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

    val dlDir = dlSnap.downloadsDir
    var freeSpaceLabel by remember(dlDir) { mutableStateOf("checking...") }
    LaunchedEffect(dlDir) {
        freeSpaceLabel = withContext(Dispatchers.IO) { app.getFreeSpaceLabel(dlDir) }
    }

    Row(
        modifier = Modifier
            .fillMaxSize()
            .background(NuvioColors.BgRoot)
            .padding(start = 24.dp, end = 48.dp, top = 27.dp, bottom = 27.dp),
        horizontalArrangement = Arrangement.spacedBy(24.dp),
    ) {
        // Left Category Rail
        Column(
            modifier = Modifier.width(210.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = "Settings",
                fontSize = 26.sp,
                fontWeight = FontWeight.Bold,
                color = NuvioColors.TextPrimary,
                modifier = Modifier.padding(bottom = 4.dp),
            )
            Text(
                text = "Profile: ${activeProfile.name}",
                fontSize = 12.sp,
                color = NuvioColors.TextSecondary,
                modifier = Modifier.padding(bottom = 8.dp),
            )
            TvSettingsTab.entries.forEach { tab ->
                val selected = activeTab == tab
                TvChip(
                    label = if (selected) "● ${tab.label}" else tab.label,
                    selected = selected,
                    onClick = { activeTab = tab },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        // Right Content Pane
        LazyColumn(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight(),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            contentPadding = PaddingValues(bottom = 36.dp),
        ) {
            when (activeTab) {
                TvSettingsTab.GENERAL -> {
                    item(key = "gen_playback") {
                        SettingsCard("Playback", "Simple defaults that work great on any TV.") {
                            TvChip(
                                label = "Auto-Pick Best Stream: ${if (settings.autoSelectEnabled) "ON" else "OFF"}",
                                selected = settings.autoSelectEnabled,
                                onClick = { app.saveSettings(settings.copy(autoSelectEnabled = !settings.autoSelectEnabled)) },
                            )
                            if (settings.autoSelectEnabled) {
                                Text("Max Quality", fontSize = 13.sp, color = NuvioColors.TextSecondary)
                                LazyRow(
                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    contentPadding = PaddingValues(vertical = 4.dp),
                                ) {
                                    items(
                                        listOf("any" to "Best", "2160p" to "4K", "1080p" to "1080p", "720p" to "720p"),
                                        key = { it.first },
                                    ) { (value, label) ->
                                        TvChip(
                                            label = label,
                                            selected = settings.autoSelectMaxResolution == value,
                                            onClick = { app.saveSettings(settings.copy(autoSelectMaxResolution = value)) },
                                        )
                                    }
                                }
                                TvChip(
                                    label = "Fast-Start Loading Screen: ${if (settings.instantPlayMode) "ON" else "OFF"}",
                                    selected = settings.instantPlayMode,
                                    onClick = { app.saveSettings(settings.copy(instantPlayMode = !settings.instantPlayMode)) },
                                )
                            }
                            TvChip(
                                label = "Skip Intros & Credits: ${if (settings.skipIntroEnabled) "ON" else "OFF"}",
                                selected = settings.skipIntroEnabled,
                                onClick = { app.saveSettings(settings.copy(skipIntroEnabled = !settings.skipIntroEnabled)) },
                            )
                            TvChip(
                                label = "Hide Episode Spoilers: ${if (settings.blurUnwatchedEpisodes) "ON" else "OFF"}",
                                selected = settings.blurUnwatchedEpisodes,
                                onClick = { app.saveSettings(settings.copy(blurUnwatchedEpisodes = !settings.blurUnwatchedEpisodes)) },
                            )
                        }
                    }

                    item(key = "gen_home") {
                        SettingsCard("Home & Browsing", "Choose how fast previews appear while scrolling.") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(
                                    listOf("fast" to "Previews: Fast", "cinema" to "Previews: Slow", "off" to "Previews: Off"),
                                    key = { it.first },
                                ) { (id, label) ->
                                    TvChip(
                                        label = label,
                                        selected = settings.hoverPreviewMode == id,
                                        onClick = { app.saveSettings(settings.copy(hoverPreviewMode = id)) },
                                    )
                                }
                            }
                        }
                    }
                }

                TvSettingsTab.SUBTITLES -> {
                    item(key = "sub_audio_lang") {
                        SettingsCard("Audio Language", "Preferred spoken language when available.") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(TV_LANGUAGE_PRESETS, key = { "a_${it.first ?: "auto"}" }) { (code, label) ->
                                    TvChip(
                                        label = label,
                                        selected = (settings.preferredAudioLang?.takeIf { it.isNotBlank() } == code),
                                        onClick = { app.saveSettings(settings.copy(preferredAudioLang = code)) },
                                    )
                                }
                            }
                        }
                    }

                    item(key = "sub_lang") {
                        SettingsCard("Subtitle Language", "Preferred subtitle language when available.") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(TV_LANGUAGE_PRESETS, key = { "s_${it.first ?: "auto"}" }) { (code, label) ->
                                    TvChip(
                                        label = label,
                                        selected = (settings.preferredSubtitleLang?.takeIf { it.isNotBlank() } == code),
                                        onClick = { app.saveSettings(settings.copy(preferredSubtitleLang = code)) },
                                    )
                                }
                            }
                            TvChip(
                                label = "Smart Rewind Subtitles (15s): ${if (settings.smartRewindSubtitles) "ON" else "OFF"}",
                                selected = settings.smartRewindSubtitles,
                                onClick = { app.saveSettings(settings.copy(smartRewindSubtitles = !settings.smartRewindSubtitles)) },
                            )
                        }
                    }

                    item(key = "sub_style") {
                        SettingsCard("Text Style", "Adjust how subtitles look on your TV screen.") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(
                                    listOf(18f to "Small", 22f to "Medium", 26f to "Large", 32f to "XL"),
                                    key = { it.first },
                                ) { (sz, label) ->
                                    TvChip(
                                        label = label,
                                        selected = settings.subtitleStyle.fontSize == sz,
                                        onClick = {
                                            app.saveSettings(
                                                settings.copy(subtitleStyle = settings.subtitleStyle.copy(fontSize = sz))
                                            )
                                        },
                                    )
                                }
                            }
                            TvChip(
                                label = "Bold Text: ${if (settings.subtitleStyle.bold) "ON" else "OFF"}",
                                selected = settings.subtitleStyle.bold,
                                onClick = {
                                    app.saveSettings(
                                        settings.copy(subtitleStyle = settings.subtitleStyle.copy(bold = !settings.subtitleStyle.bold))
                                    )
                                },
                            )
                        }
                    }
                }

                TvSettingsTab.ACCOUNTS -> {
                    item(key = "acc_profiles") {
                        SettingsCard("Profiles (Up to 6)", "Separate watch history, library, and subtitle settings.") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(profiles, key = { it.profileIndex }) { p ->
                                    TvChip(
                                        label = if (p.profileIndex == activeProfile.profileIndex) "${p.name} (Active)" else p.name,
                                        selected = p.profileIndex == activeProfile.profileIndex,
                                        onClick = { app.switchProfile(p.profileIndex) },
                                    )
                                }
                            }
                            LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                if (profiles.size < 6) {
                                    item {
                                        TvActionButton(
                                            text = if (showAddProfile) "Cancel" else "+ New Profile",
                                            onClick = { showAddProfile = !showAddProfile },
                                        )
                                    }
                                }
                                if (activeProfile.profileIndex != 1) {
                                    item {
                                        TvActionButton(
                                            text = "Delete ${activeProfile.name}",
                                            danger = true,
                                            onClick = { app.deleteProfile(activeProfile.profileIndex) },
                                        )
                                    }
                                }
                            }
                            if (showAddProfile && profiles.size < 6) {
                                TvTextField(
                                    value = newProfileName,
                                    onValueChange = { newProfileName = it },
                                    placeholder = "Profile name",
                                    modifier = Modifier.fillMaxWidth(),
                                )
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                    item {
                                        TvChip(
                                            label = "Share Main Addons: ${if (sharePrimaryAddons) "ON" else "OFF"}",
                                            selected = sharePrimaryAddons,
                                            onClick = { sharePrimaryAddons = !sharePrimaryAddons },
                                        )
                                    }
                                    item {
                                        TvActionButton(
                                            text = "Create Profile",
                                            primary = true,
                                            onClick = {
                                                val name = newProfileName.trim()
                                                if (name.isNotEmpty()) {
                                                    app.createProfile(name, sharePrimaryAddons)
                                                    newProfileName = ""
                                                    showAddProfile = false
                                                }
                                            },
                                        )
                                    }
                                }
                            }
                        }
                    }

                    item(key = "acc_trakt") {
                        SettingsCard("Trakt Sync", "Sync your watched movies, episodes, and watchlist.") {
                            Text(
                                text = if (traktConnected) "Connected to Trakt" else "Not connected",
                                fontSize = 14.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = if (traktConnected) NuvioColors.Success else NuvioColors.TextSecondary,
                            )
                            if (!traktConnected) {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                    item {
                                        TvActionButton(
                                            text = "Connect Trakt",
                                            primary = true,
                                            onClick = {
                                                app.startTraktDeviceAuth(traktClientId.trim(), traktClientSecret.trim())
                                            },
                                        )
                                    }
                                    item {
                                        TvActionButton(
                                            text = if (showCustomTraktKeys) "Hide API Keys" else "Custom API Keys",
                                            onClick = { showCustomTraktKeys = !showCustomTraktKeys },
                                        )
                                    }
                                }
                                if (showCustomTraktKeys) {
                                    TvTextField(traktClientId, { traktClientId = it }, "Optional Trakt Client ID", Modifier.fillMaxWidth())
                                    TvTextField(traktClientSecret, { traktClientSecret = it }, "Optional Trakt Client Secret", Modifier.fillMaxWidth())
                                }
                                traktDevice?.let { code ->
                                    val qrBitmap = remember(code.verificationUrl) {
                                        QrCodeGenerator.generateImageBitmap(code.verificationUrl, 280)
                                    }
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(12.dp))
                                            .background(NuvioColors.BgSurface)
                                            .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(12.dp))
                                            .padding(14.dp),
                                        horizontalArrangement = Arrangement.spacedBy(18.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        if (qrBitmap != null) {
                                            Box(
                                                modifier = Modifier
                                                    .size(140.dp)
                                                    .clip(RoundedCornerShape(10.dp))
                                                    .background(Color.White)
                                                    .padding(6.dp),
                                                contentAlignment = Alignment.Center,
                                            ) {
                                                Image(
                                                    bitmap = qrBitmap,
                                                    contentDescription = "Trakt verification QR code",
                                                    modifier = Modifier.fillMaxSize(),
                                                )
                                            }
                                        }
                                        Column(
                                            modifier = Modifier.weight(1f),
                                            verticalArrangement = Arrangement.spacedBy(8.dp),
                                        ) {
                                            Text(
                                                text = "Scan QR or visit ${code.verificationUrl}",
                                                fontSize = 14.sp,
                                                color = NuvioColors.TextSecondary,
                                            )
                                            Text(
                                                text = code.userCode,
                                                fontSize = 28.sp,
                                                fontWeight = FontWeight.Black,
                                                letterSpacing = 2.sp,
                                                color = NuvioColors.Accent,
                                            )
                                            Text(
                                                text = "Enter this code on your phone to authorize Trakt sync.",
                                                fontSize = 12.sp,
                                                color = NuvioColors.TextMuted,
                                            )
                                        }
                                    }
                                }
                                traktPollMsg?.let { Text(text = it, fontSize = 13.sp, color = NuvioColors.AccentWarm) }
                            } else {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                    item { TvActionButton(text = "Sync Now", primary = true, onClick = { app.syncTraktNow() }) }
                                    item { TvActionButton(text = "Disconnect", danger = true, onClick = { app.disconnectTrakt() }) }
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

                    item(key = "acc_wp") {
                        SettingsCard("Watch Party Name", "Shown to friends when watching together.") {
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                TvTextField(wpNick, { wpNick = it }, "Display name", Modifier.weight(1f))
                                TvActionButton(
                                    text = "Save",
                                    primary = true,
                                    onClick = {
                                        app.saveSettings(settings.copy(watchPartyNickname = wpNick.trim().ifBlank { null }))
                                        app.showToast("Saved Watch Party name")
                                    },
                                )
                            }
                        }
                    }
                }

                TvSettingsTab.ABOUT -> {
                    item(key = "about_version") {
                        SettingsCard("Nuvio Android TV", "Media player shell — bring your own addons & local files.") {
                            Text(
                                text = "Version ${BuildConfig.VERSION_NAME}",
                                fontSize = 18.sp,
                                fontWeight = FontWeight.Bold,
                                color = NuvioColors.TextPrimary,
                            )
                            LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                item {
                                    TvActionButton(
                                        text = "Check for Updates",
                                        primary = true,
                                        onClick = { app.checkTvUpdates() },
                                    )
                                }
                                updateInfo?.takeIf { it.updateAvailable }?.let { upd ->
                                    item {
                                        TvActionButton(
                                            text = "Get v${upd.latestVersion}",
                                            onClick = {
                                                val targetUrl = upd.apkDownloadUrl ?: upd.releaseUrl
                                                runCatching {
                                                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(targetUrl)))
                                                }.onFailure {
                                                    app.showToast("No browser available to open release")
                                                }
                                            },
                                        )
                                    }
                                }
                            }
                        }
                    }

                    item(key = "about_storage") {
                        SettingsCard("Storage", "Temporary files and free space on this TV.") {
                            Text(
                                text = "Available space: $freeSpaceLabel",
                                fontSize = 14.sp,
                                color = NuvioColors.TextPrimary,
                            )
                            Text(
                                text = "Temporary streaming cache: ${formatBytes(cacheStats.sizeBytes).ifBlank { "0 MB" }}",
                                fontSize = 13.sp,
                                color = NuvioColors.TextSecondary,
                            )
                            TvActionButton(
                                text = "Clear Cache",
                                danger = true,
                                onClick = { app.clearTorrentCache() },
                            )
                        }
                    }
                }

                TvSettingsTab.ADVANCED -> {
                    item(key = "adv_note") {
                        Text(
                            text = "For troubleshooting and power users. Default values work best on most TVs.",
                            fontSize = 13.sp,
                            color = NuvioColors.AccentWarm,
                            modifier = Modifier.padding(horizontal = 4.dp),
                        )
                    }

                    item(key = "adv_video") {
                        SettingsCard("Video & Hardware Tuning") {
                            Text("Buffer Profile", fontSize = 13.sp, color = NuvioColors.TextSecondary)
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(TvBufferProfile.entries, key = { it.id }) { profile ->
                                    TvChip(
                                        label = profile.label,
                                        selected = tvPrefs.bufferProfileId == profile.id,
                                        onClick = { app.updateTvPrefs { it.copy(bufferProfileId = profile.id) } },
                                    )
                                }
                            }
                            Text("Auto Frame Rate (HDMI Refresh Match)", fontSize = 13.sp, color = NuvioColors.TextSecondary)
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(AutoFrameRateMode.entries, key = { it.id }) { mode ->
                                    TvChip(
                                        label = mode.label,
                                        selected = tvPrefs.autoFrameRateModeId == mode.id,
                                        onClick = { app.updateTvPrefs { it.copy(autoFrameRateModeId = mode.id) } },
                                    )
                                }
                            }
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                item {
                                    TvChip(
                                        label = "DV Profile 7 Fallback: ${if (settings.mapDv7ToHevc) "ON" else "OFF"}",
                                        selected = settings.mapDv7ToHevc,
                                        onClick = { app.saveSettings(settings.copy(mapDv7ToHevc = !settings.mapDv7ToHevc)) },
                                    )
                                }
                                item {
                                    TvChip(
                                        label = "Tunneled Playback: ${if (tvPrefs.tunnelingEnabled) "ON" else "OFF"}",
                                        selected = tvPrefs.tunnelingEnabled,
                                        onClick = { app.updateTvPrefs { it.copy(tunnelingEnabled = !it.tunnelingEnabled) } },
                                    )
                                }
                                item {
                                    TvChip(
                                        label = "Ambient Glow: ${if (settings.ambientTintEnabled) "ON" else "OFF"}",
                                        selected = settings.ambientTintEnabled,
                                        onClick = { app.saveSettings(settings.copy(ambientTintEnabled = !settings.ambientTintEnabled)) },
                                    )
                                }
                            }
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(listOf("fit", "zoom", "stretch"), key = { it }) { mode ->
                                    TvChip(
                                        label = "Aspect: ${mode.uppercase()}",
                                        selected = settings.defaultAspectMode == mode,
                                        onClick = { app.saveSettings(settings.copy(defaultAspectMode = mode)) },
                                    )
                                }
                            }
                        }
                    }

                    item(key = "adv_streams") {
                        SettingsCard("Stream Rules & P2P Engine") {
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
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
                                        label = "Exclude HDR: ${if (settings.autoSelectExcludeHdr) "ON" else "OFF"}",
                                        selected = settings.autoSelectExcludeHdr,
                                        onClick = { app.saveSettings(settings.copy(autoSelectExcludeHdr = !settings.autoSelectExcludeHdr)) },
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
                            TvChip(
                                label = "Hide Sound Descriptions (SDH): ${if (settings.subtitleStyle.stripSdh) "ON" else "OFF"}",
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
                    }

                    item(key = "adv_connections") {
                        SettingsCard("Connections & External Player") {
                            Text(
                                text = hoInfo?.let { "LAN Handoff Listening: ${it.receiveUrl}" }
                                    ?: "LAN Handoff Receiver: Off",
                                fontSize = 13.sp,
                                color = NuvioColors.TextSecondary,
                            )
                            TvActionButton(
                                text = if (hoInfo != null) "Stop Receiver" else "Start Receiver",
                                primary = hoInfo == null,
                                onClick = { app.toggleHandoffReceiver() },
                            )
                            Text("External Player", fontSize = 13.sp, color = NuvioColors.TextSecondary)
                            LazyRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                contentPadding = PaddingValues(vertical = 4.dp),
                            ) {
                                items(
                                    listOf("none", "vlc", "kodi", "just_player", "mx_player", "mx_pro", "nova"),
                                    key = { it },
                                ) { preset ->
                                    TvChip(
                                        label = preset.replace('_', ' ').uppercase(),
                                        selected = settings.externalPlayerPreset == preset,
                                        onClick = { app.saveSettings(settings.copy(externalPlayerPreset = preset)) },
                                    )
                                }
                            }
                            if (settings.externalPlayerPreset != "none" || !settings.externalPlayerPath.isNullOrBlank()) {
                                Row(
                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    TvTextField(customPkg, { customPkg = it }, "Custom package (optional)", Modifier.weight(1f))
                                    TvActionButton(
                                        text = "Save",
                                        onClick = {
                                            app.saveSettings(settings.copy(externalPlayerPath = customPkg.trim().ifBlank { null }))
                                            app.showToast("Saved external player package")
                                        },
                                    )
                                }
                            }
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                TvTextField(wpRelay, { wpRelay = it }, "Optional Watch Party relay URL", Modifier.weight(1f))
                                TvActionButton(
                                    text = "Save",
                                    onClick = {
                                        app.saveSettings(settings.copy(watchPartyRelayUrl = wpRelay.trim().ifBlank { null }))
                                        app.showToast("Saved relay URL")
                                    },
                                )
                            }
                        }
                    }

                    item(key = "adv_backup") {
                        SettingsCard("Backup (.json)") {
                            LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                item {
                                    TvActionButton(
                                        text = "Export Backup",
                                        onClick = {
                                            runCatching { exportBackupLauncher.launch("nuvio-tv-backup.json") }
                                                .onFailure { app.showToast("No file picker available on this TV") }
                                        },
                                    )
                                }
                                item {
                                    TvActionButton(
                                        text = "Import Backup",
                                        onClick = {
                                            runCatching { importBackupLauncher.launch(arrayOf("application/json", "*/*")) }
                                                .onFailure { app.showToast("No file picker available on this TV") }
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsCard(
    title: String,
    subtitle: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(16.dp))
            .background(NuvioColors.BgCard)
            .border(1.dp, NuvioColors.BorderSubtle, RoundedCornerShape(16.dp))
            .padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(text = title, fontSize = 18.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary)
            subtitle?.let {
                Text(text = it, fontSize = 12.sp, color = NuvioColors.TextSecondary)
            }
        }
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
