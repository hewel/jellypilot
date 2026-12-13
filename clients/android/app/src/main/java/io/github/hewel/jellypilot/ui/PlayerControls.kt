@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Shadow
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow as DropShadow
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.BackdropDisc
import io.github.hewel.jellypilot.player.PlayerSnapshot
import io.github.hewel.jellypilot.player.PlayerStatus
import kotlin.math.roundToInt

internal class BackdropDiscRegistry {
  private var root: LayoutCoordinates? = null
  private val coordinates = mutableMapOf<String, LayoutCoordinates>()
  private val masks = mutableStateMapOf<String, BackdropDisc>()
  val discs by derivedStateOf { masks.keys.sorted().map { masks.getValue(it) } }

  fun setRoot(value: LayoutCoordinates) {
    root = value
    coordinates.forEach { (key, disc) -> measure(key, disc) }
  }

  fun update(key: String, disc: LayoutCoordinates) {
    coordinates[key] = disc
    measure(key, disc)
  }

  fun remove(key: String) {
    coordinates.remove(key)
    masks.remove(key)
  }

  private fun measure(key: String, disc: LayoutCoordinates) {
    val surface = root
    if (surface == null || !surface.isAttached || !disc.isAttached) {
      masks.remove(key)
      return
    }
    val box = surface.localBoundingBoxOf(disc, clipBounds = false)
    val radius = (minOf(box.width, box.height) / 2f - 0.5f).roundToInt().toFloat()
    if (radius <= 0.5f || box.right <= 0 || box.bottom <= 0 ||
      box.left >= surface.size.width || box.top >= surface.size.height) {
      masks.remove(key)
      return
    }
    masks[key] = BackdropDisc(box.center.x.roundToInt().toFloat(), box.center.y.roundToInt().toFloat(), radius)
  }
}

internal val LocalBackdropDiscRegistry = staticCompositionLocalOf<BackdropDiscRegistry?> { null }

@Composable
private fun Modifier.registerBackdropDisc(key: String?): Modifier {
  val registry = LocalBackdropDiscRegistry.current ?: return this
  if (key == null) return this
  DisposableEffect(registry, key) { onDispose { registry.remove(key) } }
  return onGloballyPositioned { registry.update(key, it) }
}

internal fun playerControlsReflow(width: Dp, height: Dp, fontScale: Float): Boolean =
  width < 560.dp || height < 320.dp || fontScale > 1.3f

@Composable
internal fun PlayerFullControls(
  snapshot: PlayerSnapshot, playback: PlaybackUi?, ready: Boolean, back: () -> Unit,
  playPause: () -> Unit, seek: (Double) -> Unit, dragging: (Boolean) -> Unit,
  bottomHeight: (Dp) -> Unit, more: @Composable () -> Unit = {},
  notices: (@Composable () -> Unit)? = null, panels: @Composable () -> Unit,
) {
  val density = LocalDensity.current
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val reflow = playerControlsReflow(maxWidth, maxHeight, density.fontScale)
    val gutter = if (maxWidth >= 960.dp) 24.dp else 16.dp
    val top: @Composable () -> Unit = {
      Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = back, modifier = Modifier.size(48.dp)) {
          PhoneChromeIcon(R.drawable.ic_chevron_left, stringResource(R.string.close_player), Modifier.size(24.dp))
        }
        more()
      }
    }
    val bottom: @Composable () -> Unit = {
      Column(
        Modifier.testTag("phone-player-bottom-chrome").fillMaxWidth()
          .onSizeChanged { with(density) { bottomHeight(it.height.toDp()) } }
          .padding(bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
      ) {
        val identity: @Composable (Modifier) -> Unit = { modifier ->
          Column(modifier, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(playback?.title ?: stringResource(R.string.player),
              style = phoneChromeTextStyle(MaterialTheme.typography.headlineSmall.copy(fontSize = 20.sp, lineHeight = 26.sp)),
              color = PilotPlayerTokens.foreground,
              maxLines = 1, overflow = TextOverflow.Ellipsis)
            playback?.episodeLabel?.let {
              Text(it, style = phoneChromeTextStyle(MaterialTheme.typography.bodySmall.copy(fontSize = 13.sp, lineHeight = 18.sp)),
                color = PilotPlayerTokens.phoneMeta,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
          }
        }
        if (reflow) {
          identity(Modifier.fillMaxWidth())
          FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) { panels() }
        } else Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), horizontalArrangement = Arrangement.spacedBy(16.dp),
          verticalAlignment = Alignment.CenterVertically) {
          identity(Modifier.weight(1f))
          Row(Modifier.offset(x = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically) { panels() }
        }
        PlayerTimeline(snapshot, ready, dragging, seek)
      }
    }
    Box(Modifier.align(Alignment.TopCenter).padding(start = gutter, end = gutter + 4.dp, top = if (reflow) 4.dp else 12.dp)) { top() }
    if (reflow) {
      Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth()
        .heightIn(max = (maxHeight - 56.dp).coerceAtLeast(0.dp)).verticalScroll(rememberScrollState()),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        PhoneTransport(snapshot, ready, playPause, seek)
        notices?.let {
          Box(Modifier.fillMaxWidth().padding(horizontal = gutter), contentAlignment = Alignment.CenterEnd) { it() }
        }
        Box(Modifier.fillMaxWidth().padding(horizontal = gutter)) { bottom() }
      }
    } else {
      Box(Modifier.align(Alignment.Center).offset(y = (-8).dp)) { PhoneTransport(snapshot, ready, playPause, seek) }
      Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().padding(horizontal = gutter)) { bottom() }
    }
  }
}

@Composable
private fun PhoneTransport(snapshot: PlayerSnapshot, ready: Boolean, playPause: () -> Unit, seek: (Double) -> Unit) {
  val enabled = ready && snapshot.status != PlayerStatus.IDLE && snapshot.status != PlayerStatus.LOADING
  val seekEnabled = enabled && snapshot.seekable && snapshot.durationSeconds?.let { it.isFinite() && it > 0 } == true
  val colors = PilotPlayerTokens
  val seekTint = if (seekEnabled) colors.foreground else colors.disabled
  BoxWithConstraints(Modifier.fillMaxWidth().height(72.dp), contentAlignment = Alignment.Center) {
    val gap = ((maxWidth - 184.dp) / 2).coerceIn(0.dp, 40.dp)
    Row(horizontalArrangement = Arrangement.spacedBy(gap), verticalAlignment = Alignment.CenterVertically) {
      IconButton(onClick = { seek((snapshot.positionSeconds - 10).coerceAtLeast(0.0)) }, enabled = seekEnabled,
        modifier = Modifier.size(56.dp)) {
        PhoneSeekDisc(R.drawable.ic_player_rewind_ten, stringResource(R.string.rewind_ten), seekTint, "rewind")
      }
      IconButton(onClick = playPause, enabled = enabled, modifier = Modifier.size(72.dp)) {
        PhoneKnockoutActionDisc(
          icon = if (snapshot.paused) R.drawable.ic_player_play_filled else R.drawable.ic_player_pause_filled,
          description = stringResource(if (snapshot.paused) R.string.play else R.string.pause),
          discSize = 64.dp,
          backdropKey = "play",
          iconSize = if (snapshot.paused) 28.dp else 26.dp,
          enabled = enabled,
          iconOffset = if (snapshot.paused) DpOffset(0.4.dp, 0.dp) else DpOffset.Zero,
        )
      }
      IconButton(onClick = { seek(snapshot.durationSeconds?.let { (snapshot.positionSeconds + 10).coerceAtMost(it) }
        ?: snapshot.positionSeconds + 10) }, enabled = seekEnabled, modifier = Modifier.size(56.dp)) {
        PhoneSeekDisc(R.drawable.ic_player_forward_ten, stringResource(R.string.forward_ten), seekTint, "forward")
      }
    }
  }
}

@Composable
private fun PhoneSeekDisc(icon: Int, description: String, tint: Color, backdropKey: String) {
  val colors = PilotPlayerTokens
  Box(Modifier.size(48.dp).registerBackdropDisc(backdropKey)
    .background(colors.seekDisc, CircleShape).border(1.dp, colors.seekDiscRim, CircleShape),
    contentAlignment = Alignment.Center) {
    // The arrow arc is centered at y = 13.11 in the 24-unit viewport.
    PilotIcon(icon, description, Modifier.size(28.dp).offset(y = (-1.3).dp), tint)
  }
}

@Composable
internal fun PhoneKnockoutActionDisc(
  icon: Int, description: String, discSize: Dp, iconSize: Dp,
  enabled: Boolean = true, iconOffset: DpOffset = DpOffset.Zero,
  backdropKey: String? = null,
) {
  val colors = PilotPlayerTokens
  Box(Modifier.size(discSize).registerBackdropDisc(backdropKey).playerActionDisc().alpha(if (enabled) 1f else 0.45f)) {
    // Isolate the disc so the glyph removes only the fill, not the video veil.
    Box(
      Modifier.fillMaxSize().graphicsLayer(compositingStrategy = CompositingStrategy.Offscreen)
        .background(colors.phoneActionDisc, CircleShape).border(1.dp, colors.phoneActionRim, CircleShape),
      contentAlignment = Alignment.Center,
    ) {
      PilotIcon(icon, description, Modifier.size(iconSize).graphicsLayer {
        translationX = iconOffset.x.toPx()
        translationY = iconOffset.y.toPx()
        blendMode = BlendMode.DstOut
      }, tint = Color.Black)
    }
  }
}

private fun Modifier.playerActionDisc() = dropShadow(
  CircleShape, DropShadow(16.dp, Color.Black.copy(alpha = 0.3f), offset = DpOffset(0.dp, 4.dp)),
)

@Composable
internal fun PhoneChromeIcon(icon: Int, description: String? = null, modifier: Modifier = Modifier,
  tint: Color = PilotPlayerTokens.foreground) {
  Box(modifier) {
    PilotIcon(icon, modifier = Modifier.matchParentSize().offset(y = 1.dp), tint = Color.Black.copy(alpha = 0.85f))
    PilotIcon(icon, description, Modifier.matchParentSize(), tint)
  }
}

@Composable
internal fun phoneChromeTextStyle(style: TextStyle): TextStyle = with(LocalDensity.current) {
  style.copy(shadow = Shadow(Color.Black.copy(alpha = 0.64f), Offset(0f, 1.dp.toPx()), blurRadius = 3.dp.toPx()))
}

@Composable
internal fun PlayerTimeline(
  snapshot: PlayerSnapshot,
  ready: Boolean,
  dragging: (Boolean) -> Unit,
  seek: (Double) -> Unit,
) {
  var position by remember(snapshot.generation) { mutableStateOf<Float?>(null) }
  val duration = snapshot.durationSeconds?.takeIf { it > 0 && it.isFinite() }
  val current = position?.toDouble() ?: snapshot.positionSeconds
  DisposableEffect(Unit) { onDispose { dragging(false) } }
  val elapsed = playbackClock(current)
  val remaining = duration?.let { "−" + playbackClock((it - current).coerceAtLeast(0.0)) } ?: "—"
  val timeStyle = phoneChromeTextStyle(MaterialTheme.typography.labelLarge.copy(fontSize = 13.sp, fontFeatureSettings = "tnum"))
  val tint = PilotPlayerTokens.foreground
  val rail: @Composable (Modifier) -> Unit = { modifier ->
    PlayerSlider(
      value = duration?.let { current.coerceIn(0.0, it).toFloat() } ?: 0f,
      change = { position = it; dragging(true) },
      finished = { position?.let { seek(it.toDouble()) }; position = null; dragging(false) },
      range = 0f..(duration?.toFloat() ?: 1f),
      enabled = ready && snapshot.seekable && duration != null && snapshot.status != PlayerStatus.LOADING,
      label = stringResource(R.string.seek), modifier = modifier, interacting = dragging,
      playedGradient = true, inactiveColor = PilotPlayerTokens.track, thumbSize = 12.dp,
    )
  }
  BoxWithConstraints(Modifier.fillMaxWidth()) {
    // Match end slots even when only one timestamp has crossed the one-hour boundary.
    val slot = with(LocalDensity.current) { (if ((duration ?: current) >= 3600) 80.sp else 50.sp).toDp() }
    if (maxWidth >= slot * 2 + 152.dp) {
      Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(elapsed, Modifier.width(slot), style = timeStyle, color = tint)
        rail(Modifier.weight(1f))
        Text(remaining, Modifier.width(slot), style = timeStyle, color = tint, textAlign = TextAlign.End)
      }
    } else Column {
      rail(Modifier.fillMaxWidth())
      Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(elapsed, style = timeStyle, color = tint)
        Text(remaining, style = timeStyle, color = tint)
      }
    }
  }
}

private val PlayedGradient = Brush.horizontalGradient(PilotPlayerTokens.played)

// Keep Material's touch/keyboard/accessibility behavior; replace only the visual track and thumb.
@Composable
internal fun PlayerSlider(
  value: Float,
  change: (Float) -> Unit,
  finished: () -> Unit,
  range: ClosedFloatingPointRange<Float>,
  enabled: Boolean,
  label: String,
  modifier: Modifier = Modifier,
  showThumb: Boolean = true,
  interacting: ((Boolean) -> Unit)? = null,
  activeColor: Color? = null,
  inactiveColor: Color? = null,
  thumbSize: Dp = 14.dp,
  thumbColor: Color = PilotPlayerTokens.foreground,
  playedGradient: Boolean = false,
  steps: Int = 0,
  marker: Float? = null,
) {
  val interactionSource = remember { MutableInteractionSource() }
  val contact = if (interacting == null) Modifier else {
    var touching by remember { mutableStateOf(false) }
    val dragged by interactionSource.collectIsDraggedAsState()
    val currentInteracting by rememberUpdatedState(interacting)
    LaunchedEffect(touching, dragged) { currentInteracting(touching || dragged) }
    DisposableEffect(Unit) { onDispose { currentInteracting(false) } }
    Modifier.pointerInput(enabled) {
      // Material3 1.4 omits PressInteraction before a drag (b/308501482).
      // Observe contact without consuming or replacing the Slider's seek input.
      try {
        awaitPointerEventScope {
          while (true) touching = awaitPointerEvent(PointerEventPass.Initial).changes.any { enabled && it.pressed }
        }
      } finally { touching = false }
    }
  }
  val active = activeColor ?: if (showThumb) LocalPilotColors.current.action else PilotPlayerTokens.foreground
  Slider(value = value, onValueChange = change, onValueChangeFinished = finished, valueRange = range, enabled = enabled,
    interactionSource = interactionSource, steps = steps,
    modifier = modifier.heightIn(min = PilotPlayerTokens.touchTarget).then(contact).semantics { contentDescription = label },
    thumb = {
      // Material centers the thumb slot, not its child. Give the slot the full
      // touch height so small thumbs don't sit against its top edge.
      Box(Modifier.height(PilotPlayerTokens.touchTarget), contentAlignment = Alignment.Center) {
        if (showThumb) Spacer(Modifier.size(thumbSize).testTag("player-slider-thumb").alpha(if (enabled) 1f else 0.3f)
          .then(if (playedGradient || marker != null) Modifier.dropShadow(CircleShape,
            DropShadow(4.dp, Color.Black.copy(alpha = 0.42f), offset = DpOffset(0.dp, 1.dp))) else Modifier)
          .background(thumbColor, CircleShape))
      }
    },
    track = { state ->
      val fraction = ((state.value - range.start) / (range.endInclusive - range.start)).coerceIn(0f, 1f)
      Box(Modifier.fillMaxWidth().height(if (marker == null) PilotPlayerTokens.trackHeight else 5.dp)
        .testTag("player-slider-track").background(inactiveColor ?: PilotPlayerTokens.rail, CircleShape)) {
        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction).alpha(if (enabled) 1f else 0.3f)
          .then(if (playedGradient) Modifier.background(PlayedGradient, CircleShape) else Modifier.background(active, CircleShape)))
        if (marker != null) Spacer(Modifier.matchParentSize().drawBehind {
          val x = size.width * (marker - range.start) / (range.endInclusive - range.start)
          drawLine(PilotPlayerTokens.foreground, Offset(x, center.y - 5.5.dp.toPx()), Offset(x, center.y + 5.5.dp.toPx()), 2.dp.toPx())
        })
      }
    },
  )
}
