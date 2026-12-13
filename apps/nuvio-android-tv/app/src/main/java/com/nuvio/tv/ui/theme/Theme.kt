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

object NuvioColors {
    val BgRoot = Color(0xFF090C12)
    val BgSurface = Color(0xFF111723)
    val BgCard = Color(0xFF171F2E)
    val BgGlass = Color(0xCC121927)
    val BgElevated = Color(0xFF1F2A3D)
    val BorderSubtle = Color(0xFF28354C)
    val Accent = Color(0xFF5CE1E6)
    val AccentDim = Color(0xFF2B8C92)
    val AccentWarm = Color(0xFFF59E0B)
    val Success = Color(0xFF22C55E)
    val Danger = Color(0xFFEF4444)
    val TextPrimary = Color(0xFFF1F5F9)
    val TextSecondary = Color(0xFF94A3B8)
    val TextMuted = Color(0xFF64748B)
}

@OptIn(ExperimentalTvMaterial3Api::class)
private val TvDarkScheme = darkColorScheme(
    primary = NuvioColors.Accent,
    onPrimary = Color(0xFF041216),
    primaryContainer = NuvioColors.AccentDim,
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
    displaySmall = TextStyle(fontSize = 36.sp, fontWeight = FontWeight.Bold, color = NuvioColors.TextPrimary),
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
