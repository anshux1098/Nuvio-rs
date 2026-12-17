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
import androidx.compose.ui.focus.onFocusChanged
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

/**
 * Apple TV monochrome focus button: inverts cleanly to solid white (#F5F5F7) with
 * obsidian black text (#08090C) when focused, with 1.05x elevation and 0.96x press feedback.
 */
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
        else -> Color(0xFFFFFFFF)
    }
    val contentColor = if (primary && enabled) NuvioColors.OnWhite else NuvioColors.TextPrimary
    val focusedContentColor = if (danger) Color.White else NuvioColors.OnWhite

    Surface(
        onClick = { if (enabled) onClick() },
        enabled = enabled,
        modifier = modifier,
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(999.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = container,
            focusedContainerColor = focusedContainer,
            contentColor = contentColor,
            focusedContentColor = focusedContentColor,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, NuvioColors.BorderSubtle)),
            focusedBorder = Border(BorderStroke(2.dp, Color.White)),
        ),
        glow = ClickableSurfaceDefaults.glow(
            focusedGlow = Glow(elevationColor = Color.White.copy(alpha = 0.28f), elevation = 14.dp),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.05f, pressedScale = 0.96f),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            leadingIcon?.invoke()
            Text(
                text = text,
                fontSize = 14.sp,
                fontWeight = FontWeight.Bold,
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
        shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(999.dp)),
        colors = ClickableSurfaceDefaults.colors(
            containerColor = if (selected) Color.White.copy(alpha = 0.22f) else NuvioColors.BgCard,
            focusedContainerColor = Color.White,
            contentColor = NuvioColors.TextPrimary,
            focusedContentColor = NuvioColors.OnWhite,
        ),
        border = ClickableSurfaceDefaults.border(
            border = Border(BorderStroke(1.dp, if (selected) Color.White.copy(alpha = 0.6f) else NuvioColors.BorderSubtle)),
            focusedBorder = Border(BorderStroke(2.dp, Color.White)),
        ),
        scale = ClickableSurfaceDefaults.scale(focusedScale = 1.05f, pressedScale = 0.96f),
    ) {
        Text(
            text = label,
            fontSize = 13.sp,
            fontWeight = if (selected) FontWeight.Bold else FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 15.dp, vertical = 8.dp),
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
    logoUrl: String? = null,
    badge: String? = null,
    reasonLabel: String? = null,
    rank: Int? = null,
    progressFraction: Float? = null,
    isWatched: Boolean = false,
    width: Dp = 154.dp,
    aspectRatio: Float = 2f / 3f,
    onFocused: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        verticalAlignment = Alignment.Bottom,
        horizontalArrangement = Arrangement.spacedBy(if (rank != null) 0.dp else 0.dp),
        modifier = modifier,
    ) {
        if (rank != null) {
            Text(
                text = rank.toString(),
                fontSize = 72.sp,
                fontWeight = FontWeight.Black,
                color = Color.White.copy(alpha = 0.22f),
                modifier = Modifier.padding(bottom = 26.dp, end = 2.dp),
            )
        }
        Surface(
            onClick = onClick,
            onLongClick = onLongClick,
            modifier = Modifier
                .width(width)
                .onFocusChanged { state ->
                    if (state.isFocused) onFocused?.invoke()
                },
            shape = ClickableSurfaceDefaults.shape(RoundedCornerShape(14.dp)),
            colors = ClickableSurfaceDefaults.colors(
                containerColor = NuvioColors.BgCard,
                focusedContainerColor = NuvioColors.BgElevated,
                contentColor = NuvioColors.TextPrimary,
                focusedContentColor = Color.White,
            ),
            border = ClickableSurfaceDefaults.border(
                border = Border(BorderStroke(1.dp, NuvioColors.BorderSubtle)),
                focusedBorder = Border(BorderStroke(2.5.dp, Color.White)),
            ),
            glow = ClickableSurfaceDefaults.glow(
                focusedGlow = Glow(elevationColor = Color.White.copy(alpha = 0.24f), elevation = 18.dp),
            ),
            scale = ClickableSurfaceDefaults.scale(focusedScale = 1.07f, pressedScale = 0.97f),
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
                                    0.5f to Color.Transparent,
                                    1.0f to Color.Black.copy(alpha = 0.78f),
                                )
                            )
                    )
                    if (!logoUrl.isNullOrBlank() && aspectRatio > 1.2f) {
                        AsyncImage(
                            model = logoUrl,
                            contentDescription = title,
                            contentScale = ContentScale.Fit,
                            modifier = Modifier
                                .align(Alignment.BottomStart)
                                .padding(10.dp)
                                .heightIn(max = 36.dp)
                                .widthIn(max = 160.dp),
                        )
                    }
                    if (!reasonLabel.isNullOrBlank()) {
                        Box(
                            modifier = Modifier
                                .align(Alignment.TopStart)
                                .padding(8.dp)
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color.White.copy(alpha = 0.92f))
                                .padding(horizontal = 8.dp, vertical = 3.dp),
                        ) {
                            Text(text = reasonLabel, color = NuvioColors.OnWhite, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                        }
                    } else if (isWatched) {
                        Box(
                            modifier = Modifier
                                .align(Alignment.TopStart)
                                .padding(8.dp)
                                .clip(RoundedCornerShape(999.dp))
                                .background(NuvioColors.Success.copy(alpha = 0.92f))
                                .padding(horizontal = 7.dp, vertical = 2.dp),
                        ) {
                            Text(text = "WATCHED", color = NuvioColors.OnWhite, fontSize = 9.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                    if (!badge.isNullOrBlank()) {
                        Box(
                            modifier = Modifier
                                .align(Alignment.TopEnd)
                                .padding(8.dp)
                                .clip(RoundedCornerShape(999.dp))
                                .background(Color.Black.copy(alpha = 0.76f))
                                .padding(horizontal = 7.dp, vertical = 3.dp),
                        ) {
                            Text(text = badge, color = Color.White, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                        }
                    }
                    if (progressFraction != null && progressFraction > 0f) {
                        LinearProgressIndicator(
                            progress = { progressFraction.coerceIn(0f, 1f) },
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .height(4.dp),
                            color = Color.White,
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
