package io.github.hewel.jellypilot.ui

import android.content.res.AssetManager
import android.graphics.Typeface
import android.graphics.fonts.Font as PlatformFont
import android.graphics.fonts.FontFamily as PlatformFontFamily
import android.graphics.fonts.FontStyle
import android.os.Build
import androidx.annotation.RequiresApi
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// Native projection of the shared palette and mobile design roles.
private val DarkColors = darkColorScheme(
  primary = Color(0xFF6366F1), onPrimary = Color.White,
  primaryContainer = Color(0xFF1A1B37), onPrimaryContainer = Color(0xFFE0E2FF),
  secondary = Color(0xFF818CF8), onSecondary = Color(0xFF0B0A24),
  secondaryContainer = Color(0xFF18192F), onSecondaryContainer = Color(0xFF818CF8),
  tertiary = Color(0xFF34D399), onTertiary = Color(0xFF001F16),
  background = Color(0xFF0A0B0E), onBackground = Color.White,
  surface = Color(0xFF15161C), onSurface = Color.White,
  surfaceVariant = Color(0xFF1B1D26), onSurfaceVariant = Color(0xFFA1A1AA),
  surfaceContainerLowest = Color(0xFF0E0F14), surfaceContainerLow = Color(0xFF121318),
  surfaceContainer = Color(0xFF191A21), surfaceContainerHigh = Color(0xFF20222B),
  surfaceContainerHighest = Color(0xFF2A2D38),
  outline = Color(0xFF52525B), outlineVariant = Color(0xFF23262B),
  error = Color(0xFFFF6B7A), onError = Color(0xFF330006),
  errorContainer = Color(0xFF4B1119), onErrorContainer = Color(0xFFFFD9DE),
)
private val LightColors = lightColorScheme(
  primary = Color(0xFF6366F1), onPrimary = Color.White,
  primaryContainer = Color(0xFFE0E2FF), onPrimaryContainer = Color(0xFF1F2152),
  secondary = Color(0xFF4F46E5), onSecondary = Color.White,
  secondaryContainer = Color(0xFFE8E8F9), onSecondaryContainer = Color(0xFF4F46E5),
  tertiary = Color(0xFF047857), onTertiary = Color.White,
  background = Color(0xFFFBFCFD), onBackground = Color(0xFF0F172A),
  surface = Color.White, onSurface = Color(0xFF0F172A),
  surfaceVariant = Color(0xFFE5EAF1), onSurfaceVariant = Color(0xFF64748B),
  surfaceContainerLowest = Color(0xFFFAFAFA), surfaceContainerLow = Color(0xFFF1F5F9),
  surfaceContainer = Color(0xFFE9EDF2), surfaceContainerHigh = Color(0xFFE2E8F0),
  surfaceContainerHighest = Color(0xFFD3DAE4),
  outline = Color(0xFF94A3B8), outlineVariant = Color(0xFFCBD5E1),
  error = Color(0xFFDC2626), onError = Color.White,
  errorContainer = Color(0xFFFFD9DE), onErrorContainer = Color(0xFF4B1119),
)

@Immutable
internal data class BottomNavColors(
  val tint: Color,
  val solid: Color,
  val active: Color,
  val inactive: Color,
  val rim: Color,
  val shadow: Color,
)

@Immutable
internal data class PilotColors(
  val body: Color,
  val metadata: Color,
  val sidebar: Color,
  val favorite: Color,
  val filterSurface: Color,
  val switchOff: Color,
  val accountSurface: Color,
  val settingsSurface: Color,
  val trackSelection: Color,
  val navigation: BottomNavColors,
  val insetMetadata: Color = body,
  val action: Color = Color(0xFF4F46E5),
  val playerScrim: Color = Color(0xB3000000),
)

private val DarkPilot = PilotColors(
  body = Color(0xFFD4D4D8), metadata = DarkColors.onSurfaceVariant, insetMetadata = DarkColors.onSurfaceVariant,
  sidebar = Color(0xFF0F1016), favorite = Color(0xFFF87171), filterSurface = DarkColors.surfaceContainer,
  switchOff = Color(0xFF686B77), accountSurface = DarkColors.surfaceContainer, settingsSurface = DarkColors.surfaceContainerLow,
  trackSelection = Color.White.copy(alpha = 0.06f),
  navigation = BottomNavColors(
    tint = Color(0xFF14161E).copy(alpha = 0.88f), solid = DarkColors.surfaceContainerHigh,
    active = Color(0xFFADB4FF), inactive = Color(0xFFC8CAD4),
    rim = DarkColors.onSurface.copy(alpha = 0.06f),
    shadow = Color.Black.copy(alpha = 0.20f),
  ),
)
private val LightPilot = PilotColors(
  body = Color(0xFF475569), metadata = LightColors.onSurfaceVariant,
  sidebar = LightColors.surfaceContainerLow, favorite = Color(0xFFE11D48), filterSurface = LightColors.surfaceContainerLow,
  switchOff = LightColors.onSurfaceVariant, accountSurface = LightColors.surface, settingsSurface = LightColors.surface,
  trackSelection = LightColors.surfaceContainerHigh,
  navigation = BottomNavColors(
    tint = LightColors.background.copy(alpha = 0.92f), solid = LightColors.surface,
    active = Color(0xFF4338CA), inactive = Color(0xFF344259),
    rim = LightColors.onSurface.copy(alpha = 0.06f),
    shadow = LightColors.onSurface.copy(alpha = 0.08f),
  ),
)
internal val LocalPilotColors = staticCompositionLocalOf { LightPilot }
internal val LocalPilotSheetTitle = staticCompositionLocalOf { TextStyle.Default }

internal val Typography.sectionHeading: TextStyle
  get() = titleSmall.copy(fontSize = 18.sp, lineHeight = 24.sp)

internal object PilotPlayerTokens {
  val foreground = Color.White
  val secondary = Color.White.copy(alpha = 0.85f)
  val metadata = Color.White.copy(alpha = 0.6f)
  val timecode = Color.White.copy(alpha = 0.7f)
  val disabled = Color.White.copy(alpha = 0.3f)
  val rail = Color.White.copy(alpha = 0.18f)
  val minimalRail = Color.White.copy(alpha = 0.22f)
  val border = Color.White.copy(alpha = 0.15f)
  val chip = Color.Black.copy(alpha = 0.6f)
  val notice = Color.Black.copy(alpha = 0.85f)
  val backdrop = Color.Black.copy(alpha = 0.5f)
  val back = Color(0xFF0A0B0E).copy(alpha = 0.4f)
  val play = DarkColors.primary.copy(alpha = 0.65f)
  val active = Color(0xFFADB4FF)
  val muted = Color(0xFFBEC1CE)
  val phoneMeta = Color(0xFFE2E3E9)
  val phoneOff = Color(0xFF858894)
  val onControl = Color(0xFF0A0B0E)
  val hud = Color(0xFF0C0D13).copy(alpha = 0.84f)
  val subtle = Color.White.copy(alpha = 0.10f)
  val track = Color.White.copy(alpha = 0.30f)
  val played = listOf(Color(0xFF6366F1), Color(0xFF9FAAFF))
  val phoneVeil = Color(0xFF030409).copy(alpha = 0.19f)
  val phonePanelSelected = Color(0xFFE3E4FF).copy(alpha = 0.10f)
  val phoneFeedback = Color.Black.copy(alpha = 0.7f)
  val phoneActionDisc = Color.White.copy(alpha = 0.52f)
  val phoneActionRim = Color.White.copy(alpha = 0.24f)
  val seekDisc = Color(0xFF090A0F).copy(alpha = 0.52f)
  val seekDiscRim = Color.White.copy(alpha = 0.13f)
  val lockScrim = listOf(0f to Color(0xE606070C), 0.30f to Color(0xC406070C),
    0.46f to Color(0x7D06070C), 0.71f to Color(0x0006070C))
  val phoneTopScrim = listOf(0f to Color(0xB8020309), 0.4f to Color(0x61020309),
    0.78f to Color(0x14020309), 1f to Color(0x00020309))
  val phoneBottomScrim = listOf(0f to Color(0x0003040A), 0.18f to Color(0x2103040A),
    0.48f to Color(0x7A03040A), 0.72f to Color(0xAA03040A), 1f to Color(0xD603040A))
  val phoneSideScrim = listOf(0f to Color(0x0007080D), 0.15f to Color(0x2E07080D),
    0.35f to Color(0xB5090A0F), 0.60f to Color(0xCB0A0B10), 1f to Color(0xDF0A0B10))
  val phoneCornerScrim = listOf(0f to Color(0xD605060A), 0.28f to Color(0xB306070C),
    0.53f to Color(0x4006070C), 0.71f to Color(0x0006070C))
  val topScrim = Color(0xFF0A0B0E).copy(alpha = 0.65f)
  val bottomScrim = listOf(0f to Color.Transparent, 0.35f to Color.Black.copy(alpha = 0.22f),
    0.65f to Color.Black.copy(alpha = 0.55f), 1f to Color.Black.copy(alpha = 0.82f))
  val minimalScrim = Color.Black.copy(alpha = 0.533f)
  val trackHeight = 4.dp
  val touchTarget = 48.dp
}

private const val Manrope = "fonts/ManropeV5VF.ttf"
private const val MiSans = "fonts/MiSansVF.ttf"

// Android matches on style weight; each font's wght axis controls the actual strokes.
private enum class BrandRole(val style: Int, val manrope: Int, val miSans: Int) {
  SheetTitle(300, 300, 270),
  Regular(400, 400, 330),
  Emphasis(450, 400, 360),
  Action(500, 450, 430),
  Heading(550, 480, 430),
}

@Composable
internal fun PilotTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
  val assets = LocalContext.current.applicationContext.assets
  val chinese = Build.VERSION.SDK_INT < 29 && LocalConfiguration.current.locales[0].language == "zh"
  val (typography, sheetTitle) = remember(assets, chinese) {
    val faces = if (Build.VERSION.SDK_INT >= 29) brandFaces(assets) else null
    fun face(role: BrandRole): TextStyle {
      val weight = FontWeight(role.style)
      val family = faces?.getValue(role) ?: FontFamily(Font(
        if (chinese) MiSans else Manrope, assets, weight,
        variationSettings = FontVariation.Settings(FontVariation.weight(if (chinese) role.miSans else role.manrope)),
      ))
      return TextStyle(fontFamily = family, fontWeight = weight)
    }
    fun TextStyle.at(size: Int, line: Int) = copy(fontSize = size.sp, lineHeight = line.sp)
    val regular = face(BrandRole.Regular)
    val emphasis = face(BrandRole.Emphasis)
    val action = face(BrandRole.Action)
    val heading = face(BrandRole.Heading)
    Typography(
      displayLarge = heading.at(40, 48), displayMedium = heading.at(36, 44),
      displaySmall = heading.at(32, 40), headlineLarge = heading.at(32, 40),
      headlineMedium = heading.at(28, 36), headlineSmall = heading.at(24, 32),
      titleLarge = action.at(20, 28), titleMedium = action.at(16, 24),
      titleSmall = emphasis.at(14, 20), bodyLarge = regular.at(16, 24),
      bodyMedium = regular.at(14, 20), bodySmall = regular.at(12, 16),
      labelLarge = action.at(14, 20), labelMedium = emphasis.at(12, 16),
      labelSmall = regular.at(12, 16),
    ) to face(BrandRole.SheetTitle).at(20, 24)
  }
  CompositionLocalProvider(
    LocalPilotColors provides if (dark) DarkPilot else LightPilot,
    LocalPilotSheetTitle provides sheetTitle,
  ) {
    MaterialTheme(
      colorScheme = if (dark) DarkColors else LightColors,
      typography = typography,
      shapes = Shapes(
        extraSmall = RoundedCornerShape(6.dp), small = RoundedCornerShape(8.dp),
        medium = RoundedCornerShape(12.dp), large = RoundedCornerShape(16.dp),
        extraLarge = RoundedCornerShape(20.dp),
      ),
      content = content,
    )
  }
}

// Compose wraps an already-loaded Typeface as-is. Android's family matcher also
// groups weights by hundreds, so 400/450 and 500/550 must have distinct chains.
private var cachedBrandFaces: Map<BrandRole, FontFamily>? = null

@RequiresApi(29)
@Synchronized
private fun brandFaces(assets: AssetManager): Map<BrandRole, FontFamily> {
  cachedBrandFaces?.let { return it }
  fun PlatformFont.Builder.buildFace(role: BrandRole, axis: Int) =
    setWeight(role.style).setFontVariationSettings("'wght' $axis").build()

  fun PlatformFont.family(role: BrandRole, axis: Int): PlatformFontFamily {
    val font = if (role == BrandRole.Regular) this else {
      val builder = if (Build.VERSION.SDK_INT >= 31) PlatformFont.Builder(this) else PlatformFont.Builder(buffer)
      builder.buildFace(role, axis)
    }
    return PlatformFontFamily.Builder(font).build()
  }
  // Every variation shares the asset's original buffer across Activity recreations.
  val latin = PlatformFont.Builder(assets, Manrope).buildFace(BrandRole.Regular, BrandRole.Regular.manrope)
  val han = PlatformFont.Builder(assets, MiSans).buildFace(BrandRole.Regular, BrandRole.Regular.miSans)
  return BrandRole.entries.associateWith { role ->
    FontFamily(Typeface.CustomFallbackBuilder(latin.family(role, role.manrope))
      .addCustomFallback(han.family(role, role.miSans))
      .setStyle(FontStyle(role.style, FontStyle.FONT_SLANT_UPRIGHT))
      .setSystemFallback("sans-serif").build())
  }.also { cachedBrandFaces = it }
}
