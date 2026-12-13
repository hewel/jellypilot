package io.github.hewel.jellypilot.ui

import android.graphics.Bitmap
import android.util.LruCache
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.scale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal data class LightHeroAtmosphere(
  val titleShadow: Color,
  val liftMid: Color,
  val mist: Color,
  val reflectionMid: Color,
  val reflectionEdge: Color,
  val parchment: Color,
) {
  companion object {
    val Default = LightHeroAtmosphere(
      Color(0xFF06141A), Color(0xFF81AEC3), Color(0xFFCDDFE4),
      Color(0xFF63988E), Color(0xFFCEE0D6), Color(0xFFE7EFF2),
    )
  }
}

internal fun deriveLightHeroAtmosphere(pixels: IntArray, width: Int, height: Int): LightHeroAtmosphere {
  var red = 0f
  var green = 0f
  var blue = 0f
  val firstRow = (height * 0.55f).toInt()
  for (i in firstRow * width until width * height) {
    val pixel = pixels[i]
    val r = (pixel ushr 16 and 255) / 255f
    val g = (pixel ushr 8 and 255) / 255f
    val b = (pixel and 255) / 255f
    val high = maxOf(r, g, b)
    val low = minOf(r, g, b)
    if (high < 0.10f || low > 0.94f) continue
    val w = (high - low) * (pixel ushr 24) / 255f
    red += r * w
    green += g * w
    blue += b * w
  }
  // Accumulated chroma measures both coverage and agreement: opposing hues cancel out.
  val high = maxOf(red, green, blue)
  val chroma = high - minOf(red, green, blue)
  val hue = when {
    chroma == 0f -> 205f
    high == red -> (360f + 60f * (green - blue) / chroma) % 360f
    high == green -> 120f + 60f * (blue - red) / chroma
    else -> 240f + 60f * (red - green) / chroma
  }
  val coverage = width * (height - firstRow)
  val strength = if (coverage == 0) 0f else (chroma / (coverage * 0.08f)).coerceAtMost(1f)
  val reflection = (hue + 338f) % 360f
  val mist = lerp(Color(0xFFE6ECF0), Color.hsl(hue, 0.28f, 0.87f), strength)
  return LightHeroAtmosphere(
    titleShadow = lerp(Color(0xFF0C151D), Color.hsl(hue, 0.38f, 0.075f), strength),
    liftMid = lerp(Color(0xFF788D9C), Color.hsl(hue, 0.34f, 0.56f), strength),
    mist = mist,
    reflectionMid = lerp(Color(0xFF708B90), Color.hsl(reflection, 0.24f, 0.51f), strength),
    reflectionEdge = lerp(Color(0xFFD7E2E5), Color.hsl(reflection, 0.24f, 0.87f), strength),
    parchment = lerp(mist, Color(0xFFFBFCFD), 0.46f),
  )
}

private object PosterCache : LruCache<String, LightHeroAtmosphere>(24)

private fun extractLightHeroAtmosphere(bitmap: Bitmap): LightHeroAtmosphere {
  val software = if (bitmap.config == Bitmap.Config.HARDWARE) {
    bitmap.copy(Bitmap.Config.ARGB_8888, false) ?: return LightHeroAtmosphere.Default
  } else bitmap
  var scaled: Bitmap? = null
  try {
    scaled = software.scale(24, 14, filter = true)
    val pixels = IntArray(24 * 14)
    scaled.getPixels(pixels, 0, 24, 0, 0, 24, 14)
    return deriveLightHeroAtmosphere(pixels, 24, 14)
  } finally {
    // Scaling can return its input when the dimensions already match.
    if (scaled !== software) scaled?.recycle()
    if (software !== bitmap) software.recycle()
  }
}

internal class HeroPalette(item: MediaUi) {
  private val initial = item.landscapeArtwork.firstOrNull() ?: item.backdrop ?: item.artwork
  var colors by mutableStateOf(initial?.let { PosterCache.get(it.cacheKey) } ?: LightHeroAtmosphere.Default)
    private set

  @Composable
  fun imageCallback(key: String): (Bitmap) -> Unit {
    val scope = rememberCoroutineScope()
    return remember(this, key) {
      { bitmap: Bitmap ->
        scope.launch {
          colors = PosterCache.get(key) ?: withContext(Dispatchers.Default) {
            extractLightHeroAtmosphere(bitmap).also { PosterCache.put(key, it) }
          }
        }
        Unit
      }
    }
  }
}

@Composable
internal fun rememberHeroPalette(item: MediaUi): HeroPalette =
  remember(item.actionItemId, item.landscapeArtwork, item.backdrop, item.artwork) { HeroPalette(item) }

// Read animated colors in the draw phase, not in the pager or lazy list composition.
@Composable
internal fun HeroPalette.animatedColors(reducedMotion: Boolean): () -> LightHeroAtmosphere {
  val target = colors
  if (reducedMotion || LocalInspectionMode.current || LocalBackPreview.current) return { target }
  val shadow = animateColorAsState(target.titleShadow, tween(260))
  val lift = animateColorAsState(target.liftMid, tween(260))
  val mist = animateColorAsState(target.mist, tween(260))
  val reflection = animateColorAsState(target.reflectionMid, tween(260))
  val edge = animateColorAsState(target.reflectionEdge, tween(260))
  val parchment = animateColorAsState(target.parchment, tween(260))
  val frame by remember {
    derivedStateOf {
      LightHeroAtmosphere(shadow.value, lift.value, mist.value, reflection.value, edge.value, parchment.value)
    }
  }
  return { frame }
}

internal fun Modifier.heroWash(
  colors: (() -> LightHeroAtmosphere)?, gradient: (LightHeroAtmosphere) -> Brush,
): Modifier = if (colors == null) this else drawWithCache {
  val wash = gradient(colors())
  onDrawBehind { drawRect(wash) }
}

internal fun Modifier.lightHeroBand(
  colors: () -> LightHeroAtmosphere, minimum: Dp, blur: Boolean,
): Modifier = drawWithCache {
  val (shadow, lift, mist, reflection, edge) = colors()
  val height = maxOf(minimum.toPx(), size.height + 76.dp.toPx())
  val top = size.height - height
  val origin = Offset(0f, top)
  val band = Size(size.width, height)
  val title = Brush.verticalGradient(
    0f to shadow.copy(alpha = 0f), 0.26f to shadow.copy(alpha = 0.42f),
    0.44f to shadow.copy(alpha = if (blur) 0.58f else 0.68f), 0.60f to shadow.copy(alpha = 0.46f),
    0.85f to shadow.copy(alpha = 0f), startY = top, endY = size.height,
  )
  // Project the band onto the 150-degree gradient axis so the corners span all stops.
  val direction = Offset(0.5f, 0.8660254f)
  val end = origin + direction * (size.width * direction.x + height * direction.y)
  val glow = Brush.linearGradient(
    0.46f to reflection.copy(alpha = 0f), 0.62f to reflection.copy(alpha = 0.10f),
    0.74f to reflection.copy(alpha = 0.26f), 0.85f to reflection.copy(alpha = 0.44f),
    0.93f to edge.copy(alpha = 0.84f), 1f to edge, start = origin, end = end,
  )
  val ambient = Brush.verticalGradient(
    0.40f to lift.copy(alpha = 0f), 0.54f to lift.copy(alpha = 0.05f),
    0.64f to lift.copy(alpha = 0.17f), 0.72f to lift.copy(alpha = 0.36f),
    0.79f to lerp(lift, mist, 0.45f).copy(alpha = 0.63f), 0.86f to lerp(lift, mist, 0.72f).copy(alpha = 0.85f),
    0.93f to lerp(lift, mist, 0.90f).copy(alpha = 0.95f), 1f to mist, startY = top, endY = size.height,
  )
  onDrawBehind {
    drawRect(title, origin, band)
    drawRect(glow, origin, band)
    drawRect(ambient, origin, band)
  }
}
