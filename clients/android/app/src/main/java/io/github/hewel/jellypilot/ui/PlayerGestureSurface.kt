package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.*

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
  pinchOnly: Boolean = false,
) {
  val currentActions by rememberUpdatedState(actions)
  val density = LocalDensity.current.density
  Box(modifier.semantics {
    contentDescription = label
    onClick(label) { currentActions.toggleChrome(); true }
  }.pointerInput(generation, enabled, shortcuts, bounds, density, arbitration, pinchOnly) {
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
      override fun zoom(value: Float) = currentActions.zoom(value)
      override fun cancelZoom() = currentActions.cancelZoom()
      override fun feedback(value: GestureFeedback?) = currentActions.feedback(value)
      override fun recognizing(active: Boolean) = currentActions.recognizing(active)
      override fun completed(value: GestureFeedback) = currentActions.completed(value)
    }, pinchOnly)
    arbitration.attach(machine)
    try {
      awaitPointerEventScope {
        val touchSlop = viewConfiguration.touchSlop / density
        var pointer: PointerId? = null
        var firstDownInBounds = false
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
          val changes = event.changes
          clock = maxOf(clock, changes.maxOf { it.uptimeMillis })
          val held = changes.count { it.pressed }
          if (changes.any { it.isConsumed }) {
            machine.cancel(); blocked = held > 0; pointer = null
            continue
          }
          if (blocked) {
            if (held == 0) blocked = false
            continue
          }
          if (arbitration.blocked || machine.pinching) {
            val released = machine.pinching && held < 2
            if (held == 2 && (machine.pinching || arbitration.startsPinch)) {
              val first = changes.first { it.pressed }
              val second = changes.last { it.pressed }
              if (machine.pinching) {
                machine.movePinch((second.position - first.position).getDistance() / density)
              } else if (first.canStartPinch(pointer, firstDownInBounds) && second.canStartPinch(pointer, firstDownInBounds)) {
                machine.beginPinch(first.gesturePoint(density), second.gesturePoint(density), touchSlop, generation)
              }
            }
            pointer = null
            val consumedHere = machine.consuming
            if (consumedHere) changes.forEach {
              if (it.positionChangedIgnoreConsumed() || it.changedToUpIgnoreConsumed()) it.consume()
            }
            val finalEvent = awaitPointerEvent(PointerEventPass.Final)
            if (!consumedHere && finalEvent.changes.any { it.isConsumed }) machine.cancel()
            else if (released) machine.endPinch(clock)
            continue
          }
          if (pointer == null) changes.firstOrNull { it.changedToDownIgnoreConsumed() }?.let {
            pointer = it.id
            val point = it.gesturePoint(density)
            firstDownInBounds = bounds.contains(point)
            machine.down(point, clock)
          }
          changes.firstOrNull { it.id == pointer }?.let { change ->
            val point = change.gesturePoint(density)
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

private fun PointerInputChange.gesturePoint(density: Float) = GesturePoint(position.x / density, position.y / density)

private fun PointerInputChange.canStartPinch(previous: PointerId?, firstDownInBounds: Boolean) =
  type == PointerType.Touch && (changedToDownIgnoreConsumed() || (id == previous && firstDownInBounds))

/** Cancel in Initial, before a same-frame release can commit in the picture's Main pass. */
internal class PlayerGestureArbitration {
  private var machine: PlayerGestureMachine? = null
  var blocked = false
    private set
  var startsPinch = false
    private set
  fun attach(value: PlayerGestureMachine) { machine = value }
  fun detach(value: PlayerGestureMachine) { if (machine === value) machine = null }
  fun cancel() { machine?.cancel() }
  fun pointers(pressed: Int, involved: Int) {
    startsPinch = !blocked && pressed == 2 && involved == 2
    if ((involved > 1 && !blocked) || (involved > 2 && machine?.pinching == true)) cancel()
    blocked = pressed > 0 && (blocked || involved > 1)
  }
}

/** Observe every child hit path, including contacts that never reach the picture's modifier. */
internal fun Modifier.observePlayerMultitouch(arbitration: PlayerGestureArbitration) = pointerInput(arbitration) {
  try {
    awaitPointerEventScope {
      while (true) {
        val changes = awaitPointerEvent(PointerEventPass.Initial).changes
        // An up and a new down can belong to the same dispatch.
        arbitration.pointers(changes.count { it.pressed }, changes.count { it.pressed || it.previousPressed })
      }
    }
  } finally { arbitration.cancel(); arbitration.pointers(0, 0) }
}

/** Own the whole overlay's hit region without interfering with its accessible child actions. */
internal fun Modifier.reservePlayerOverlayTouchArea() = pointerInput(Unit) {
  awaitPointerEventScope { while (true) awaitPointerEvent() }
}

internal fun playerGestureBounds(width: Float, height: Float, minimumEdge: Float = 24f) =
  GestureBounds(minimumEdge, minimumEdge, width - minimumEdge, height - minimumEdge)
