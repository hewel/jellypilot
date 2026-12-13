package io.github.hewel.jellypilot.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Easing
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Popup
import androidx.compose.ui.window.PopupProperties
import dev.chrisbanes.haze.HazeProgressive
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.blur.HazeBlurStyle
import dev.chrisbanes.haze.blur.hazeBlur
import dev.chrisbanes.haze.hazeSource
import io.github.hewel.jellypilot.R

internal val LocalPhoneBrowseSheetHost = staticCompositionLocalOf<PhoneBrowseSheetHost?> { null }

internal data class PhoneSheetEntry(
  val title: String,
  val subtitle: String?,
  val onDismissRequest: () -> Unit,
  val content: @Composable ColumnScope.() -> Unit,
)

internal class PhoneBrowseSheetHost {
  private val entries = mutableStateListOf<State<PhoneSheetEntry>>()
  val hasActiveSheet get() = entries.isNotEmpty()
  val top get() = entries.lastOrNull()
  fun dismissTop() { top?.value?.onDismissRequest?.invoke() }

  @Composable
  fun Register(entry: PhoneSheetEntry) {
    // Update the existing slot without changing stack order or resetting list state.
    val slot = rememberUpdatedState(entry)
    DisposableEffect(this) {
      entries.add(slot)
      onDispose { entries.remove(slot) }
    }
  }
}

@Composable
internal fun rememberPhoneBrowseSheetHost() = remember { PhoneBrowseSheetHost() }

@Composable
internal fun PhoneBrowseSheet(
  title: String,
  onDismissRequest: () -> Unit,
  subtitle: String? = null,
  content: @Composable ColumnScope.() -> Unit,
) {
  val entry = PhoneSheetEntry(title, subtitle, onDismissRequest, content)
  val host = LocalPhoneBrowseSheetHost.current
  if (host != null) host.Register(entry)
  else Popup(onDismissRequest = onDismissRequest, properties = PopupProperties(
    focusable = true, dismissOnBackPress = true, dismissOnClickOutside = false,
  )) { PhoneBrowseSheetOverlay(entry, backdrop = null, useBlur = false) }
}

internal fun Modifier.sheetBackground(host: PhoneBrowseSheetHost, backdrop: HazeState?): Modifier {
  if (!host.hasActiveSheet) return this
  val source = if (backdrop == null) this else hazeSource(backdrop)
  return source.clearAndSetSemantics { hideFromAccessibility() }
    .focusProperties { canFocus = false; onEnter = { cancelFocusChange() } }.focusGroup()
}

@Composable
internal fun PhoneBrowseSheetHostLayer(host: PhoneBrowseSheetHost, backdrop: HazeState?, useBlur: Boolean) {
  BackHandler(host.hasActiveSheet && !LocalBackPreview.current) { host.dismissTop() }
  host.top?.let { slot -> key(slot) { PhoneBrowseSheetOverlay(slot.value, backdrop, useBlur) } }
}

@Composable
private fun PhoneBrowseSheetOverlay(entry: PhoneSheetEntry, backdrop: HazeState?, useBlur: Boolean) {
  val colors = MaterialTheme.colorScheme
  val dark = colors.background.luminance() <= 0.5f
  val dim = if (dark) Color(0xFF06070C).copy(alpha = 0.38f) else Color(0xFF0F172A).copy(alpha = 0.20f)
  val close = remember { FocusRequester() }
  BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
    Spacer(Modifier.matchParentSize().background(dim).pointerInput(entry.onDismissRequest) {
      detectTapGestures { entry.onDismissRequest() }
    })
    Box(Modifier.fillMaxWidth().heightIn(max = maxHeight * 0.88f)
      .pointerInput(Unit) { detectTapGestures { } }
      .semantics { paneTitle = entry.title; isTraversalGroup = true }) {
      SheetFade(if (useBlur) backdrop else null, dark, dim, Modifier.matchParentSize())
      Column(Modifier.align(Alignment.TopCenter).widthIn(max = SheetMaxWidth).fillMaxWidth()
        .windowInsetsPadding(WindowInsets.navigationBars.union(WindowInsets.displayCutout)
        .only(WindowInsetsSides.Bottom)).padding(top = SheetLeadIn, bottom = 16.dp)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
          Column(Modifier.weight(1f)) {
            val titleStyle = LocalPilotSheetTitle.current
            Text(entry.title, Modifier.semantics { heading() }, color = colors.onBackground,
              style = if (titleStyle == TextStyle.Default) MaterialTheme.typography.titleLarge else titleStyle)
            entry.subtitle?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.insetMetadata) }
          }
          IconButton(onClick = entry.onDismissRequest, modifier = Modifier.size(48.dp).focusRequester(close)) {
            PilotIcon(R.drawable.ic_x, stringResource(R.string.close), Modifier.size(20.dp), colors.onBackground)
          }
        }
        entry.content(this)
      }
    }
    LaunchedEffect(close) { close.requestFocus() }
  }
}

@Composable
private fun SheetFade(backdrop: HazeState?, dark: Boolean, dim: Color, modifier: Modifier) {
  val base = if (dark) SheetDarkBase else MaterialTheme.colorScheme.background
  val targetAlpha = if (backdrop == null) 1f else if (dark) 0.82f else 0.92f
  if (backdrop != null) {
    BoxWithConstraints(modifier) {
      val fadePx = with(LocalDensity.current) { minOf(SheetFadeHeight.toPx(), constraints.maxHeight.toFloat()) }
      val style = remember(fadePx) {
        HazeBlurStyle {
          blurRadius(16.dp)
          noiseFactor(0f)
          progressive(HazeProgressive.verticalGradient(startY = 0f, endY = fadePx,
            easing = Easing { t -> t * t * (3f - 2f * t) }))
        }
      }
      // Haze samples the undimmed page, replacing the outer dim wherever it draws.
      Spacer(Modifier.matchParentSize().hazeBlur(input = backdrop.browseInput(), style = style))
      Spacer(Modifier.matchParentSize().background(dim))
    }
  }
  Spacer(modifier.sheetFade(base, targetAlpha))
}

internal fun Modifier.sheetFade(base: Color, targetAlpha: Float) = drawWithCache {
  val fade = Brush.verticalGradient(*smoothColorStops(base, 0f, targetAlpha),
    endY = minOf(SheetFadeHeight.toPx(), size.height))
  onDrawBehind { drawRect(fade) }
}

@Composable
internal fun PhoneChoiceSheet(title: String, close: () -> Unit, choices: LazyListScope.() -> Unit) {
  PhoneBrowseSheet(title, close) {
    LazyColumn(Modifier.fillMaxWidth().selectableGroup(), contentPadding = PaddingValues(horizontal = 16.dp), content = choices)
  }
}

@Composable
internal fun PhoneSheetChoiceRow(label: String, selected: Boolean?, metadata: String = "", enabled: Boolean = true, onClick: () -> Unit) {
  val colors = MaterialTheme.colorScheme
  val dark = colors.background.luminance() <= 0.5f
  val active = if (dark) PilotPlayerTokens.active else colors.secondary
  val fill = if (dark) PilotPlayerTokens.phonePanelSelected else LocalPilotColors.current.trackSelection
  val action = if (selected == null) Modifier.clickable(enabled = enabled, role = Role.Button, onClick = onClick)
    else Modifier.selectable(selected, enabled = enabled, role = Role.RadioButton, onClick = onClick)
  Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp))
    .background(if (selected == true) fill else Color.Transparent).then(action).padding(horizontal = 12.dp, vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    Column(Modifier.weight(1f)) {
      Text(label, style = MaterialTheme.typography.bodyLarge, color = when {
        !enabled -> colors.onSurface.copy(alpha = 0.38f)
        selected == true -> active
        else -> colors.onSurface
      })
      if (metadata.isNotBlank()) Text(metadata, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.insetMetadata)
    }
    if (selected == true) PilotIcon(R.drawable.ic_check, modifier = Modifier.size(18.dp), tint = active)
  }
}
