package com.nuvio.tv.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.*
import com.nuvio.tv.state.NavTab
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.QrPairingDialog
import com.nuvio.tv.ui.components.TvActionButton
import com.nuvio.tv.ui.theme.NuvioColors

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun NuvioTvShell(app: NuvioAppState) {
    val initialized by app.initialized.collectAsState()
    val bootstrapping by app.bootstrapping.collectAsState()
    val initError by app.initError.collectAsState()
    val tab by app.currentTab.collectAsState()
    val activeProfile by app.activeProfile.collectAsState()
    val detail by app.detail.collectAsState()
    val playerTarget by app.playerTarget.collectAsState()
    val toast by app.toastMessage.collectAsState()
    val qrPurpose by app.showQrDialogFor.collectAsState()
    val pairInfo by app.pairServerInfo.collectAsState()
    val lastPair by app.lastPairInput.collectAsState()

    BackHandler(enabled = detail != null && playerTarget == null) {
        app.closeDetail()
    }

    Box(modifier = Modifier.fillMaxSize().background(NuvioColors.BgRoot)) {
        if (!initialized) {
            Column(
                modifier = Modifier.align(Alignment.Center),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Text("NUVIO TV", fontSize = 38.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
                Text(
                    text = initError ?: if (bootstrapping) "Starting Rust streaming engine..." else "Ready",
                    fontSize = 15.sp,
                    color = if (initError != null) NuvioColors.Danger else NuvioColors.TextSecondary,
                )
                if (initError != null) {
                    TvActionButton("Retry Startup", primary = true, onClick = { app.startup() })
                }
            }
        } else if (playerTarget != null) {
            PlayerScreen(app = app, initialTarget = playerTarget!!)
        } else if (detail != null) {
            DetailScreen(app = app)
        } else {
            Row(modifier = Modifier.fillMaxSize()) {
                // Left 10-foot Navigation Rail
                Column(
                    modifier = Modifier
                        .width(205.dp)
                        .fillMaxHeight()
                        .background(NuvioColors.BgSurface)
                        .border(1.dp, NuvioColors.BorderSubtle.copy(alpha = 0.5f))
                        .padding(horizontal = 12.dp, vertical = 20.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(34.dp)
                                .clip(CircleShape)
                                .background(NuvioColors.Accent),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = activeProfile.name.take(1).uppercase(),
                                color = Color(0xFF041216),
                                fontWeight = FontWeight.Bold,
                                fontSize = 16.sp,
                            )
                        }
                        Column {
                            Text("NUVIO TV", fontSize = 16.sp, fontWeight = FontWeight.Bold, color = NuvioColors.Accent)
                            Text(activeProfile.name, fontSize = 12.sp, color = NuvioColors.TextSecondary)
                        }
                    }

                    Spacer(modifier = Modifier.height(6.dp))

                    NavRailItem(NavTab.HOME, Icons.Default.Home, tab == NavTab.HOME) { app.selectTab(NavTab.HOME) }
                    NavRailItem(NavTab.DISCOVER, Icons.Default.Explore, tab == NavTab.DISCOVER) { app.selectTab(NavTab.DISCOVER) }
                    NavRailItem(NavTab.CALENDAR, Icons.Default.CalendarMonth, tab == NavTab.CALENDAR) { app.selectTab(NavTab.CALENDAR) }
                    NavRailItem(NavTab.SEARCH, Icons.Default.Search, tab == NavTab.SEARCH) { app.selectTab(NavTab.SEARCH) }
                    NavRailItem(NavTab.LIBRARY, Icons.Default.Bookmarks, tab == NavTab.LIBRARY) { app.selectTab(NavTab.LIBRARY) }
                    NavRailItem(NavTab.DOWNLOADS, Icons.Default.Download, tab == NavTab.DOWNLOADS) { app.selectTab(NavTab.DOWNLOADS) }
                    NavRailItem(NavTab.ADDONS, Icons.Default.Extension, tab == NavTab.ADDONS) { app.selectTab(NavTab.ADDONS) }
                    Spacer(modifier = Modifier.weight(1f))
                    NavRailItem(NavTab.SETTINGS, Icons.Default.Settings, tab == NavTab.SETTINGS) { app.selectTab(NavTab.SETTINGS) }
                }

                Box(modifier = Modifier.weight(1f).fillMaxHeight()) {
                    when (tab) {
                        NavTab.HOME -> HomeScreen(app)
                        NavTab.DISCOVER -> DiscoverScreen(app)
                        NavTab.CALENDAR -> CalendarScreen(app)
                        NavTab.SEARCH -> SearchScreen(app)
                        NavTab.LIBRARY -> LibraryScreen(app)
                        NavTab.DOWNLOADS -> DownloadsScreen(app)
                        NavTab.ADDONS -> AddonsScreen(app)
                        NavTab.SETTINGS -> SettingsScreen(app)
                    }
                }
            }
        }

        if (qrPurpose != null) {
            QrPairingDialog(
                title = qrPurpose.orEmpty(),
                subtitle = "Scan this QR code with your phone to send URLs cleanly without typing on the TV remote.",
                pairInfo = pairInfo,
                lastReceived = lastPair,
                onDismiss = { app.stopQrPairing() },
            )
        }

        toast?.let { msg ->
            Box(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(24.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(NuvioColors.BgElevated)
                    .border(1.5.dp, NuvioColors.Accent, RoundedCornerShape(10.dp))
                    .padding(horizontal = 16.dp, vertical = 10.dp),
            ) {
                Text(msg, color = NuvioColors.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
        }
    }
}

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
private fun NavRailItem(
    tab: NavTab,
    icon: ImageVector,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(10.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = if (selected) NuvioColors.AccentDim.copy(alpha = 0.45f) else Color.Transparent,
            focusedContainerColor = NuvioColors.Accent,
            contentColor = if (selected) NuvioColors.Accent else NuvioColors.TextPrimary,
            focusedContentColor = Color(0xFF041216),
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, if (selected) NuvioColors.Accent.copy(alpha = 0.5f) else Color.Transparent)),
            focusedBorder = Border(BorderStroke(2.dp, Color.White)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.03f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(icon, contentDescription = tab.label, modifier = Modifier.size(20.dp))
            Text(tab.label, fontSize = 14.sp, fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium)
        }
    }
}
