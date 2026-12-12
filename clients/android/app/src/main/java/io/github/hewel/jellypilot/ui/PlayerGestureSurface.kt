package io.github.hewel.jellypilot.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import kotlin.math.abs
import kotlin.math.roundToInt

/** Kept below controls as a sibling: a contact that starts on a control never reaches this node. */
@Composable
internal fun PlayerGestureSurface(
  generation: Long,
  enabled: Boolean,
  shortcuts: Boolean,
  label: String,
  bounds: GestureBounds,
  actions: PlayerGestureActions,
  arbitration: PlayerGestureArbitration,
  modifier: Modifier = Modifier,
) {
  val currentActions by rememberUpdatedState(actions)
  val density = LocalDensity.current.density
  Box(modifier.semantics {
    contentDescription = label
    onClick(label) { currentActions.toggleChrome(); true }
  }.pointerInput(generation, enabled, shortcuts, bounds, density) {
    if (!enabled) return@pointerInput
    val machine = PlayerGestureMachine(bounds, shortcuts, object : PlayerGestureActions {
      override fun playback() = currentActions.playback()
      override fun toggleChrome() = currentActions.toggleChrome()
      override fun seeking() = currentActions.seeking()
      override fun finishSeek(token: Long, target: Double?) = currentActions.finishSeek(token, target)
      override fun seek(target: Double) = currentActions.seek(target)
      override fun speed() = currentActions.speed()
      override fun finishSpeed(token: Long) = currentActions.finishSpeed(token)
      override fun brightness(value: Int) = currentActions.brightness(value)
      override fun volume(value: Int) = currentActions.volume(value)
      override fun restoreVolume(value: Int, muted: Boolean) = currentActions.restoreVolume(value, muted)
      override fun feedback(value: GestureFeedback?) = currentActions.feedback(value)
      override fun recognizing(active: Boolean) = currentActions.recognizing(active)
      override fun completed(value: GestureFeedback) = currentActions.completed(value)
    })
    arbitration.attach(machine)
    try {
      awaitPointerEventScope {
        var pointer: PointerId? = null
        var blocked = false
        var clock = 0L
        while (true) {
          val deadline = machine.deadline
          val event = if (deadline == null) awaitPointerEvent() else {
            withTimeoutOrNull((deadline - clock).coerceAtLeast(1)) { awaitPointerEvent() }
          }
          if (event == null) {
            clock = requireNotNull(deadline)
            machine.advance(clock)
            continue
          }
          clock = maxOf(clock, event.changes.maxOf { it.uptimeMillis })
          val held = event.changes.count { it.pressed }
          if (arbitration.blocked || held > 1 || event.changes.any { it.isConsumed }) {
            machine.cancel(); blocked = held > 0; pointer = null
          }
          if (blocked) {
            if (held == 0) blocked = false
            continue
          }
          if (pointer == null) event.changes.firstOrNull { it.changedToDownIgnoreConsumed() }?.let {
            pointer = it.id
            machine.down(GesturePoint(it.position.x / density, it.position.y / density), clock)
          }
          event.changes.firstOrNull { it.id == pointer }?.let { change ->
            val point = GesturePoint(change.position.x / density, change.position.y / density)
            val consumed = machine.consuming
            if (change.changedToUpIgnoreConsumed()) {
              machine.up(point, clock)
              if (consumed) change.consume()
              pointer = null
            } else if (change.pressed && !change.changedToDownIgnoreConsumed()) {
              machine.move(point, clock)
              if (machine.consuming) change.consume()
            }
          }
          // A parent (such as a system-owned gesture) can consume later in this event pass.
          val consumedHere = machine.consuming
          val finalEvent = awaitPointerEvent(PointerEventPass.Final)
          if (!consumedHere && finalEvent.changes.any { it.isConsumed } && pointer != null) {
            machine.cancel(); blocked = held > 0; pointer = null
          }
        }
      }
    } finally { machine.cancel(); arbitration.detach(machine) }
  })
}

/** Cancel in the Initial input pass, before a same-frame up can reach the background's Main pass. */
internal class PlayerGestureArbitration {
  private var machine: PlayerGestureMachine? = null
  var blocked = false
    private set
  fun attach(value: PlayerGestureMachine) { machine = value; if (blocked) value.cancel() }
  fun detach(value: PlayerGestureMachine) { if (machine === value) machine = null }
  fun cancel() { machine?.cancel() }
  fun pointers(count: Int) {
    if (count > 1) { blocked = true; cancel() } else if (count == 0) blocked = false
  }
}

/** Observe every child hit path so a second contact on a button also cancels picture gestures. */
internal fun Modifier.observePlayerMultitouch(arbitration: PlayerGestureArbitration) = pointerInput(arbitration) {
  try {
    awaitPointerEventScope {
      while (true) {
        val pressed = awaitPointerEvent(PointerEventPass.Initial).changes.count { it.pressed }
        arbitration.pointers(pressed)
      }
    }
  } finally { arbitration.cancel(); arbitration.pointers(0) }
}

/** Own the whole overlay's hit region without interfering with its accessible child actions. */
internal fun Modifier.reservePlayerOverlayTouchArea() = pointerInput(Unit) {
  awaitPointerEventScope { while (true) awaitPointerEvent() }
}

@Composable
internal fun playerGestureBounds(width: Float, height: Float, minimumEdge: Float = 24f): GestureBounds {
  val insets = WindowInsets.safeGestures.union(WindowInsets.safeDrawing).asPaddingValues()
  val direction = LocalLayoutDirection.current
  return GestureBounds(
    maxOf(minimumEdge, insets.calculateLeftPadding(direction).value),
    maxOf(minimumEdge, insets.calculateTopPadding().value),
    width - maxOf(minimumEdge, insets.calculateRightPadding(direction).value),
    height - maxOf(minimumEdge, insets.calculateBottomPadding().value),
  )
}

@Composable
internal fun PlayerGestureFeedback(
  feedback: GestureFeedback?, bounds: GestureBounds, reducedMotion: Boolean,
  modifier: Modifier = Modifier, showSeekGuide: Boolean = false,
) {
  var last by remember { mutableStateOf<GestureFeedback?>(null) }
  if (feedback != null) last = feedback
  val opacity by animateFloatAsState(if (feedback == null) 0f else 1f,
    tween(if (reducedMotion) 0 else 130), label = "gesture-feedback-opacity")
  val value = last ?: return
  if (feedback == null && opacity == 0f) return
  val density = LocalDensity.current
  val scale = density.fontScale.coerceAtLeast(1f)
  val typography = MaterialTheme.typography
  val seekStyle = typography.titleLarge.copy(lineHeight = 24.sp, fontFeatureSettings = "tnum")
  val cancelStyle = typography.titleMedium
  val secondaryStyle = typography.labelSmall.copy(fontFeatureSettings = "tnum")
  val hintStyle = typography.bodySmall.copy(lineHeight = 14.sp)
  val cancelLabel = stringResource(R.string.gesture_release_cancel)
  val hint = if (value is GestureFeedback.Seek && showSeekGuide) stringResource(R.string.player_gestures_seek_first_hint) else null
  val brightnessLabel = if (value is GestureFeedback.Level && value.brightness) stringResource(R.string.gesture_brightness) else null
  val measurer = rememberTextMeasurer()
  val labelWidth = brightnessLabel?.let {
    remember(it, measurer, typography.bodyMedium, density) {
      measurer.measure(it, style = typography.bodyMedium).size.width / density.density
    }
  } ?: 0f
  val seekSize = if (value is GestureFeedback.Seek) remember(value.duration, value.origin, bounds.width, density,
    seekStyle, cancelStyle, secondaryStyle, hintStyle, cancelLabel, hint, measurer) {
    fun constraints(width: Float) = Constraints(maxWidth = ((width - 24).coerceAtLeast(1f) * density.density).roundToInt())
    val clock = playbackClock(maxOf(value.duration, value.origin))
    val primary = measurer.measure(clock, seekStyle, constraints = constraints(bounds.width)).size
    val cancel = measurer.measure(cancelLabel, cancelStyle, constraints = constraints(bounds.width)).size
    val elapsed = measurer.measure("+$clock", secondaryStyle, constraints = constraints(bounds.width)).size
    val remaining = measurer.measure("−$clock", secondaryStyle, constraints = constraints(bounds.width)).size
    val regularWidth = maxOf(112f, maxOf(primary.width, cancel.width, elapsed.width, remaining.width) / density.density + 24)
    val mainHeight = maxOf(primary.height, cancel.height) / density.density
    val subHeight = maxOf(elapsed.height, remaining.height) / density.density
    val regularHeight = maxOf(56f, mainHeight + subHeight + 16)
    val expandedWidth = if (hint != null) maxOf(156f, regularWidth) else regularWidth
    val expandedHeight = if (hint != null) {
      val hintHeight = measurer.measure(hint, hintStyle, constraints = constraints(expandedWidth.coerceAtMost(bounds.width))).size.height / density.density
      maxOf(76f, mainHeight + subHeight + hintHeight + 8)
    } else regularHeight
    SeekFeedbackSize(regularWidth, regularHeight, expandedWidth, expandedHeight)
  } else null
  val expanded = hint != null && value is GestureFeedback.Seek && !value.cancelled
  val seekMaxHeight = (bounds.height - 64).coerceAtLeast(1f)
  val width = when (value) {
    is GestureFeedback.Step -> 72f * scale
    is GestureFeedback.Level -> if (value.brightness) maxOf(40f * scale, labelWidth + 12) else 40f * scale
    is GestureFeedback.Seek -> if (expanded) requireNotNull(seekSize).expandedWidth else requireNotNull(seekSize).width
    GestureFeedback.Speed -> 52f * scale
  }.coerceAtMost(bounds.width)
  val height = when (value) {
    is GestureFeedback.Step -> 72f * scale
    is GestureFeedback.Level -> 108f + 28f * scale
    is GestureFeedback.Seek -> if (expanded) requireNotNull(seekSize).expandedHeight else requireNotNull(seekSize).height
    GestureFeedback.Speed -> 12f + 20f * scale
  }.coerceAtMost(if (value is GestureFeedback.Seek) seekMaxHeight else bounds.height)
  val feedbackBottom = gestureFeedbackBottom(bounds, height)
  val seekPosition = if (value is GestureFeedback.Seek && seekSize != null) seekFeedbackPosition(value.anchor, bounds, width, height,
    seekSize.expandedWidth.coerceAtMost(bounds.width), seekSize.expandedHeight.coerceAtMost(seekMaxHeight)) else null
  val x = when (value) {
    is GestureFeedback.Step -> value.anchor.x - width / 2
    is GestureFeedback.Level -> if (value.brightness) bounds.left + 56 - width / 2 else bounds.right - 56 - width / 2
    is GestureFeedback.Seek -> requireNotNull(seekPosition).x
    else -> (bounds.left + bounds.right - width) / 2
  }.coerceIn(bounds.left, (bounds.right - width).coerceAtLeast(bounds.left))
  val y = when (value) {
    is GestureFeedback.Step -> {
      val above = value.anchor.y - 48 - height / 2
      if (above >= bounds.top && above + height <= feedbackBottom) above else value.anchor.y + 48 - height / 2
    }
    is GestureFeedback.Level -> (bounds.top + bounds.bottom - height) / 2
    is GestureFeedback.Seek -> requireNotNull(seekPosition).y
    else -> bounds.top + 24
  }.coerceIn(bounds.top, (feedbackBottom - height).coerceAtLeast(bounds.top))
  Box(modifier.fillMaxSize().clearAndSetSemantics { }) {
    Column(
      Modifier.absoluteOffset(x.dp, y.dp).size(width.dp, height.dp).alpha(opacity)
        .background(if (value is GestureFeedback.Step) PilotPlayerTokens.gestureStep else PilotPlayerTokens.phoneFeedback,
          if (value is GestureFeedback.Step) CircleShape else RoundedCornerShape(if (value is GestureFeedback.Level) 20.dp else 12.dp)),
      horizontalAlignment = Alignment.CenterHorizontally,
      verticalArrangement = Arrangement.Center,
    ) {
      when (value) {
        is GestureFeedback.Step -> {
          PilotIcon(if (value.backwards) R.drawable.ic_player_rewind_ten else R.drawable.ic_player_forward_ten,
            modifier = Modifier.size(24.dp), tint = PilotPlayerTokens.foreground)
          Spacer(Modifier.height(4.dp))
          Text(stringResource(R.string.gesture_seek_seconds, signedSeconds(value.delta)),
            style = MaterialTheme.typography.labelMedium.copy(fontSize = 14.sp, lineHeight = 20.sp), color = PilotPlayerTokens.foreground)
        }
        is GestureFeedback.Seek -> {
          Text(if (value.cancelled) cancelLabel else playbackClock(value.target),
            modifier = Modifier.padding(horizontal = 12.dp), textAlign = TextAlign.Center,
            style = if (value.cancelled) cancelStyle else seekStyle, color = PilotPlayerTokens.foreground)
          Text(if (value.cancelled) playbackClock(value.origin) else signedTime(value.target - value.origin),
            modifier = Modifier.padding(horizontal = 12.dp), textAlign = TextAlign.Center,
            style = secondaryStyle, color = PilotPlayerTokens.secondary)
          if (expanded) Text(hint, modifier = Modifier.padding(horizontal = 12.dp),
            style = hintStyle, textAlign = TextAlign.Center, color = PilotPlayerTokens.secondary)
        }
        is GestureFeedback.Level -> {
          Text(if (!value.brightness && value.value == 0) stringResource(R.string.gesture_muted)
            else stringResource(R.string.player_volume_percent, value.value),
            style = secondaryStyle, color = PilotPlayerTokens.foreground)
          Spacer(Modifier.height(6.dp))
          Box(Modifier.size(4.dp, 72.dp).background(PilotPlayerTokens.gestureRail, CircleShape)) {
            Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().fillMaxHeight(value.value / 100f)
              .background(PilotPlayerTokens.foreground, CircleShape))
          }
          Spacer(Modifier.height(4.dp))
          if (brightnessLabel != null) Text(brightnessLabel,
            style = typography.bodyMedium, color = PilotPlayerTokens.foreground)
          else PilotIcon(when {
            value.value == 0 -> R.drawable.ic_volume_muted
            value.value <= 33 -> R.drawable.ic_volume
            value.value <= 66 -> R.drawable.ic_volume_medium
            else -> R.drawable.ic_volume_loud
          }, modifier = Modifier.size(18.dp), tint = PilotPlayerTokens.foreground)
        }
        GestureFeedback.Speed -> Text("2×", style = typography.labelLarge, color = PilotPlayerTokens.foreground)
      }
    }
  }
}

private data class SeekFeedbackSize(val width: Float, val height: Float, val expandedWidth: Float, val expandedHeight: Float)

internal fun signedSeconds(value: Double) = (if (value < 0) "−" else "+") + abs(value).roundToInt()
internal fun signedTime(value: Double) = (if (value < 0) "−" else "+") + playbackClock(abs(value))
