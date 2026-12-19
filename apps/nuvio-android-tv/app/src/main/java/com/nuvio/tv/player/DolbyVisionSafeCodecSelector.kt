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
        // Without the container codec string we cannot distinguish DV Profile 5 from Profile 7.
        // Never blindly remap all Dolby Vision to HEVC (Profile 5 causes purple/green screen);
        // use getDecoderInfosForFormat(...) from MediaCodecVideoRenderer instead.
        return MediaCodecSelector.DEFAULT.getDecoderInfos(
            mimeType,
            requiresSecureDecoder,
            requiresTunnelingDecoder,
        )
    }

    fun getDecoderInfosForFormat(
        mimeType: String?,
        codecs: String?,
        requiresSecureDecoder: Boolean,
        requiresTunnelingDecoder: Boolean,
    ): List<MediaCodecInfo> {
        if (mapDv7ToHevc && mimeType == MimeTypes.VIDEO_DOLBY_VISION && isDolbyVisionProfile7(codecs)) {
            val hevcDecoders = MediaCodecUtil.getDecoderInfos(
                MimeTypes.VIDEO_H265,
                requiresSecureDecoder,
                requiresTunnelingDecoder,
            ).ifEmpty {
                if (requiresTunnelingDecoder) {
                    MediaCodecUtil.getDecoderInfos(MimeTypes.VIDEO_H265, requiresSecureDecoder, false)
                } else emptyList()
            }
            if (hevcDecoders.isNotEmpty()) {
                return hevcDecoders
            }
        }
        return MediaCodecSelector.DEFAULT.getDecoderInfos(
            mimeType.orEmpty(),
            requiresSecureDecoder,
            requiresTunnelingDecoder,
        )
    }

    companion object {
        fun isDolbyVisionProfile7(codecs: String?): Boolean {
            if (codecs.isNullOrBlank()) return false
            val lower = codecs.lowercase()
            return lower.contains("dvhe.07") || lower.contains("dvh1.07")
        }
    }
}
