package com.nuvio.tv.ui.components

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import com.nuvio.tv.model.PlayerLaunchTarget

object ExternalPlayerLauncher {
    val PRESET_PACKAGES = mapOf(
        "vlc" to "org.videolan.vlc",
        "kodi" to "org.xbmc.kodi",
        "just_player" to "com.brouken.player",
        "mx_player" to "com.mxtech.videoplayer.ad",
        "mx_pro" to "com.mxtech.videoplayer.pro",
        "nova" to "org.courville.nova",
    )

    fun buildIntent(
        context: Context,
        target: PlayerLaunchTarget,
        preset: String,
        customPackage: String?,
    ): Intent {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(Uri.parse(target.url), "video/*")
            putExtra("title", target.title)
            putExtra("return_result", true)
            if (target.resumePositionMs > 0L) {
                putExtra("position", target.resumePositionMs.toInt())
                putExtra("from_start", false)
            }
            if (target.headers.isNotEmpty()) {
                val flat = ArrayList<String>(target.headers.size * 2)
                val headersBundle = Bundle()
                target.headers.forEach { (k, v) ->
                    flat.add(k)
                    flat.add(v)
                    headersBundle.putString(k, v)
                }
                putExtra("headers", flat.toTypedArray())
                putExtra("android.media.intent.extra.HTTP_HEADERS", headersBundle)
            }
            val pkg = customPackage?.takeIf { it.isNotBlank() } ?: PRESET_PACKAGES[preset]
            if (!pkg.isNullOrBlank()) {
                setPackage(pkg)
            }
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return if (intent.`package` != null && intent.resolveActivity(context.packageManager) == null) {
            Intent(intent).apply { setPackage(null) }
        } else {
            intent
        }
    }
}
