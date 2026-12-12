package io.github.hewel.jellypilot.ui

import android.os.Build
import android.view.accessibility.AccessibilityManager
import androidx.annotation.RequiresApi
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
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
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
import com.kyant.backdrop.backdrops.LayerBackdrop
import com.kyant.backdrop.backdrops.layerBackdrop
import com.kyant.backdrop.backdrops.rememberLayerBackdrop
import com.kyant.backdrop.drawPlainBackdrop
import com.kyant.backdrop.effects.blur
import com.kyant.backdrop.effects.lens
import io.github.hewel.jellypilot.R

/** End padding for a scrollable's content, not its viewport. Includes the system gesture area. */
internal val LocalBottomNavInset = compositionLocalOf { 0.dp }

private val destinations = listOf(
  Destination.Home to R.drawable.ic_home_filled,
  Destination.Lists to R.drawable.ic_bookmark_filled,
  Destination.Library to R.drawable.ic_grid_filled,
  Destination.Account to R.drawable.ic_user_filled,
)

@Composable
internal fun BrowseViewport(
  dock: Destination?,
  reducedMotion: Boolean,
  navigate: (Destination) -> Unit,
  modifier: Modifier = Modifier,
  content: @Composable BoxScope.() -> Unit,
) {
  if (dock == null) {
    Box(modifier, content = content)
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
  val glass = Build.VERSION.SDK_INT >= 31 && LocalView.current.isHardwareAccelerated && !reducedMotion &&
    !(Build.VERSION.SDK_INT >= 36 && highContrastTextEnabled())
  val backdrop = if (glass) rememberLayerBackdrop() else null
  BoxWithConstraints(modifier) {
    // Only the scrolled page is a source. Cache its display list so recording the backdrop
    // doesn't draw the entire grid twice. The dock, its ink and touch feedback are siblings.
    val page = if (backdrop == null) Modifier else Modifier.layerBackdrop(backdrop).graphicsLayer().background(background)
    CompositionLocalProvider(LocalBottomNavInset provides inset) {
      Box(Modifier.fillMaxSize().then(page)) {
        content()
        Spacer(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(inset).background(
          Brush.verticalGradient(0f to Color.Transparent, 0.68f to background, 1f to background),
        ))
      }
    }
    val margin = if (maxWidth < 360.dp || enlarged) 12.dp else 16.dp
    val palette = LocalPilotColors.current.navigation
    Row(
      Modifier.align(Alignment.BottomCenter).padding(horizontal = margin).padding(bottom = safe)
        .fillMaxWidth().heightIn(min = minHeight).height(IntrinsicSize.Min)
        .onSizeChanged { height = with(density) { it.height.toDp() } }
        .navigationSurface(palette, backdrop).selectableGroup().padding(horizontal = 9.dp),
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

private val sheen = Brush.linearGradient(
  0f to Color.White.copy(alpha = 0.13f), 0.30f to Color.White.copy(alpha = 0.05f),
  0.65f to Color.White.copy(alpha = 0.02f), 1f to Color.White.copy(alpha = 0.09f),
)

private fun Modifier.navigationSurface(colors: BottomNavColors, backdrop: LayerBackdrop?): Modifier {
  val shell = dropShadow(CircleShape, Shadow(16.dp, colors.shadow, offset = DpOffset(0.dp, 5.dp)))
    .border(1.dp, Brush.verticalGradient(0f to colors.highlight, 0.36f to colors.rim), CircleShape)
  if (backdrop == null) return shell.clip(CircleShape).background(colors.solid)
  return shell.drawPlainBackdrop(
    backdrop = backdrop,
    shape = { CircleShape },
    effects = {
      blur(16.dp.toPx())
      if (Build.VERSION.SDK_INT >= 33) lens(refractionHeight = 6.dp.toPx(), refractionAmount = 3.dp.toPx())
    },
    onDrawSurface = { drawRect(colors.tint); drawRect(sheen) },
  )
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
      destinations.forEach { (destination, _) ->
        val active = selected == destination
        val tint = if (active) MaterialTheme.colorScheme.secondary else LocalPilotColors.current.insetMetadata
        Column(
          Modifier.fillMaxWidth().heightIn(min = 64.dp).selectable(active, role = Role.Tab) { navigate(destination) }
            .padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally,
          verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
        ) {
          Box(Modifier.width(56.dp).height(32.dp).background(
            if (active) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, CircleShape,
          ), contentAlignment = Alignment.Center) { PilotIcon(destination.icon, tint = tint) }
          Text(stringResource(destination.title), color = tint, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center)
        }
      }
    }
  }
}
