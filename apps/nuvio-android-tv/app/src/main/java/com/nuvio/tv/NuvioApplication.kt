package com.nuvio.tv

import android.app.Application
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.memory.MemoryCache
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import com.nuvio.tv.bridge.NuvioRustService
import okhttp3.OkHttpClient
import okio.Path.Companion.toOkioPath
import java.io.File
import java.util.concurrent.TimeUnit

class NuvioApplication : Application(), SingletonImageLoader.Factory {

    lateinit var rustService: NuvioRustService
        private set

    override fun onCreate() {
        super.onCreate()
        rustService = NuvioRustService(this)
    }

    override fun newImageLoader(context: android.content.Context): ImageLoader {
        val okHttp = OkHttpClient.Builder()
            .connectTimeout(15, TimeUnit.SECONDS)
            .readTimeout(25, TimeUnit.SECONDS)
            .build()
        return ImageLoader.Builder(context)
            .components {
                add(OkHttpNetworkFetcherFactory(callFactory = { okHttp }))
            }
            .memoryCache {
                MemoryCache.Builder()
                    .maxSizePercent(context, 0.18)
                    .build()
            }
            .diskCache {
                DiskCache.Builder()
                    .directory(File(context.cacheDir, "coil_images").toOkioPath())
                    .maxSizeBytes(120L * 1024L * 1024L)
                    .build()
            }
            .build()
    }
}
