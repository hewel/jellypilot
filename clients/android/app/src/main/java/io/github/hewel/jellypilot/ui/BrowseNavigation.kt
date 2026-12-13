package io.github.hewel.jellypilot.ui

import android.os.Build
import android.view.accessibility.AccessibilityManager
import androidx.annotation.RequiresApi
import androidx.compose.animation.core.Easing
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import dev.chrisbanes.haze.HazeInput
import dev.chrisbanes.haze.HazeProgressive
import dev.chrisbanes.haze.HazeSourceRetention
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.blur.HazeBlurStyle
import dev.chrisbanes.haze.blur.HazeColorEffect
import dev.chrisbanes.haze.blur.hazeBlur
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState
import io.github.hewel.jellypilot.R

/** End padding for a scrollable's content, not its viewport. Includes the system gesture area. */
internal val LocalBottomNavInset = compositionLocalOf { 0.dp }
internal val LocalBrowseBlurEnabled = compositionLocalOf { false }

private val BottomEdgeBlur = HazeBlurStyle {
  blurRadius(22.dp)
  noiseFactor(0f)
  progressive(HazeProgressive.verticalGradient(easing = Easing { t -> t * t }))
}

private val destinations = listOf(
  Destination.Home to R.drawable.ic_home_filled,
  Destination.Lists to R.drawable.ic_bookmark_filled,
  Destination.Library to R.drawable.ic_library_filled,
  Destination.Account to R.drawable.ic_user_filled,
)

@Composable
internal fun browseBlurEnabled(reducedMotion: Boolean): Boolean =
  !reducedMotion && !LocalBackPreview.current && Build.VERSION.SDK_INT >= 31 &&
    LocalView.current.isHardwareAccelerated && !(Build.VERSION.SDK_INT >= 36 && highContrastTextEnabled())

@Composable
internal fun BrowseViewport(
  dock: Destination?,
  reducedMotion: Boolean,
  navigate: (Destination) -> Unit,
  modifier: Modifier = Modifier,
  content: @Composable BoxScope.() -> Unit,
) {
  val useBlur = browseBlurEnabled(reducedMotion)
  if (dock == null) {
    CompositionLocalProvider(LocalBrowseBlurEnabled provides useBlur) { Box(modifier, content = content) }
    return
  }
  val density = LocalDensity.current
  val enlarged = density.fontScale > 1.3f
  val minHeight = if (enlarged) 76.dp else 62.dp
  val safe = WindowInsets.navigationBars.union(WindowInsets.displayCutout).asPaddingValues()
    .calculateBottomPadding().coerceAtLeast(26.dp)
  var height by remember(minHeight, density) { mutableStateOf(minHeight) }
  val inset = height + safe
  val background = MaterialTheme.colorScheme.background
  val bottomFade = remember(background) {
    Brush.verticalGradient(
      0f to background.copy(alpha = 0f),
      0.68f to background.copy(alpha = 0.35f),
      1f to background,
    )
  }
  val backdrop = if (useBlur) rememberHazeState() else null
  val capsule = if (useBlur) rememberHazeState() else null
  BoxWithConstraints(modifier) {
    val page = if (backdrop == null) Modifier else Modifier.hazeSource(backdrop).background(background)
    CompositionLocalProvider(LocalBottomNavInset provides inset, LocalBrowseBlurEnabled provides useBlur) {
      Box(Modifier.fillMaxSize().then(page), content = content)
    }
    // Sample only the softened bottom strip for the capsule. Its foreground is never a source.
    val edge = if (backdrop != null && capsule != null) {
      Modifier.clipToBounds().hazeSource(capsule).hazeBlur(input = backdrop.browseInput(), style = BottomEdgeBlur)
    } else Modifier
    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(inset + 16.dp).then(edge)) {
      Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(inset).background(bottomFade))
    }
    val margin = if (maxWidth < 360.dp || enlarged) 12.dp else 16.dp
    val palette = LocalPilotColors.current.navigation
    Row(
      Modifier.align(Alignment.BottomCenter).padding(horizontal = margin).padding(bottom = safe)
        .fillMaxWidth().heightIn(min = minHeight).height(IntrinsicSize.Min)
        .onSizeChanged { height = with(density) { it.height.toDp() } }
        .navigationSurface(palette, capsule).selectableGroup().padding(horizontal = 9.dp),
    ) {
      destinations.forEach { (destination, filled) ->
        val active = dock == destination
        val label = stringResource(destination.title)
        val tint = if (active) palette.active else palette.inactive
        // At large font scales, share extra space with longer translations instead of truncating them.
        val weight = if (enlarged) label.length.coerceAtLeast(2).toFloat() else 1f
        Column(
          Modifier.weight(weight).fillMaxHeight().selectable(active, role = Role.Tab) { navigate(destination) }
            .padding(vertical = 6.dp),
          horizontalAlignment = Alignment.CenterHorizontally,
          verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
        ) {
          PilotIcon(if (active) filled else destination.icon, modifier = Modifier.size(24.dp), tint = tint)
          Text(label, style = MaterialTheme.typography.labelSmall, color = tint, textAlign = TextAlign.Center)
        }
      }
    }
  }
}

@Composable
private fun Modifier.navigationSurface(colors: BottomNavColors, backdrop: HazeState?): Modifier {
  val shell = dropShadow(CircleShape, Shadow(10.dp, colors.shadow, offset = DpOffset(0.dp, 3.dp)))
    .border(1.dp, colors.rim, CircleShape).clip(CircleShape)
  if (backdrop == null) return shell.background(colors.solid)

  val style = remember(colors) {
    HazeBlurStyle {
      blurRadius(10.dp)
      noiseFactor(0.025f)
      backgroundColor(colors.solid)
      colorEffects(listOf(HazeColorEffect.tint(colors.tint)))
      fallbackColorEffect(HazeColorEffect.tint(colors.solid))
    }
  }
  return shell.hazeBlur(input = backdrop.browseInput(), style = style)
}

@Composable
internal fun HazeState.browseInput() = remember(this) {
  HazeInput.Sources(this, retention = HazeSourceRetention.ClearWhenUnavailable)
}

@RequiresApi(36)
@Composable
private fun highContrastTextEnabled(): Boolean {
  val context = LocalContext.current
  val manager = remember(context) { context.getSystemService(AccessibilityManager::class.java)!! }
  var enabled by remember(manager) { mutableStateOf(manager.isHighContrastTextEnabled) }
  DisposableEffect(manager) {
    val listener = AccessibilityManager.HighContrastTextStateChangeListener { enabled = it }
    manager.addHighContrastTextStateChangeListener(context.mainExecutor, listener)
    onDispose { manager.removeHighContrastTextStateChangeListener(listener) }
  }
  return enabled
}

@Composable
internal fun BrowseRail(selected: Destination, navigate: (Destination) -> Unit) {
  Surface(color = LocalPilotColors.current.sidebar) {
    Column(Modifier.width(80.dp).fillMaxHeight().statusBarsPadding().navigationBarsPadding()
      .padding(top = 16.dp).selectableGroup(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
      destinations.forEach { (destination, filled) ->
        val active = selected == destination
        val tint = if (active) MaterialTheme.colorScheme.secondary else LocalPilotColors.current.insetMetadata
        Column(
          Modifier.fillMaxWidth().heightIn(min = 64.dp).selectable(active, role = Role.Tab) { navigate(destination) }
            .padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally,
          verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
        ) {
          Box(Modifier.width(56.dp).height(32.dp).background(
            if (active) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, CircleShape,
          ), contentAlignment = Alignment.Center) { PilotIcon(if (active) filled else destination.icon, tint = tint) }
          Text(stringResource(destination.title), color = tint, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center)
        }
      }
    }
  }
}
