package com.nuvio.tv.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.tv.material3.ExperimentalTvMaterial3Api
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Typography
import androidx.tv.material3.darkColorScheme

/**
 * Apple TV (tvOS) Obsidian + Monochrome White focus palette.
 * Focused buttons invert to crisp white (#F5F5F7) with deep obsidian (#08090C) ink.
 */
object NuvioColors {
    val BgRoot = Color(0xFF08090C)
    val BgSurface = Color(0xFF10131A)
    val BgCard = Color(0xFF151923)
    val BgGlass = Color(0xD912151E)
    val BgElevated = Color(0xFF202634)
    val BorderSubtle = Color(0x2EFFFFFF)
    val Accent = Color(0xFFF5F5F7)
    val AccentDim = Color(0x33FFFFFF)
    val AccentWarm = Color(0xFFF59E0B)
    val Success = Color(0xFF34D399)
    val Danger = Color(0xFFEF4444)
    val TextPrimary = Color(0xFFF5F5F7)
    val TextSecondary = Color(0xFFA1A7B5)
    val TextMuted = Color(0xFF6B7280)
    val OnWhite = Color(0xFF08090C)
}

@OptIn(ExperimentalTvMaterial3Api::class)
private val TvDarkScheme = darkColorScheme(
    primary = NuvioColors.Accent,
    onPrimary = NuvioColors.OnWhite,
    primaryContainer = NuvioColors.BgElevated,
    onPrimaryContainer = NuvioColors.TextPrimary,
    secondary = NuvioColors.AccentWarm,
    onSecondary = Color(0xFF181002),
    background = NuvioColors.BgRoot,
    onBackground = NuvioColors.TextPrimary,
    surface = NuvioColors.BgSurface,
    onSurface = NuvioColors.TextPrimary,
    surfaceVariant = NuvioColors.BgCard,
    onSurfaceVariant = NuvioColors.TextSecondary,
    error = NuvioColors.Danger,
    onError = NuvioColors.TextPrimary,
)

@OptIn(ExperimentalTvMaterial3Api::class)
private val TvTypography = Typography(
    displaySmall = TextStyle(fontSize = 38.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary),
    headlineLarge = TextStyle(fontSize = 28.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary),
    headlineMedium = TextStyle(fontSize = 22.sp, fontWeight = FontWeight.SemiBold, color = NuvioColors.TextPrimary),
    titleLarge = TextStyle(fontSize = 18.sp, fontWeight = FontWeight.SemiBold, color = NuvioColors.TextPrimary),
    titleMedium = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.Medium, color = NuvioColors.TextPrimary),
    bodyLarge = TextStyle(fontSize = 15.sp, fontWeight = FontWeight.Normal, color = NuvioColors.TextPrimary),
    bodyMedium = TextStyle(fontSize = 13.sp, fontWeight = FontWeight.Normal, color = NuvioColors.TextSecondary),
    labelMedium = TextStyle(fontSize = 12.sp, fontWeight = FontWeight.Medium, color = NuvioColors.TextSecondary),
)

@OptIn(ExperimentalTvMaterial3Api::class)
@Composable
fun NuvioTvTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = TvDarkScheme,
        typography = TvTypography,
        content = content,
    )
}
