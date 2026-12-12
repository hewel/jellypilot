package io.github.hewel.jellypilot.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material3.IconButton
import androidx.compose.runtime.*
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.input.key.*
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R
import kotlinx.coroutines.delay

private const val HoldToUnlockMs = 600

@Composable
internal fun PlayerLockButton(modifier: Modifier = Modifier, lock: () -> Unit) {
  IconButton(lock, modifier.size(48.dp)) {
    PhoneChromeIcon(R.drawable.ic_player_unlock, stringResource(R.string.player_lock), Modifier.size(23.dp))
  }
}

/** Replaces the picture gesture surface. No player commands, including pause, are issued here. */
@Composable
internal fun LockedPlayerSurface(active: Boolean, accessible: Boolean, reducedMotion: Boolean, unlock: () -> Unit) {
  var taps by remember { mutableIntStateOf(0) }
  var visible by remember { mutableStateOf(true) }
  var holding by remember { mutableStateOf(false) }
  val currentUnlock by rememberUpdatedState(unlock)
  LaunchedEffect(taps, holding, accessible, active) {
    visible = true
    if (!holding && !accessible && active) {
      delay(2_000)
      visible = false
    }
  }
  Box(Modifier.fillMaxSize().testTag("locked-player").pointerInput(active) {
    if (active) detectTapGestures(onTap = { taps++ })
  }) {
    AnimatedVisibility(visible, Modifier.align(AbsoluteAlignment.CenterLeft).offset(y = (-8).dp),
      enter = EnterTransition.None, exit = if (reducedMotion) ExitTransition.None else fadeOut(tween(130))) {
      Box(Modifier.size(150.dp, 148.dp).drawWithCache {
        val edge = Offset(0f, size.height / 2)
        val radius = size.width * 1.42f
        val shade = Brush.radialGradient(*PilotPlayerTokens.lockScrim.toTypedArray(), center = edge, radius = radius)
        onDrawBehind { scale(1f, size.height / (2 * size.width), edge) { drawCircle(shade, radius, edge) } }
      }) {
        val label = stringResource(R.string.player_unlock)
        val progress by animateFloatAsState(if (holding) 1f else 0f,
          tween(if (holding) HoldToUnlockMs else 0, easing = LinearEasing), label = "unlock-progress")
        Box(Modifier.align(AbsoluteAlignment.CenterLeft).absoluteOffset(x = 24.dp).size(48.dp)
          .semantics {
            role = Role.Button
            contentDescription = label
            onClick { if (active) currentUnlock(); active }
          }
          .onKeyEvent {
            if (active && it.type == KeyEventType.KeyUp &&
              (it.key == Key.Enter || it.key == Key.DirectionCenter || it.key == Key.Spacebar)) {
              currentUnlock()
              true
            } else false
          }.focusable(active)
          .pointerInput(active) {
            if (!active) return@pointerInput
            awaitEachGesture {
              val down = awaitFirstDown()
              down.consume()
              holding = true
              try {
                // A release, interruption or exit from the actual icon target cancels the hold.
                val cancelled = withTimeoutOrNull(HoldToUnlockMs.toLong()) {
                  while (true) {
                    val change = awaitPointerEvent().changes.singleOrNull() ?: break
                    val p = change.position
                    if (change.id != down.id || change.isConsumed || !change.pressed ||
                      p.x < 0 || p.x >= size.width || p.y < 0 || p.y >= size.height) break
                    change.consume()
                  }
                  true
                }
                if (cancelled == null) currentUnlock()
              } finally { holding = false }
            }
          }
          .drawBehind {
            if (holding) {
              val radius = 21.5.dp.toPx()
              drawCircle(PilotPlayerTokens.foreground.copy(alpha = 0.22f), radius, style = Stroke(2.5.dp.toPx()))
              val inset = center.x - radius
              drawArc(PilotPlayerTokens.active, -90f, progress * 360f, false,
                topLeft = Offset(inset, inset), size = androidx.compose.ui.geometry.Size(radius * 2, radius * 2),
                style = Stroke(3.dp.toPx(), cap = StrokeCap.Round))
            }
          }, contentAlignment = Alignment.Center) {
          PhoneChromeIcon(R.drawable.ic_lock, modifier = Modifier.size(23.dp))
        }
      }
    }
  }
}
