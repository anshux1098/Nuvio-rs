package com.nuvio.tv

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.lifecycleScope
import com.nuvio.tv.model.PlayerLaunchTarget
import com.nuvio.tv.model.UpsertWatchProgress
import com.nuvio.tv.state.NuvioAppState
import com.nuvio.tv.ui.components.ExternalPlayerLauncher
import com.nuvio.tv.ui.screens.NuvioTvShell
import com.nuvio.tv.ui.theme.NuvioTvTheme
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {

    private lateinit var appState: NuvioAppState
    private var pendingExternalTarget: PlayerLaunchTarget? = null

    private val externalPlayerLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val target = pendingExternalTarget ?: return@registerForActivityResult
        pendingExternalTarget = null
        val data = result.data
        val posMs = data?.getIntExtra("position", -1)?.takeIf { it > 0 }?.toLong()
            ?: data?.getLongExtra("position", -1L)?.takeIf { it > 0L }
            ?: -1L
        val durMs = data?.getIntExtra("duration", -1)?.takeIf { it > 0 }?.toLong()
            ?: data?.getLongExtra("duration", -1L)?.takeIf { it > 0L }
            ?: -1L
        if (posMs > 0L && durMs > 0L) {
            lifecycleScope.launch {
                appState.rust.upsertWatchProgress(
                    UpsertWatchProgress(
                        contentId = target.contentId,
                        contentType = target.contentType,
                        videoId = target.videoId,
                        title = target.title,
                        poster = target.poster,
                        backdrop = target.backdrop,
                        seasonNumber = target.seasonNumber,
                        episodeNumber = target.episodeNumber,
                        episodeTitle = target.episodeTitle,
                        positionMs = posMs,
                        durationMs = durMs,
                        isEnded = (posMs.toDouble() / durMs.toDouble()) >= 0.90,
                        lastUpdatedEpochMs = System.currentTimeMillis(),
                    )
                )
                appState.refreshBootstrap(forceRefresh = false)
            }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val app = application as NuvioApplication
        appState = NuvioAppState(applicationContext, app.rustService)
        appState.handleIncomingIntent(intent)
        appState.startup()

        lifecycleScope.launch {
            appState.externalLaunchRequest.collect { target ->
                val s = appState.settings.value
                val launchIntent = ExternalPlayerLauncher.buildIntent(
                    context = this@MainActivity,
                    target = target,
                    preset = s.externalPlayerPreset,
                    customPackage = s.externalPlayerPath,
                )
                pendingExternalTarget = target
                runCatching { externalPlayerLauncher.launch(launchIntent) }
                    .onFailure {
                        pendingExternalTarget = null
                        appState.showToast("External player not installed, opening built-in player")
                        appState.playerTarget.value = target
                    }
            }
        }

        setContent {
            NuvioTvTheme {
                NuvioTvShell(app = appState)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (::appState.isInitialized) {
            appState.handleIncomingIntent(intent)
        }
    }

    override fun onDestroy() {
        // NuvioApplication owns the singleton rustService; do not shut it down here so warm relaunch works.
        super.onDestroy()
    }
}
