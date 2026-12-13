@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class, androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package io.github.hewel.jellypilot.ui

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.NativePlayback
import io.github.hewel.jellypilot.PlayerDialogSystemBars
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.PlayerStatus
import io.github.hewel.jellypilot.player.TrackKind
import io.github.hewel.jellypilot.player.VideoBackdrop
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

private val PhoneTopScrim = Brush.verticalGradient(*PilotPlayerTokens.phoneTopScrim.toTypedArray())
private val PhoneBottomScrim = Brush.verticalGradient(*PilotPlayerTokens.phoneBottomScrim.toTypedArray())
private val PhoneSideScrim = Brush.horizontalGradient(*PilotPlayerTokens.phoneSideScrim.toTypedArray())
private val TabletTopScrim = Brush.verticalGradient(listOf(PilotPlayerTokens.topScrim, Color.Transparent))
private val TabletBottomScrim = Brush.verticalGradient(*PilotPlayerTokens.bottomScrim.toTypedArray())

@Composable
internal fun NativePlayerScreen(model: AppViewModel, player: NativePlayback, back: () -> Unit) {
  val app by model.state.collectAsStateWithLifecycle()
  val snapshot by player.snapshot.collectAsStateWithLifecycle()
  val gestureSeeking by player.gestureSeeking.collectAsStateWithLifecycle()
  val ready by player.ready.collectAsStateWithLifecycle()
  val error by player.error.collectAsStateWithLifecycle()
  val showControls = stringResource(R.string.show_controls)
  val playback = app.playbackUi
  val phone = LocalConfiguration.current.smallestScreenWidthDp < 600
  val touchExploration = rememberTouchExploration()
  val paused = snapshot.paused && (snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING)
  val chrome = rememberPlayerChrome(snapshot.generation, paused, phone, touchExploration, playing = snapshot.isPlaying)
  var gestureFeedback by remember(snapshot.generation) { mutableStateOf<GestureFeedback?>(null) }
  var seekGuideSeen by rememberSaveable { mutableStateOf(false) }
  var showSeekGuide by remember(snapshot.generation) { mutableStateOf(false) }
  val gestureArbitration = remember(snapshot.generation) { PlayerGestureArbitration() }
  val panel = chrome.panel
  val playbackError = error ?: snapshot.error?.message
  // Keep the touch lock across episode changes, not across visits to the player.
  var locked by rememberSaveable(phone, playbackError) { mutableStateOf(false) }
  val controls = !locked && (chrome.visible || touchExploration) && gestureFeedback == null && (!phone || panel == null)
  val lifecycle = LocalLifecycleOwner.current.lifecycle
  var foreground by remember(lifecycle) { mutableStateOf(lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) }
  val windowFocused = LocalWindowInfo.current.isWindowFocused
  val view = LocalView.current
  DisposableEffect(lifecycle, model) {
    val observer = LifecycleEventObserver { _, _ ->
      foreground = lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)
      if (!foreground) model.cancelPlaybackGestures()
    }
    lifecycle.addObserver(observer)
    onDispose { lifecycle.removeObserver(observer); model.cancelPlaybackGestures() }
  }
  LaunchedEffect(windowFocused, foreground, panel, touchExploration, snapshot.status, locked) {
    if (!windowFocused || !foreground || panel != null || touchExploration || locked ||
      snapshot.status == PlayerStatus.IDLE || snapshot.status == PlayerStatus.ENDED || snapshot.error != null) model.cancelPlaybackGestures()
  }
  val gestureActions = object : PlayerGestureActions {
    override fun playback() = GesturePlayback(snapshot.generation, snapshot.positionSeconds, snapshot.durationSeconds,
      snapshot.seekable && !player.gestureSeekActive, snapshot.isPlaying, snapshot.speed, snapshot.pictureBrightnessPercent,
      snapshot.pictureBrightnessAvailable, snapshot.volumePercent, snapshot.volumeAvailable, snapshot.muted,
      zoom = snapshot.pictureFraming.zoom)
    override fun toggleChrome() { if (touchExploration) chrome.reveal() else chrome.toggle() }
    override fun seeking() = model.beginGestureSeek()?.let {
      chrome.gestureSeeking = true
      GestureSeekCapture(it.token, it.positionSeconds)
    }
    override fun finishSeek(token: Long, target: Double?) { model.finishGestureSeek(token, target); chrome.gestureSeeking = false }
    override fun seek(target: Double) { model.seekPlayback(target) }
    override fun speed() = model.beginGestureSpeed()
    override fun finishSpeed(token: Long) { model.endGestureSpeed(token) }
    override fun brightness(value: Int) { player.pictureBrightness(value) }
    override fun zoom(value: Float) { player.previewPictureZoom(snapshot.generation, value) }
    override fun cancelZoom() { player.finishPictureZoom(snapshot.generation, commit = false) }
    override fun volume(value: Int) { model.setPlaybackVolume(value) }
    override fun restoreVolume(value: Int, muted: Boolean) { player.volume(value); player.mute(muted) }
    override fun feedback(value: GestureFeedback?) {
      if (value is GestureFeedback.Seek && gestureFeedback !is GestureFeedback.Seek) {
        showSeekGuide = !seekGuideSeen
        seekGuideSeen = true
      }
      gestureFeedback = value
      chrome.gestureFeedback = value != null
      if (value == null) chrome.interacted()
    }
    override fun recognizing(active: Boolean) { chrome.gestureRecognizing = active; if (!active) chrome.interacted() }
    @Suppress("DEPRECATION")
    override fun completed(value: GestureFeedback) {
      val message = when (value) {
        is GestureFeedback.Step -> view.context.getString(R.string.gesture_seek_seconds, signedSeconds(value.delta))
        is GestureFeedback.Seek -> view.context.getString(R.string.gesture_seek_to, playbackClock(value.target))
        is GestureFeedback.Level -> if (!value.brightness && value.value == 0) view.context.getString(R.string.gesture_muted)
          else view.context.getString(if (value.brightness) R.string.gesture_brightness_value else R.string.gesture_volume_value, value.value)
        is GestureFeedback.Zoom -> {
          player.finishPictureZoom(snapshot.generation, commit = true)
          view.context.getString(R.string.gesture_zoom_value, (value.value * 100).roundToInt())
        }
        GestureFeedback.Speed -> return
      }
      view.announceForAccessibility(message)
    }
  }
  var bottomHeight by remember { mutableStateOf(if (phone) 116.dp else 180.dp) }
  val inputMode = LocalInputModeManager.current
  var controlsFocused by remember { mutableStateOf(false) }
  LaunchedEffect(controlsFocused, inputMode.inputMode, phone, chrome) {
    chrome.focused = controlsFocused && (!phone || inputMode.inputMode == InputMode.Keyboard)
  }
  val panelTriggers = remember { PlayerPanel.entries.associateWith { FocusRequester() } }
  LaunchedEffect(panel, chrome.restoreTrigger) {
    chrome.restoreTrigger?.let { trigger ->
      // The panel window must leave composition before focus returns to its player trigger.
      withFrameNanos { }
      panelTriggers[trigger]?.requestFocus()
      chrome.restoredFocus()
    }
  }
  BackHandler(panel != null) { chrome.back() }
  val skipLabel = playback?.manualSkipLabel
  if (!locked && skipLabel != null && panel == null) LaunchedEffect(playback.currentItemId, skipLabel) { model.acknowledgeSkipPrompt(true) }
  val skipped = playback?.skippedSegment
  val undoId = skipped?.id
  var undoFocused by remember { mutableStateOf(false) }
  var undoRemaining by remember(undoId) { mutableLongStateOf(8_000L) }
  LaunchedEffect(undoId, undoFocused, touchExploration, panel) {
    if (undoId != null && !undoFocused && !touchExploration && panel == null) {
      while (undoRemaining > 0) { delay(250); undoRemaining -= 250 }
      model.dismissSkipUndo()
    }
  }
  val discRegistry = remember { BackdropDiscRegistry() }
  PilotTheme(dark = true) {
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
      val landscape = maxWidth > maxHeight
      val panelHeight = maxHeight * 0.8f
      val density = LocalDensity.current
      val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
      val compact = playerControlsReflow(maxWidth, maxHeight, density.fontScale)
      val topShade = if (phone) 112.dp else 96.dp
      val bottomShade = if (phone) maxOf(188.dp, bottomHeight + 72.dp) else maxOf(230.dp, bottomHeight + 40.dp)
      val sideShade = minOf(maxWidth, if (maxWidth < 720.dp) 490.dp else 545.dp)
      val generation = snapshot.generation
      val activeBackdrop = when {
        phone && landscape && panel != null -> VideoBackdrop(
          side = with(density) { sideShade.roundToPx() } * if (rtl) -1 else 1,
          radius = with(density) { 16.dp.toPx() },
          previewSubtitles = panel.isSubtitlePreview,
        )
        phone && !app.preferences.reducedMotion && !locked && panel == null && discRegistry.discs.isNotEmpty() ->
          VideoBackdrop(radius = with(density) { 12.dp.toPx() }, discs = discRegistry.discs)
        else -> null
      }
      LaunchedEffect(player, generation, activeBackdrop) {
        player.videoBackdrop(generation, activeBackdrop)
      }
      DisposableEffect(player, generation) {
        onDispose { player.videoBackdrop(generation, null) }
      }
      val gestureBounds = playerGestureBounds(maxWidth.value, maxHeight.value)
      val feedbackBounds = playerGestureBounds(maxWidth.value, maxHeight.value, minimumEdge = 0f)
      PlayerSurfaceBox(if (phone) discRegistry else null, Modifier.fillMaxSize().observePlayerMultitouch(gestureArbitration)
        .onFocusChanged { controlsFocused = it.hasFocus }.focusGroup()) {
        AndroidView(
          modifier = Modifier.fillMaxSize(),
          factory = { context -> SurfaceView(context).apply {
            holder.addCallback(object : SurfaceHolder.Callback {
              override fun surfaceCreated(holder: SurfaceHolder) { player.attach(holder.surface) }
              override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) { player.resize(width, height) }
              override fun surfaceDestroyed(holder: SurfaceHolder) { player.detach() }
            })
          } },
          update = { it.keepScreenOn = snapshot.isPlaying && snapshot.admissionEligible },
          onRelease = { player.detach() },
        )
        val controlsLabel = if (controls) stringResource(R.string.player_hide_controls) else showControls
        if (locked) LockedPlayerSurface(
          active = foreground && windowFocused,
          accessible = touchExploration || inputMode.inputMode == InputMode.Keyboard,
          reducedMotion = app.preferences.reducedMotion,
        ) {
          locked = false
          chrome.reveal()
        } else if (!touchExploration) PlayerGestureSurface(
          generation = snapshot.generation,
          enabled = ready && foreground && windowFocused && panel == null && error == null &&
            snapshot.status in listOf(PlayerStatus.READY, PlayerStatus.BUFFERING) && snapshot.error == null &&
            (gestureFeedback != GestureFeedback.Speed || snapshot.isPlaying),
          shortcuts = app.preferences.playerGestures, label = controlsLabel,
          bounds = gestureBounds, actions = gestureActions, arbitration = gestureArbitration, modifier = Modifier.matchParentSize(),
          pinchOnly = !phone,
        ) else Box(Modifier.matchParentSize().clickable(interactionSource = null, indication = null,
          onClickLabel = controlsLabel, onClick = { if (touchExploration) chrome.reveal() else chrome.toggle() })
          .semantics { contentDescription = controlsLabel })
        if (!locked) PlayerGestureFeedback(gestureFeedback, feedbackBounds, app.preferences.reducedMotion,
          showSeekGuide = showSeekGuide)
        if (!controls && !phone) {
          Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(72.dp)
            .background(Brush.verticalGradient(listOf(Color.Transparent, PilotPlayerTokens.minimalScrim))))
          snapshot.durationSeconds?.takeIf { it.isFinite() && it > 0 }?.let { duration ->
            Box(Modifier.fillMaxWidth().height(4.dp).align(Alignment.BottomCenter)
              .alpha(if (snapshot.paused) 0.6f else 1f).background(PilotPlayerTokens.minimalRail)) {
              Box(Modifier.fillMaxHeight().fillMaxWidth((snapshot.positionSeconds / duration).toFloat().coerceIn(0f, 1f))
                .background(MaterialTheme.colorScheme.primary))
            }
          }
          if (snapshot.paused && snapshot.status == PlayerStatus.READY) Surface(
            modifier = Modifier.align(Alignment.Center).size(72.dp), shape = CircleShape,
            color = PilotPlayerTokens.chip, border = BorderStroke(1.dp, PilotPlayerTokens.border),
            onClick = chrome::reveal,
          ) {
            Box(contentAlignment = Alignment.Center) {
              PilotIcon(R.drawable.ic_player_pause, stringResource(R.string.show_controls), Modifier.size(28.dp), PilotPlayerTokens.foreground)
            }
          }
        }
        val notices: (@Composable () -> Unit)? = if (locked || panel != null || (skipLabel == null && !(phone && skipped != null))) null else {
          {
            Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(8.dp),
              modifier = if (phone) Modifier.skipShading() else Modifier) {
              if (skipLabel != null) {
                val skip = { model.skipSegment(); chrome.interacted() }
                if (phone) SkipAction(skipLabel, undo = false, onClick = skip)
                else Surface(onClick = skip, shape = CircleShape, color = PilotPlayerTokens.chip,
                  contentColor = PilotPlayerTokens.foreground, border = BorderStroke(1.dp, PilotPlayerTokens.border)) {
                  Box(Modifier.heightIn(min = 48.dp).padding(horizontal = 16.dp), contentAlignment = Alignment.Center) {
                    Text(skipLabel, style = MaterialTheme.typography.labelMedium)
                  }
                }
              }
              if (phone && skipped != null) SkipUndo(model, skipped) { undoFocused = it }
            }
          }
        }
        if (controls) {
          if (phone) Box(Modifier.matchParentSize().background(PilotPlayerTokens.phoneVeil))
          Box(Modifier.fillMaxWidth().height(topShade).align(Alignment.TopCenter)
            .background(if (phone) PhoneTopScrim else TabletTopScrim))
          Box(Modifier.fillMaxWidth()
            .height(bottomShade)
            .align(Alignment.BottomCenter).background(if (phone) PhoneBottomScrim else TabletBottomScrim))
          val canLock = phone && ready && playbackError == null &&
            (snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING)
          val lock = { chrome.hide(); locked = true }
          PlayerFullControls(
            snapshot.copy(seekable = snapshot.seekable && !gestureSeeking), playback, ready, back,
            playPause = { if (snapshot.paused) model.playPlayback() else model.pausePlayback(); chrome.interacted() },
            seek = { model.seekPlayback(it); chrome.interacted() }, volume = { model.setPlaybackVolume(it); chrome.interacted() },
            autoSkip = { model.setSessionAutoSkip(it); chrome.interacted() },
            dragging = { chrome.dragging = it; chrome.interacted() }, bottomHeight = { bottomHeight = it },
            phone = phone,
            notices = notices,
            more = {
              if (canLock && compact) PlayerLockButton(lock = lock)
              PanelButton(PlayerPanel.More, R.drawable.ic_settings, stringResource(R.string.player_settings),
                panelTriggers, enabled = true, phone = phone, open = chrome::open)
            },
          ) {
            PanelButton(PlayerPanel.Queue, R.drawable.ic_playlist,
              stringResource(if (phone) R.string.player_episodes else R.string.queue), panelTriggers,
              playback?.let { it.queue.isNotEmpty() || it.queueHasMore || it.canPrevious || it.canNext } == true,
              phone = phone, open = chrome::open)
            PanelButton(PlayerPanel.Audio, R.drawable.ic_headphones,
              stringResource(if (phone) R.string.player_audio else R.string.audio_tracks),
              panelTriggers, snapshot.tracks.any { it.kind == TrackKind.AUDIO }, phone = phone, open = chrome::open)
            PanelButton(PlayerPanel.Subtitles, R.drawable.ic_subtitles,
              stringResource(if (phone) R.string.player_subtitles else R.string.subtitle_tracks), panelTriggers,
              ready && snapshot.status in listOf(PlayerStatus.READY, PlayerStatus.BUFFERING), phone = phone, open = chrome::open)
            if (!phone) PanelButton(PlayerPanel.Video, R.drawable.ic_adjustments, stringResource(R.string.video_options),
              panelTriggers, true, open = chrome::open)
          }
          if (canLock && !compact) PlayerLockButton(
            Modifier.align(AbsoluteAlignment.CenterLeft).absoluteOffset(x = 24.dp, y = (-8).dp), lock)
        }
        if (playbackError == null && (snapshot.status == PlayerStatus.LOADING || snapshot.status == PlayerStatus.BUFFERING || !ready)) {
          CircularProgressIndicator(Modifier.align(Alignment.Center).size(32.dp))
        }
        if (playbackError != null) Surface(Modifier.align(Alignment.Center)
          .padding(16.dp).widthIn(max = 500.dp).reservePlayerOverlayTouchArea(),
          color = MaterialTheme.colorScheme.errorContainer, shape = MaterialTheme.shapes.medium) {
          Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.playback_error), style = MaterialTheme.typography.titleMedium)
            Text(playbackError, style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = back, modifier = Modifier.heightIn(min = 48.dp)) { Text(stringResource(R.string.back)) }
          }
        }
        if (notices != null && !(phone && controls && compact)) {
          // A wide Undo row must not overlap transport on a short landscape display.
          val aboveTransport = phone && controls && skipped != null
          Box(Modifier.align(if (aboveTransport) Alignment.TopEnd else Alignment.BottomEnd)
            .padding(horizontal = if (phone) 24.dp else 16.dp)
            .then(if (aboveTransport) Modifier.padding(top = 64.dp)
              else Modifier.padding(bottom = if (controls) bottomHeight + 12.dp else if (phone) 24.dp else 16.dp))) {
            notices()
          }
        }
        Column(Modifier.align(Alignment.TopCenter)
          .padding(top = if (controls) 80.dp else 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
          app.error?.let { message ->
            Snackbar(modifier = Modifier.widthIn(max = 480.dp).padding(horizontal = 16.dp).reservePlayerOverlayTouchArea().semantics { liveRegion = LiveRegionMode.Polite },
              dismissAction = { IconButton(onClick = model::dismissError) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) } },
            ) { Text(message) }
          }
          if (!phone && skipped != null) SkipUndo(model, null) { undoFocused = it }
        }
      }
      panel?.let { selected ->
        if (landscape) Dialog(onDismissRequest = chrome::back, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
          PlayerDialogSystemBars()
          Box(Modifier.fillMaxSize()) {
            Box(Modifier.matchParentSize().background(if (phone) PilotPlayerTokens.phoneVeil else PilotPlayerTokens.backdrop)
              .clickable(interactionSource = null, indication = null, onClick = chrome::close).clearAndSetSemantics { })
            if (phone) {
              Spacer(Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(sideShade).drawWithCache {
                onDrawBehind { scale(if (rtl) -1f else 1f, 1f) { drawRect(PhoneSideScrim) } }
              })
            }
            val panelModifier = Modifier.align(Alignment.CenterEnd).padding(16.dp)
              .widthIn(max = 340.dp).fillMaxWidth()
            val content: @Composable () -> Unit = {
              PlayerPanelContent(selected, snapshot, playback, model, chrome::close, open = chrome::open,
                back = if (chrome.panelOrigin != null && selected != chrome.panelOrigin) chrome::back else null,
                restoreRow = chrome.restoreRow, phone = phone)
            }
            if (phone) Box(panelModifier.reservePlayerOverlayTouchArea()) {
              CompositionLocalProvider(LocalContentColor provides PilotPlayerTokens.foreground) { content() }
            } else Surface(panelModifier.fillMaxHeight(), shape = MaterialTheme.shapes.large,
              color = MaterialTheme.colorScheme.surfaceContainer, content = content)
          }
        } else ModalBottomSheet(onDismissRequest = chrome::close,
          properties = ModalBottomSheetProperties(shouldDismissOnBackPress = false),
          containerColor = MaterialTheme.colorScheme.surfaceContainer) {
          BackHandler { chrome.back() }
          PlayerDialogSystemBars()
          Box(Modifier.fillMaxWidth().heightIn(max = panelHeight)) {
            PlayerPanelContent(selected, snapshot, playback, model, chrome::close, open = chrome::open,
              back = if (chrome.panelOrigin != null && selected != chrome.panelOrigin) chrome::back else null,
              restoreRow = chrome.restoreRow, phone = phone)
          }
        }
      }
    }
  }
}

@Composable
private fun PanelButton(panel: PlayerPanel, icon: Int, title: String, triggers: Map<PlayerPanel, FocusRequester>,
  enabled: Boolean, phone: Boolean = false, open: (PlayerPanel) -> Unit) {
  val tint = if (!enabled) PilotPlayerTokens.disabled else if (phone) PilotPlayerTokens.foreground else PilotPlayerTokens.secondary
  IconButton(onClick = { open(panel) }, enabled = enabled,
    modifier = Modifier.size(48.dp).focusRequester(triggers.getValue(panel))) {
    if (phone) PhoneChromeIcon(icon, title, Modifier.size(24.dp), tint)
    else PilotIcon(icon, title, tint = tint)
  }
}

@Composable
private fun PlayerSurfaceBox(
  registry: BackdropDiscRegistry?, modifier: Modifier, content: @Composable BoxScope.() -> Unit,
) {
  CompositionLocalProvider(LocalBackdropDiscRegistry provides registry) {
    Box(if (registry == null) modifier else modifier.onGloballyPositioned(registry::setRoot), content = content)
  }
}

private fun Modifier.skipShading() = drawWithCache {
  val anchor = Offset(size.width + 24.dp.toPx(), size.height + 24.dp.toPx())
  val width = maxOf(280.dp.toPx(), anchor.x * 1.8f)
  val height = anchor.y + 96.dp.toPx()
  val shade = Brush.radialGradient(*PilotPlayerTokens.phoneCornerScrim.toTypedArray(), center = anchor, radius = width * 1.42f)
  onDrawBehind {
    scale(1f, height / width, anchor) { drawCircle(shade, width * 1.42f, anchor) }
  }
}

@Composable
private fun SkipAction(label: String, undo: Boolean, onClick: () -> Unit) {
  IconButton(onClick, modifier = Modifier.size(48.dp)) {
    PhoneKnockoutActionDisc(
      icon = if (undo) R.drawable.ic_undo else R.drawable.ic_player_skip_forward,
      description = label,
      discSize = 48.dp,
      iconSize = if (undo) 23.dp else 24.dp,
      backdropKey = if (undo) "undo" else "skip",
    )
  }
}

@Composable
private fun SkipUndo(model: AppViewModel, phoneSegment: SkippedSegmentUi?, focusChanged: (Boolean) -> Unit) {
  val currentFocusChanged by rememberUpdatedState(focusChanged)
  DisposableEffect(Unit) { onDispose { currentFocusChanged(false) } }
  val modifier = Modifier.reservePlayerOverlayTouchArea().onFocusChanged { focusChanged(it.hasFocus) }
    .focusGroup().semantics { liveRegion = LiveRegionMode.Polite }
  val close: @Composable () -> Unit = {
    IconButton(onClick = model::dismissSkipUndo, modifier = Modifier.size(48.dp)) {
      PilotIcon(R.drawable.ic_x, stringResource(R.string.close), Modifier.size(20.dp), PilotPlayerTokens.foreground)
    }
  }
  if (phoneSegment != null) {
    Row(modifier.widthIn(max = 360.dp), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(10.dp)) {
      Column(Modifier.weight(1f, fill = false)) {
        Text(stringResource(R.string.player_skipped), style = phoneChromeTextStyle(MaterialTheme.typography.titleSmall),
          color = PilotPlayerTokens.foreground)
        Text(stringResource(R.string.player_skipped_range, playbackClock(phoneSegment.fromSeconds), playbackClock(phoneSegment.toSeconds)),
          style = phoneChromeTextStyle(MaterialTheme.typography.bodySmall), color = PilotPlayerTokens.phoneMeta)
      }
      SkipAction(stringResource(R.string.undo), undo = true, onClick = model::undoSkip)
      close()
    }
  } else Surface(modifier.padding(horizontal = 16.dp).widthIn(max = 360.dp), color = PilotPlayerTokens.notice,
    contentColor = PilotPlayerTokens.foreground, shape = MaterialTheme.shapes.medium) {
    Row(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
      Text(stringResource(R.string.skip_undone), Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
      TextButton(onClick = model::undoSkip, modifier = Modifier.heightIn(min = 48.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = PilotPlayerTokens.foreground)) { Text(stringResource(R.string.undo)) }
      close()
    }
  }
}

internal fun playbackClock(seconds: Double): String {
  val whole = seconds.takeIf { it.isFinite() && it >= 0 }?.toLong() ?: 0L
  return if (whole < 3_600) String.format(Locale.ROOT, "%02d:%02d", whole / 60, whole % 60)
  else String.format(Locale.ROOT, "%d:%02d:%02d", whole / 3_600, whole / 60 % 60, whole % 60)
}
