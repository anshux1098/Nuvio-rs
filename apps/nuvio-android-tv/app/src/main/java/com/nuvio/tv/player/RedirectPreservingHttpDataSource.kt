package com.nuvio.tv.player

import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

object RedirectPreservingHttpDataSource {

    // Shared singleton client so connection pool and dispatcher threads are reused across streams.
    private val baseClient: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(25, TimeUnit.SECONDS)
        .writeTimeout(20, TimeUnit.SECONDS)
        .retryOnConnectionFailure(true)
        .followRedirects(true)
        .followSslRedirects(true)
        .build()

    @OptIn(UnstableApi::class)
    fun createFactory(originUrl: String, headers: Map<String, String>): DataSource.Factory {
        val originHost = runCatching { Uri.parse(originUrl).host }.getOrNull()
        val initialHostHeaderMap = headers.filterKeys { k ->
            !k.equals("Host", ignoreCase = true) && !k.equals("Content-Length", ignoreCase = true)
        }
        val client = baseClient.newBuilder()
            .addNetworkInterceptor { chain ->
                val req = chain.request()
                // Strip sensitive auth/cookie headers if redirected onto a different CDN origin host
                if (!originHost.isNullOrBlank() && !req.url.host.equals(originHost, ignoreCase = true)) {
                    val cleaned = req.newBuilder()
                        .removeHeader("Authorization")
                        .removeHeader("Cookie")
                        .build()
                    chain.proceed(cleaned)
                } else {
                    chain.proceed(req)
                }
            }
            .build()

        val userAgent = initialHostHeaderMap.entries
            .firstOrNull { it.key.equals("User-Agent", ignoreCase = true) }
            ?.value ?: "NuvioTV/4.0 (AndroidTV)"

        return OkHttpDataSource.Factory(client)
            .setUserAgent(userAgent)
            .setDefaultRequestProperties(initialHostHeaderMap)
    }
}
