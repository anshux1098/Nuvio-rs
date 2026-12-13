package com.nuvio.tv.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.*
import coil3.compose.AsyncImage
import com.nuvio.tv.ui.theme.NuvioColors
import java.util.Locale

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun TvActionButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    danger: Boolean = false,
    enabled: Boolean = true,
    leadingIcon: (@Composable () -> Unit)? = null,
) {
    val container = when {
        !enabled -> NuvioColors.BgCard
        danger -> NuvioColors.Danger.copy(alpha = 0.85f)
        primary -> NuvioColors.Accent
        else -> NuvioColors.BgElevated
    }
    val focusedContainer = when {
        !enabled -> NuvioColors.BgCard
        danger -> NuvioColors.Danger
        primary -> Color(0xFF8BF3F7)
        else -> Color(0xFF2B3A55)
    }
    val contentColor = if (primary && enabled) Color(0xFF041216) else NuvioColors.TextPrimary

    Surface(
        onClick = { if (enabled) onClick() },
        enabled = enabled,
        modifier = modifier,
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(10.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = container,
            focusedContainerColor = focusedContainer,
            contentColor = contentColor,
            focusedContentColor = contentColor,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, NuvioColors.BorderSubtle)),
            focusedBorder = Border(BorderStroke(2.dp, NuvioColors.Accent)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.04f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            leadingIcon?.invoke()
            Text(
                text = text,
                fontSize = 14.sp,
                fontWeight = if (primary) FontWeight.Bold else FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun TvChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        onClick = onClick,
        modifier = modifier,
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(20.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = if (selected) NuvioColors.AccentDim else NuvioColors.BgCard,
            focusedContainerColor = NuvioColors.Accent,
            contentColor = NuvioColors.TextPrimary,
            focusedContentColor = Color(0xFF041216),
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, if (selected) NuvioColors.Accent else NuvioColors.BorderSubtle)),
            focusedBorder = Border(BorderStroke(2.dp, Color.White)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.05f),
    ) {
        Text(
            text = label,
            fontSize = 13.sp,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            maxLines = 1,
        )
    }
}

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun TvPosterCard(
    title: String,
    subtitle: String? = null,
    imageUrl: String? = null,
    badge: String? = null,
    progressFraction: Float? = null,
    isWatched: Boolean = false,
    width: Dp = 152.dp,
    aspectRatio: Float = 2f / 3f,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        onClick = onClick,
        modifier = modifier.width(width),
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(12.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = NuvioColors.BgCard,
            focusedContainerColor = NuvioColors.BgElevated,
            contentColor = NuvioColors.TextPrimary,
            focusedContentColor = NuvioColors.TextPrimary,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, NuvioColors.BorderSubtle.copy(alpha = 0.6f))),
            focusedBorder = Border(BorderStroke(2.5.dp, NuvioColors.Accent)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.06f),
    ) {
        Column {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .aspectRatio(aspectRatio)
                    .background(NuvioColors.BgSurface),
            ) {
                if (!imageUrl.isNullOrBlank()) {
                    AsyncImage(
                        model = imageUrl,
                        contentDescription = title,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize(),
                    )
                } else {
                    Box(
                        modifier = Modifier.fillMaxSize(),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = title.take(2).uppercase(Locale.US),
                            color = NuvioColors.TextMuted,
                            fontWeight = FontWeight.Bold,
                            fontSize = 24.sp,
                        )
                    }
                }
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(
                            Brush.verticalGradient(
                                0.55f to Color.Transparent,
                                1.0f to Color.Black.copy(alpha = 0.72f),
                            )
                        )
                )
                if (!badge.isNullOrBlank()) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.TopEnd)
                            .padding(8.dp)
                            .clip(RoundedCornerShape(6.dp))
                            .background(Color.Black.copy(alpha = 0.78f))
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(text = badge, color = NuvioColors.Accent, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                    }
                }
                if (isWatched) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.TopStart)
                            .padding(8.dp)
                            .clip(RoundedCornerShape(6.dp))
                            .background(NuvioColors.Success.copy(alpha = 0.9f))
                            .padding(horizontal = 6.dp, vertical = 2.dp),
                    ) {
                        Text(text = "WATCHED", color = Color.Black, fontSize = 9.sp, fontWeight = FontWeight.Bold)
                    }
                }
                if (progressFraction != null && progressFraction > 0f) {
                    LinearProgressIndicator(
                        progress = { progressFraction.coerceIn(0f, 1f) },
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .fillMaxWidth()
                            .height(4.dp),
                        color = NuvioColors.Accent,
                        trackColor = Color.White.copy(alpha = 0.25f),
                    )
                }
            }
            Column(modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp)) {
                Text(
                    text = title,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = NuvioColors.TextPrimary,
                )
                if (!subtitle.isNullOrBlank()) {
                    Text(
                        text = subtitle,
                        fontSize = 11.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        color = NuvioColors.TextSecondary,
                    )
                }
            }
        }
    }
}

fun formatBytes(bytes: Long?): String {
    if (bytes == null || bytes <= 0L) return ""
    val gib = bytes.toDouble() / (1024.0 * 1024.0 * 1024.0)
    if (gib >= 1.0) return String.format(Locale.US, "%.2f GB", gib)
    val mib = bytes.toDouble() / (1024.0 * 1024.0)
    return String.format(Locale.US, "%.0f MB", mib)
}

fun formatDurationMs(ms: Long): String {
    val totalSec = (ms / 1000L).coerceAtLeast(0L)
    val h = totalSec / 3600L
    val m = (totalSec % 3600L) / 60L
    val s = totalSec % 60L
    return if (h > 0L) {
        String.format(Locale.US, "%d:%02d:%02d", h, m, s)
    } else {
        String.format(Locale.US, "%02d:%02d", m, s)
    }
}
