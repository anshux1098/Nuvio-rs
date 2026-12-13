package com.nuvio.tv.player

import androidx.annotation.OptIn
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.mediacodec.MediaCodecInfo
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector
import androidx.media3.exoplayer.mediacodec.MediaCodecUtil

@OptIn(UnstableApi::class)
class DolbyVisionSafeCodecSelector(
    private val mapDv7ToHevc: Boolean,
) : MediaCodecSelector {

    override fun getDecoderInfos(
        mimeType: String,
        requiresSecureDecoder: Boolean,
        requiresTunnelingDecoder: Boolean,
    ): List<MediaCodecInfo> {
        if (mapDv7ToHevc && mimeType == MimeTypes.VIDEO_DOLBY_VISION) {
            val hevcDecoders = MediaCodecUtil.getDecoderInfos(
                MimeTypes.VIDEO_H265,
                requiresSecureDecoder,
                requiresTunnelingDecoder,
            )
            if (hevcDecoders.isNotEmpty()) {
                return hevcDecoders
            }
        }
        return MediaCodecSelector.DEFAULT.getDecoderInfos(
            mimeType,
            requiresSecureDecoder,
            requiresTunnelingDecoder,
        )
    }
}
