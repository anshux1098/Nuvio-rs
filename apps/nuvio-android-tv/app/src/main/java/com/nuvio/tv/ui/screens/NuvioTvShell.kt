package com.nuvio.tv.ui.screens

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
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

    val saveableStateHolder = rememberSaveableStateHolder()
    var railFocused by remember { mutableStateOf(false) }
    val railWidth by animateDpAsState(
        targetValue = if (railFocused) 214.dp else 72.dp,
        animationSpec = tween(durationMillis = 200),
        label = "railWidth",
    )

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
                Text("NUVIO TV", fontSize = 40.sp, fontWeight = FontWeight.Bold, color = Color.White)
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
            // Box layout with constant 72dp start padding so expanding the floating glass
            // sidebar NEVER re-measures or re-layouts HomeScreen/LazyColumn on every frame.
            Box(modifier = Modifier.fillMaxSize()) {
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(start = 72.dp),
                ) {
                    saveableStateHolder.SaveableStateProvider(tab.name) {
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

                // Apple TV Collapsible Floating Glass Sidebar (72dp collapsed -> 214dp overlay on focus)
                Column(
                    modifier = Modifier
                        .align(Alignment.CenterStart)
                        .zIndex(10f)
                        .width(railWidth)
                        .fillMaxHeight()
                        .background(NuvioColors.BgGlass)
                        .border(1.dp, NuvioColors.BorderSubtle)
                        .onFocusChanged { railFocused = it.hasFocus }
                        .padding(horizontal = 10.dp, vertical = 27.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 8.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(34.dp)
                                .clip(CircleShape)
                                .background(Color.White),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = activeProfile.name.take(1).uppercase(),
                                color = NuvioColors.OnWhite,
                                fontWeight = FontWeight.Black,
                                fontSize = 16.sp,
                            )
                        }
                        if (railFocused) {
                            Column {
                                Text("NUVIO", fontSize = 15.sp, fontWeight = FontWeight.Black, color = Color.White)
                                Text(
                                    activeProfile.name,
                                    fontSize = 11.sp,
                                    color = NuvioColors.TextSecondary,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }

                    Spacer(modifier = Modifier.height(6.dp))

                    NavRailItem(NavTab.HOME, Icons.Default.Home, tab == NavTab.HOME, railFocused) { app.selectTab(NavTab.HOME) }
                    NavRailItem(NavTab.DISCOVER, Icons.Default.Explore, tab == NavTab.DISCOVER, railFocused) { app.selectTab(NavTab.DISCOVER) }
                    NavRailItem(NavTab.CALENDAR, Icons.Default.CalendarMonth, tab == NavTab.CALENDAR, railFocused) { app.selectTab(NavTab.CALENDAR) }
                    NavRailItem(NavTab.SEARCH, Icons.Default.Search, tab == NavTab.SEARCH, railFocused) { app.selectTab(NavTab.SEARCH) }
                    NavRailItem(NavTab.LIBRARY, Icons.Default.Bookmarks, tab == NavTab.LIBRARY, railFocused) { app.selectTab(NavTab.LIBRARY) }
                    NavRailItem(NavTab.DOWNLOADS, Icons.Default.Download, tab == NavTab.DOWNLOADS, railFocused) { app.selectTab(NavTab.DOWNLOADS) }
                    NavRailItem(NavTab.ADDONS, Icons.Default.Extension, tab == NavTab.ADDONS, railFocused) { app.selectTab(NavTab.ADDONS) }
                    Spacer(modifier = Modifier.weight(1f))
                    NavRailItem(NavTab.SETTINGS, Icons.Default.Settings, tab == NavTab.SETTINGS, railFocused) { app.selectTab(NavTab.SETTINGS) }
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
                    .padding(horizontal = 48.dp, vertical = 27.dp)
                    .clip(RoundedCornerShape(999.dp))
                    .background(Color.White)
                    .padding(horizontal = 18.dp, vertical = 10.dp),
            ) {
                Text(msg, color = NuvioColors.OnWhite, fontSize = 13.sp, fontWeight = FontWeight.Bold)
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
    expanded: Boolean,
    onClick: () -> Unit,
) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth(),
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(12.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = if (selected) Color.White.copy(alpha = 0.16f) else Color.Transparent,
            focusedContainerColor = Color.White,
            contentColor = if (selected) Color.White else NuvioColors.TextSecondary,
            focusedContentColor = NuvioColors.OnWhite,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, Color.Transparent)),
            focusedBorder = Border(BorderStroke(2.dp, Color.White)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.04f, pressedScale = 0.96f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(icon, contentDescription = tab.label, modifier = Modifier.size(20.dp))
            if (expanded) {
                Text(
                    tab.label,
                    fontSize = 14.sp,
                    fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
