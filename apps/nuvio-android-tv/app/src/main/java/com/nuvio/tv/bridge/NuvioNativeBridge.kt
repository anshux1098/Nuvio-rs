package com.nuvio.tv.bridge

import android.content.Context

object NuvioNativeBridge {
    init {
        System.loadLibrary("nuvio_mobile_ffi")
    }

    interface Callback {
        fun onRpcResult(id: String, ok: Boolean, payload: String)
        fun onEvent(eventName: String, payloadJson: String)
    }

    external fun nativeInit(
        context: Context,
        dbPath: String,
        cacheDir: String,
        downloadsDir: String,
        imageCacheMaxBytes: Long,
        callback: Callback,
    ): String

    external fun nativeInvokeAsync(
        requestId: String,
        command: String,
        argsJson: String,
        callback: Callback,
    )

    external fun nativeShutdown()
}
