package io.github.hewel.jellypilot.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import kotlin.math.abs
import kotlin.math.roundToInt

@Composable
internal fun PlayerGestureFeedback(
  feedback: GestureFeedback?, bounds: GestureBounds, reducedMotion: Boolean,
  modifier: Modifier = Modifier, showSeekGuide: Boolean = false,
) {
  var last by remember { mutableStateOf<GestureFeedback?>(null) }
  if (feedback != null) last = feedback
  val value = feedback ?: last ?: return
  val tabletZoom = value is GestureFeedback.Zoom && LocalConfiguration.current.smallestScreenWidthDp >= 600
  val opacity by animateFloatAsState(if (feedback == null) 0f else 1f,
    if (reducedMotion || (!tabletZoom && feedback != null)) snap() else tween(130), label = "gesture-feedback-opacity")
  if (feedback == null && (reducedMotion || opacity == 0f)) return
  // The full-height seek sweep is a video shade. Actual readouts stay above the subtitle lane.
  val clearance = if (value is GestureFeedback.Step) Modifier else Modifier.drawWithContent {
    clipRect(bottom = gestureFeedbackBottom(bounds, 0f).dp.toPx()) { this@drawWithContent.drawContent() }
  }
  Box(modifier.fillMaxSize().clearAndSetSemantics { }.graphicsLayer {
    alpha = if (feedback != null && (!tabletZoom || reducedMotion)) 1f else opacity
  }
    .then(clearance)) {
    when (value) {
      is GestureFeedback.Step -> StepFeedback(value, bounds)
      is GestureFeedback.Level -> LevelFeedback(value, bounds)
      is GestureFeedback.Seek -> ScrubFeedback(value, bounds, showSeekGuide)
      is GestureFeedback.Zoom -> TopGestureFeedback(bounds, (value.value * 100).roundToInt(), tabletZoom)
      GestureFeedback.Speed -> TopGestureFeedback(bounds)
    }
  }
}

@Composable
private fun BoxScope.StepFeedback(value: GestureFeedback.Step, bounds: GestureBounds) {
  Spacer(Modifier.matchParentSize().drawWithCache {
    val edge = if (value.backwards) 0f else size.width
    val direction = if (value.backwards) 1f else -1f
    val sweep = size.width * 0.408f * direction
    val taper = sweep * 0.2f
    val path = Path().apply {
      moveTo(edge + sweep - taper, 0f)
      quadraticTo(edge + sweep + taper, size.height / 2, edge + sweep - taper, size.height)
      lineTo(edge, size.height)
      lineTo(edge, 0f)
      close()
    }
    onDrawBehind { drawPath(path, StepSweep) }
  })
  Column(Modifier.gestureReadout(bounds) { width, height ->
    GesturePoint(
      (value.center.x - width / 2).coerceIn(bounds.left, (bounds.right - width).coerceAtLeast(bounds.left)),
      (value.center.y - height / 2).coerceIn(bounds.top, gestureFeedbackBottom(bounds, height) - height),
    )
  }.gestureWash(244f, 216f, StepWash), horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(6.dp)) {
    PilotIcon(R.drawable.ic_gesture_seek_sweep, modifier = Modifier.size(49.dp, 20.dp).graphicsLayer {
      scaleX = if (value.backwards) -1f else 1f
    }, tint = PilotPlayerTokens.foreground)
    Text(stringResource(R.string.gesture_seek_seconds, abs(value.delta).roundToInt().toString()),
      style = gestureInk(16.sp, 20.sp), color = PilotPlayerTokens.foreground, textAlign = TextAlign.Center)
  }
}

@Composable
private fun BoxScope.LevelFeedback(value: GestureFeedback.Level, bounds: GestureBounds) {
  val availableBottom = gestureFeedbackBottom(bounds, 0f)
  val availableHeight = (availableBottom - bounds.top).coerceAtLeast(0f)
  val halfSpan = (availableHeight / 2 - 16).coerceIn(0f, 82f)
  val clearance = halfSpan + 16
  val centerY = ((bounds.top + bounds.bottom) / 2)
    .coerceIn(bounds.top + clearance, (availableBottom - clearance).coerceAtLeast(bounds.top + clearance))
  val minimum = if (value.brightness) 20 else 0
  val fraction = (value.value - minimum).toFloat() / (100 - minimum)
  val activeY = centerY + halfSpan - 2 * halfSpan * fraction
  val edge = if (value.brightness) bounds.left else bounds.right
  val direction = if (value.brightness) 1 else -1
  fun tickX(at: Float) = edge + direction * (19 + 36 * at * (1 - at))

  Spacer(Modifier.matchParentSize().drawWithCache {
    val center = Offset(if (value.brightness) 0f else size.width, centerY.dp.toPx())
    val radius = (180 + if (value.brightness) bounds.left else size.width.toDp().value - bounds.right).dp.toPx()
    val shade = Brush.radialGradient(*EdgeWash, center = center, radius = radius)
    onDrawBehind {
      scale(scaleX = 1f, scaleY = 170.dp.toPx() / radius, pivot = center) { drawCircle(shade, radius, center) }
    }
  })
  if (halfSpan > 0f) Canvas(Modifier.matchParentSize()) {
    val activeColor = PilotPlayerTokens.foreground
    val filledColor = activeColor.copy(alpha = 0.86f)
    val inactiveColor = PilotPlayerTokens.track
    val activeTick = activeY.dp.toPx()
    val activeStroke = 3.dp.toPx()
    val regularStroke = 1.8.dp.toPx()
    val majorLength = direction * 16.dp.toPx()
    val minorLength = direction * 9.dp.toPx()
    for (level in minimum..100 step 5) {
      val at = (level - minimum).toFloat() / (100 - minimum)
      val y = (centerY + halfSpan - 2 * halfSpan * at).dp.toPx()
      val x = tickX(at).dp.toPx()
      if (abs(y - activeTick) < activeStroke) continue
      val length = if ((level - minimum) % 20 == 0) majorLength else minorLength
      drawLine(if (level <= value.value) filledColor else inactiveColor, Offset(x, y),
        Offset(x + length, y), strokeWidth = regularStroke, cap = StrokeCap.Round)
    }
    val x = tickX(fraction).dp.toPx()
    drawLine(activeColor, Offset(x, activeTick), Offset(x + direction * 26.dp.toPx(), activeTick), activeStroke, StrokeCap.Round)
  }

  val icon = when {
    value.brightness -> R.drawable.ic_sun
    value.value == 0 -> R.drawable.ic_volume_muted
    value.value <= 33 -> R.drawable.ic_volume
    value.value <= 66 -> R.drawable.ic_volume_medium
    else -> R.drawable.ic_volume_loud
  }
  val label = stringResource(R.string.player_volume_percent, value.value)
  Row(Modifier.gestureReadout(bounds, maxWidth = 144f) { width, height ->
    val start = tickX(fraction) + direction * 32
    GesturePoint(
      (if (value.brightness) start else start - width).coerceIn(bounds.left, (bounds.right - width).coerceAtLeast(bounds.left)),
      (activeY - height / 2).coerceIn(bounds.top, gestureFeedbackBottom(bounds, height) - height),
    )
  }, horizontalArrangement = Arrangement.spacedBy(7.dp), verticalAlignment = Alignment.CenterVertically) {
    if (value.brightness) PilotIcon(icon, modifier = Modifier.size(19.dp), tint = PilotPlayerTokens.foreground)
    Text(label, style = gestureInk(16.sp, 20.sp), color = PilotPlayerTokens.foreground)
    if (!value.brightness) PilotIcon(icon, modifier = Modifier.size(19.dp), tint = PilotPlayerTokens.foreground)
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ScrubFeedback(value: GestureFeedback.Seek, bounds: GestureBounds, showSeekGuide: Boolean) {
  val time = if (value.cancelled) value.origin else value.target
  val clock = remember(time.toLong()) { playbackClock(time) }
  Column(Modifier.gestureReadout(bounds, maxWidth = 300f) { width, height ->
    seekFeedbackPosition(value.anchor, bounds, width, height)
  }.width(300.dp).gestureWash(394f, 206f, ScrubWash), horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(6.dp)) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally)) {
      Text(clock, modifier = Modifier.align(Alignment.CenterVertically),
        style = gestureInk(28.sp, 32.sp, FontWeight.SemiBold), color = PilotPlayerTokens.foreground)
      if (!value.cancelled) Text(stringResource(R.string.gesture_seek_seconds, signedSeconds(value.target - value.origin)),
        modifier = Modifier.align(Alignment.CenterVertically), style = gestureInk(16.sp, 20.sp), color = PilotPlayerTokens.active)
    }
    Box(Modifier.heightIn(min = 22.dp), contentAlignment = Alignment.Center) {
      // Reserve the same space for the ruler and the cancellation message, even at large font sizes.
      Row(Modifier.drawWithContent { if (value.cancelled) drawContent() },
        horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        PilotIcon(R.drawable.ic_gesture_cancel_seek, modifier = Modifier.size(18.dp), tint = PilotPlayerTokens.foreground)
        Text(stringResource(R.string.gesture_release_cancel), style = gestureInk(14.sp, 20.sp), color = PilotPlayerTokens.foreground)
      }
      if (!value.cancelled) ScrubRuler(value)
    }
    if (showSeekGuide) Text(stringResource(R.string.player_gestures_seek_first_hint),
      modifier = Modifier.drawWithContent { if (!value.cancelled) drawContent() }, style = gestureInk(14.sp, 20.sp),
      color = GestureMetadata, textAlign = TextAlign.Center)
  }
}

@Composable
private fun ScrubRuler(value: GestureFeedback.Seek) {
  Canvas(Modifier.size(224.dp, 22.dp)) {
    val center = size.width / 2
    val halfSteps = 12
    val spacing = (center - 4.dp.toPx()).coerceAtLeast(0f) / halfSteps
    val start = ((value.origin - value.target) / 5).toFloat().coerceIn(-halfSteps.toFloat(), halfSteps.toFloat())
    val y = size.height / 2
    val foreground = PilotPlayerTokens.foreground
    val accent = PilotPlayerTokens.active
    val majorHeight = 6.dp.toPx()
    val minorHeight = 3.dp.toPx()
    val activeStroke = 2.dp.toPx()
    val regularStroke = 1.6.dp.toPx()
    for (index in -halfSteps..halfSteps) {
      if (index == 0) continue
      val time = value.target + index * 5
      if (time < 0 || time > value.duration) continue
      val x = center + index * spacing
      val highlighted = if (start < 0) index < 0 && index >= start else index > 0 && index <= start
      val color = if (highlighted) accent else foreground.copy(alpha = 0.08f + 0.84f * (1f - abs(index).toFloat() / halfSteps))
      val halfHeight = if (index % 3 == 0) majorHeight else minorHeight
      drawLine(color, Offset(x, y - halfHeight), Offset(x, y + halfHeight),
        if (highlighted) activeStroke else regularStroke, StrokeCap.Round)
    }
    val cursorHeight = 9.dp.toPx()
    drawLine(foreground, Offset(center, y - cursorHeight), Offset(center, y + cursorHeight), 3.2.dp.toPx(), StrokeCap.Round)
    // Keep both marks distinct when the actual offset is less than half a tick.
    val separation = 4.5.dp.toPx()
    val offset = when {
      start < 0 -> (start * spacing).coerceAtMost(-separation)
      start > 0 -> (start * spacing).coerceAtLeast(separation)
      else -> 0f
    }
    drawCircle(accent, 2.9.dp.toPx(), Offset(center + offset, y))
  }
}

@Composable
private fun TopGestureFeedback(bounds: GestureBounds, zoom: Int? = null, tabletZoom: Boolean = false) {
  val position = Modifier.gestureReadout(bounds) { width, height ->
    GesturePoint(bounds.left + (bounds.width - width) / 2,
      (bounds.top + 24).coerceAtMost(gestureFeedbackBottom(bounds, height) - height))
  }
  if (zoom != null && tabletZoom) {
    val fontScale = LocalDensity.current.fontScale.coerceAtLeast(1f)
    Box(position.size((120 * fontScale).dp, (12 + 20 * fontScale).dp)
      .background(PilotPlayerTokens.phoneFeedback, RoundedCornerShape(12.dp)), contentAlignment = Alignment.Center) {
      Text(stringResource(R.string.gesture_zoom_value, zoom), style = MaterialTheme.typography.labelLarge.copy(fontFeatureSettings = "tnum"),
        color = PilotPlayerTokens.foreground)
    }
    return
  }
  Row(position.widthIn(min = 84.dp).heightIn(min = 40.dp)
    .background(PilotPlayerTokens.hud, CircleShape).padding(horizontal = 12.dp, vertical = 6.dp),
    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), verticalAlignment = Alignment.CenterVertically) {
    PilotIcon(if (zoom != null) R.drawable.ic_gesture_zoom else R.drawable.ic_gesture_hold_speed,
      modifier = Modifier.size(if (zoom != null) 20.dp else 24.dp, if (zoom != null) 20.dp else 14.dp), tint = PilotPlayerTokens.foreground)
    Text(if (zoom != null) stringResource(R.string.player_volume_percent, zoom) else "2×",
      style = gestureInk(14.sp, 20.sp, shadowed = false), color = PilotPlayerTokens.foreground)
  }
}

/** Measure the actual localized type at the system font scale before placing a readout in picture coordinates. */
private fun Modifier.gestureReadout(
  bounds: GestureBounds, maxWidth: Float = bounds.width, position: (width: Float, height: Float) -> GesturePoint,
) = layout { measurable, constraints ->
  val readout = measurable.measure(Constraints(
    maxWidth = maxWidth.coerceAtMost(bounds.width).dp.roundToPx().coerceAtMost(constraints.maxWidth),
    maxHeight = (gestureFeedbackBottom(bounds, 1f) - bounds.top).dp.roundToPx().coerceAtMost(constraints.maxHeight),
  ))
  val point = position(readout.width.toDp().value, readout.height.toDp().value)
  layout(constraints.maxWidth, constraints.maxHeight) { readout.place(point.x.dp.roundToPx(), point.y.dp.roundToPx()) }
}

private fun Modifier.gestureWash(width: Float, height: Float, stops: Array<Pair<Float, Color>>) = drawWithCache {
  val center = Offset(size.width / 2, size.height / 2)
  val radius = width.dp.toPx() / 2
  val shade = Brush.radialGradient(*stops, center = center, radius = radius)
  onDrawBehind {
    scale(scaleX = 1f, scaleY = height / width, pivot = center) { drawCircle(shade, radius, center) }
  }
}

@Composable
private fun gestureInk(size: TextUnit, line: TextUnit, weight: FontWeight = GestureWeight, shadowed: Boolean = true) =
  MaterialTheme.typography.labelLarge.copy(fontSize = size, lineHeight = line, fontWeight = weight, fontFeatureSettings = "tnum",
    shadow = if (shadowed) with(LocalDensity.current) { Shadow(InkShadow, Offset(0f, 1.dp.toPx()), 3.dp.toPx()) } else null)

internal fun signedSeconds(value: Double) = (if (value < 0) "−" else "+") + abs(value).roundToInt()

private val GestureWeight = FontWeight(550)
private val GestureMetadata = Color(0xFFE2E3E9)
private val InkShadow = Color.Black.copy(alpha = 0.64f)
private val StepSweep = Color(0xFF0A0B0E).copy(alpha = 0.36f)
private val StepWash = arrayOf(0f to Color(0x6607080E), 0.26f to Color(0x3306070D), 0.64f to Color(0x0007080E))
private val EdgeWash = arrayOf(0f to Color(0xBA04050A), 0.37f to Color(0x8004050A),
  0.60f to Color(0x2904050A), 0.73f to Color(0x0004050A))
private val ScrubWash = arrayOf(0f to Color(0xDE05060C), 0.24f to Color(0xB306070D),
  0.43f to Color(0x5406070D), 0.70f to Color(0x0006070D))
