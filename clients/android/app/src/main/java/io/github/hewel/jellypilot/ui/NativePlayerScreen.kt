@file:OptIn(
  androidx.compose.material3.ExperimentalMaterial3Api::class,
  androidx.compose.foundation.layout.ExperimentalLayoutApi::class,
)
@file:androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)

package io.github.hewel.jellypilot.ui

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

@Composable
private fun PlaybackTitleSweep(
  title: String,
  subtitle: String?,
  logo: ArtworkUi? = null,
  modifier: Modifier = Modifier,
) {
  val transition = rememberInfiniteTransition(label = "loadingSweep")
  val rawPhase by transition.animateFloat(
    initialValue = 0f,
    targetValue = 1f,
    animationSpec = infiniteRepeatable(
      animation = tween(durationMillis = 1800, easing = LinearEasing),
      repeatMode = RepeatMode.Restart,
    ),
    label = "sweepPhase",
  )
  val fill = if (rawPhase < 0.72f) {
    val t = rawPhase / 0.72f
    1f - (1f - t) * (1f - t) * (1f - t)
  } else {
    1f
  }
  Column(
    modifier = modifier.padding(horizontal = 32.dp),
    horizontalAlignment = Alignment.CenterHorizontally,
    verticalArrangement = Arrangement.spacedBy(12.dp),
  ) {
    Box(contentAlignment = Alignment.Center) {
      if (logo != null) {
        MediaLogo(logo, title, Modifier.alpha(0.24f), 260.dp, 96.dp, maxTitleLines = 1, alignment = Alignment.Center)
        MediaLogo(
          logo,
          title,
          Modifier.drawWithContent {
            clipRect(right = size.width * fill) { this@drawWithContent.drawContent() }
          },
          260.dp,
          96.dp,
          maxTitleLines = 1,
          alignment = Alignment.Center,
        )
      } else {
        val style = MaterialTheme.typography.displaySmall.copy(fontSize = 32.sp, lineHeight = 38.sp)
        Text(
          text = title,
          style = style,
          color = Color.White.copy(alpha = 0.28f),
          textAlign = TextAlign.Center,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
        )
        Text(
          text = title,
          style = style,
          color = Color.White,
          textAlign = TextAlign.Center,
          maxLines = 1,
          overflow = TextOverflow.Ellipsis,
          modifier = Modifier.drawWithContent {
            clipRect(right = size.width * fill) { this@drawWithContent.drawContent() }
          },
        )
      }
    }
    Box(
      modifier = Modifier
        .width(200.dp)
        .height(3.dp)
        .clip(RoundedCornerShape(99.dp))
        .background(Color.White.copy(alpha = 0.16f)),
    ) {
      Box(
        modifier = Modifier
          .fillMaxHeight()
          .fillMaxWidth(fill.coerceAtLeast(0.02f))
          .clip(RoundedCornerShape(99.dp))
          .background(Color.White),
      )
    }
    if (!subtitle.isNullOrBlank()) {
      Text(
        text = subtitle,
        style = MaterialTheme.typography.titleSmall,
        color = Color.White.copy(alpha = 0.72f),
        textAlign = TextAlign.Center,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
      )
    }
  }
}

private val PhoneTopScrim = Brush.verticalGradient(*PilotPlayerTokens.phoneTopScrim)
private val PhoneBottomScrim = Brush.verticalGradient(*PilotPlayerTokens.phoneBottomScrim)
private val PhoneSideScrim = Brush.horizontalGradient(*PilotPlayerTokens.phoneSideScrim)

@Composable
internal fun NativePlayerScreen(model: AppViewModel, player: NativePlayback, back: () -> Unit) {
  val app by model.state.collectAsStateWithLifecycle()
  val snapshot by player.snapshot.collectAsStateWithLifecycle()
  val gestureSeeking by player.gestureSeeking.collectAsStateWithLifecycle()
  val ready by player.ready.collectAsStateWithLifecycle()
  val error by player.error.collectAsStateWithLifecycle()
  val showControls = stringResource(R.string.show_controls)
  val playback = app.playbackUi
  val touchExploration = rememberTouchExploration()
  val paused = snapshot.paused && (snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING)
  val chrome = rememberPlayerChrome(snapshot.generation, paused, touchExploration, playing = snapshot.isPlaying)
  var gestureFeedback by remember(snapshot.generation) { mutableStateOf<GestureFeedback?>(null) }
  var seekGuideSeen by rememberSaveable { mutableStateOf(false) }
  var showSeekGuide by remember(snapshot.generation) { mutableStateOf(false) }
  val gestureArbitration = remember(snapshot.generation) { PlayerGestureArbitration() }
  val panel = chrome.panel
  val playbackError = error ?: snapshot.error?.message
  // Keep the touch lock across episode changes, not across visits to the player.
  var locked by rememberSaveable(playbackError) { mutableStateOf(false) }
  val controls = !locked && (chrome.visible || touchExploration) && gestureFeedback == null && panel == null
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
  var bottomHeight by remember { mutableStateOf(116.dp) }
  val inputMode = LocalInputModeManager.current
  var controlsFocused by remember { mutableStateOf(false) }
  LaunchedEffect(controlsFocused, inputMode.inputMode, chrome) {
    chrome.focused = controlsFocused && inputMode.inputMode == InputMode.Keyboard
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
  PilotTheme(dark = true) {
    BoxWithConstraints(Modifier.fillMaxSize().background(Color.Black)) {
      val landscape = maxWidth > maxHeight
      val panelHeight = maxHeight * 0.8f
      val density = LocalDensity.current
      val rtl = LocalLayoutDirection.current == LayoutDirection.Rtl
      val compact = playerControlsReflow(maxWidth, maxHeight, density.fontScale)
      val bottomShade = maxOf(216.dp, bottomHeight + 96.dp)
      val panelWidth = if (maxWidth >= 960.dp) 380.dp else 340.dp
      val sideShade = minOf(maxWidth, panelWidth + 240.dp)
      val gestureBounds = playerGestureBounds(maxWidth.value, maxHeight.value)
      val feedbackBounds = playerGestureBounds(maxWidth.value, maxHeight.value, minimumEdge = 0f)
      Box(
        Modifier
          .fillMaxSize()
          .observePlayerMultitouch(gestureArbitration)
          .onFocusChanged { controlsFocused = it.hasFocus }
          .onPreviewKeyEvent { event ->
            if (event.type != KeyEventType.KeyDown || panel != null || locked) return@onPreviewKeyEvent false
            when (event.key) {
              Key.MediaPlayPause -> {
                if (snapshot.paused) model.playPlayback() else model.pausePlayback()
                chrome.reveal()
                true
              }
              Key.MediaPlay -> {
                model.playPlayback()
                chrome.interacted()
                true
              }
              Key.MediaPause -> {
                model.pausePlayback()
                chrome.reveal()
                true
              }
              Key.MediaRewind -> {
                model.seekPlayback((snapshot.positionSeconds - 10.0).coerceAtLeast(0.0))
                chrome.reveal()
                true
              }
              Key.MediaFastForward -> {
                val maxDur = snapshot.durationSeconds ?: (snapshot.positionSeconds + 10.0)
                model.seekPlayback((snapshot.positionSeconds + 10.0).coerceAtMost(maxDur))
                chrome.reveal()
                true
              }
              Key.MediaNext -> {
                if (playback?.canNext == true) { model.nextEpisode(); true } else false
              }
              Key.MediaPrevious -> {
                if (playback?.canPrevious == true) { model.previousEpisode(); true } else false
              }
              Key.DirectionCenter, Key.Enter -> {
                if (!controls) {
                  if (snapshot.paused) model.playPlayback() else model.pausePlayback()
                  chrome.reveal()
                  true
                } else false
              }
              Key.DirectionLeft -> {
                if (!controls) {
                  model.seekPlayback((snapshot.positionSeconds - 10.0).coerceAtLeast(0.0))
                  chrome.reveal()
                  true
                } else false
              }
              Key.DirectionRight -> {
                if (!controls) {
                  val maxDur = snapshot.durationSeconds ?: (snapshot.positionSeconds + 10.0)
                  model.seekPlayback((snapshot.positionSeconds + 10.0).coerceAtMost(maxDur))
                  chrome.reveal()
                  true
                } else false
              }
              Key.DirectionUp, Key.DirectionDown, Key.Menu -> {
                if (!controls) {
                  chrome.reveal()
                  true
                } else false
              }
              else -> false
            }
          }
          .focusGroup(),
      ) {
        val videoModifier = if (player.useHardwareExoPlayer && snapshot.videoWidth > 0 && snapshot.videoHeight > 0) {
          Modifier
            .align(Alignment.Center)
            .aspectRatio(snapshot.videoWidth.toFloat() / snapshot.videoHeight.toFloat())
        } else {
          Modifier.fillMaxSize()
        }
        AndroidView(
          modifier = videoModifier,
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
        if (player.useHardwareExoPlayer) {
          val cues by player.subtitleCues.collectAsStateWithLifecycle()
          AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { context ->
              androidx.media3.ui.SubtitleView(context).apply {
                setUserDefaultStyle()
                setUserDefaultTextSize()
              }
            },
            update = { subtitleView ->
              subtitleView.setCues(cues)
              val scale = (snapshot.subtitleSizePercent / 100f).coerceIn(0.5f, 2.0f)
              subtitleView.setFractionalTextSize(
                androidx.media3.ui.SubtitleView.DEFAULT_TEXT_SIZE_FRACTION * scale,
              )
            },
          )
        }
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
        ) else Box(Modifier.matchParentSize().clickable(interactionSource = null, indication = null,
          onClickLabel = controlsLabel, onClick = { if (touchExploration) chrome.reveal() else chrome.toggle() })
          .semantics { contentDescription = controlsLabel })
        if (!locked) PlayerGestureFeedback(gestureFeedback, feedbackBounds, app.preferences.reducedMotion,
          showSeekGuide = showSeekGuide)
        // Compact controls place notices inline instead of above the transport.
        val aboveTransport = controls && !compact && skipped != null
        val notices: (@Composable () -> Unit)? = if (locked || panel != null || (skipLabel == null && skipped == null)) null else {
          {
            Column(Modifier.skipShading(aboveTransport), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(8.dp)) {
              if (skipLabel != null) SkipAction(skipLabel, undo = false) { model.skipSegment(); chrome.interacted() }
              if (skipped != null) SkipUndo(model, skipped) { undoFocused = it }
            }
          }
        }
        if (controls) {
          Box(Modifier.matchParentSize().background(PilotPlayerTokens.phoneVeil))
          Box(Modifier.fillMaxWidth().height(128.dp).align(Alignment.TopCenter).background(PhoneTopScrim))
          Box(Modifier.fillMaxWidth().height(bottomShade).align(Alignment.BottomCenter).background(PhoneBottomScrim))
          val canLock = ready && playbackError == null &&
            (snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING)
          val lock = { chrome.hide(); locked = true }
          PlayerFullControls(
            snapshot.copy(seekable = snapshot.seekable && !gestureSeeking), playback, ready, back,
            playPause = { if (snapshot.paused) model.playPlayback() else model.pausePlayback(); chrome.interacted() },
            seek = { model.seekPlayback(it); chrome.interacted() },
            dragging = { chrome.dragging = it; chrome.interacted() }, bottomHeight = { bottomHeight = it },
            notices = notices,
            more = {
              if (canLock && compact) PlayerLockButton(lock = lock)
              PanelButton(PlayerPanel.More, R.drawable.ic_settings, stringResource(R.string.player_settings),
                panelTriggers, enabled = true, open = chrome::open)
            },
          ) {
            PanelButton(PlayerPanel.Queue, R.drawable.ic_playlist, stringResource(R.string.player_episodes), panelTriggers,
              playback?.let { it.queue.isNotEmpty() || it.queueHasMore || it.canPrevious || it.canNext } == true,
              open = chrome::open)
            PanelButton(PlayerPanel.Audio, R.drawable.ic_headphones, stringResource(R.string.player_audio),
              panelTriggers, snapshot.tracks.any { it.kind == TrackKind.AUDIO }, open = chrome::open)
            PanelButton(PlayerPanel.Subtitles, R.drawable.ic_subtitles, stringResource(R.string.player_subtitles), panelTriggers,
              ready && (snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING), open = chrome::open)
          }
          if (canLock && !compact) PlayerLockButton(
            Modifier.align(AbsoluteAlignment.CenterLeft).absoluteOffset(x = 24.dp, y = (-8).dp), lock)
        }
        if (playbackError == null && (snapshot.status == PlayerStatus.LOADING || !ready)) {
          PlaybackTitleSweep(
            title = cleanMediaName(playback?.title ?: stringResource(R.string.player)),
            subtitle = playback?.episodeLabel?.let(::cleanMediaName),
            logo = playback?.logo,
            modifier = Modifier.align(Alignment.Center),
          )
        } else if (playbackError == null && snapshot.status == PlayerStatus.BUFFERING) {
          CircularProgressIndicator(Modifier.align(Alignment.Center).size(32.dp), color = Color.White)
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
        if (notices != null && !(controls && compact)) {
          // A wide Undo row must not overlap transport on a short landscape display.
          Box(Modifier.align(if (aboveTransport) Alignment.TopEnd else Alignment.BottomEnd)
            .padding(horizontal = 24.dp)
            .then(if (aboveTransport) Modifier.padding(top = 64.dp)
              else Modifier.padding(bottom = if (controls) bottomHeight + 12.dp else 24.dp))) {
            notices()
          }
        }
        app.error?.let { message ->
          Snackbar(modifier = Modifier.align(Alignment.TopCenter).padding(top = if (controls) 80.dp else 16.dp)
            .widthIn(max = 480.dp).padding(horizontal = 16.dp).reservePlayerOverlayTouchArea().semantics { liveRegion = LiveRegionMode.Polite },
            dismissAction = { IconButton(onClick = model::dismissError) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) } },
          ) { Text(message) }
        }
      }
      panel?.let { selected ->
        val content: @Composable () -> Unit = {
          PlayerPanelContent(selected, snapshot, playback, model, chrome::close, open = chrome::open,
            back = if (chrome.panelOrigin != null && selected != chrome.panelOrigin) chrome::back else null,
            restoreRow = chrome.restoreRow)
        }
        Dialog(onDismissRequest = chrome::back, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
          BackHandler { chrome.back() }
          PlayerDialogSystemBars()
          Box(Modifier.fillMaxSize()) {
            Box(Modifier.matchParentSize().background(PilotPlayerTokens.phoneVeil)
              .clickable(interactionSource = null, indication = null, onClick = chrome::close).clearAndSetSemantics { })
            CompositionLocalProvider(LocalContentColor provides PilotPlayerTokens.foreground) {
              if (landscape) {
                Spacer(Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(sideShade).drawWithCache {
                  onDrawBehind { scale(if (rtl) -1f else 1f, 1f) { drawRect(PhoneSideScrim) } }
                })
                Box(Modifier.align(Alignment.CenterEnd).padding(16.dp).width(panelWidth).reservePlayerOverlayTouchArea()) {
                  content()
                }
              } else {
                Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().heightIn(max = panelHeight)
                  .sheetFade(SheetDarkBase, 0.92f).padding(top = SheetLeadIn, bottom = 16.dp),
                  contentAlignment = Alignment.TopCenter) {
                  Box(Modifier.widthIn(max = SheetMaxWidth).fillMaxWidth().reservePlayerOverlayTouchArea()) { content() }
                }
              }
            }
          }
        }
      }
    }
  }
}

@Composable
private fun PanelButton(panel: PlayerPanel, icon: Int, title: String, triggers: Map<PlayerPanel, FocusRequester>,
  enabled: Boolean, open: (PlayerPanel) -> Unit) {
  val tint = if (enabled) PilotPlayerTokens.foreground else PilotPlayerTokens.disabled
  IconButton(onClick = { open(panel) }, enabled = enabled,
    modifier = Modifier.size(48.dp).focusRequester(triggers.getValue(panel))) {
    PhoneChromeIcon(icon, title, Modifier.size(24.dp), tint)
  }
}

private fun Modifier.skipShading(topAligned: Boolean) = drawWithCache {
  val inset = 24.dp.toPx()
  val anchor = Offset(size.width + inset, if (topAligned) -inset else size.height + inset)
  val width = maxOf(280.dp.toPx(), anchor.x * 1.8f)
  val height = size.height + inset + 96.dp.toPx()
  val shade = Brush.radialGradient(*PilotPlayerTokens.phoneCornerScrim, center = anchor, radius = width * 1.42f)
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
    )
  }
}

@Composable
private fun SkipUndo(model: AppViewModel, segment: SkippedSegmentUi, focusChanged: (Boolean) -> Unit) {
  val currentFocusChanged by rememberUpdatedState(focusChanged)
  DisposableEffect(Unit) { onDispose { currentFocusChanged(false) } }
  val modifier = Modifier.reservePlayerOverlayTouchArea().onFocusChanged { focusChanged(it.hasFocus) }
    .focusGroup().semantics { liveRegion = LiveRegionMode.Polite }
  Row(modifier.widthIn(max = 360.dp), verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(10.dp)) {
    Column(Modifier.weight(1f, fill = false)) {
      Text(stringResource(R.string.player_skipped), style = phoneChromeTextStyle(MaterialTheme.typography.titleSmall),
        color = PilotPlayerTokens.foreground)
      Text(stringResource(R.string.player_skipped_range, playbackClock(segment.fromSeconds), playbackClock(segment.toSeconds)),
        style = phoneChromeTextStyle(MaterialTheme.typography.bodySmall), color = PilotPlayerTokens.phoneMeta)
    }
    SkipAction(stringResource(R.string.undo), undo = true, onClick = model::undoSkip)
    IconButton(onClick = model::dismissSkipUndo, modifier = Modifier.size(48.dp)) {
      PilotIcon(R.drawable.ic_x, stringResource(R.string.close), Modifier.size(20.dp), PilotPlayerTokens.foreground)
    }
  }
}

internal fun playbackClock(seconds: Double): String {
  val whole = seconds.takeIf { it.isFinite() && it >= 0 }?.toLong() ?: 0L
  return if (whole < 3_600) String.format(Locale.ROOT, "%02d:%02d", whole / 60, whole % 60)
  else String.format(Locale.ROOT, "%d:%02d:%02d", whole / 3_600, whole / 60 % 60, whole % 60)
}
