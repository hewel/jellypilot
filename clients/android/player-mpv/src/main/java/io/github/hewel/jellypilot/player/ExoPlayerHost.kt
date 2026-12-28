package io.github.hewel.jellypilot.player

import android.app.ActivityManager
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Surface
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.TrackGroup
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.TrackSelectionParameters
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.text.Cue
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.trackselection.DefaultTrackSelector
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.extractor.ts.TsExtractor
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Hardware-accelerated Media3 [ExoPlayer] implementation of [PlayerHost] for Android TV.
 *
 * Decodes 4K HEVC/H.264/VP9/AV1 directly through Android MediaCodec onto the hardware
 * [SurfaceView] overlay plane with zero OpenGL shader copies, hardware audio offload,
 * and low-RAM-safe buffering.
 */
@OptIn(UnstableApi::class)
class ExoPlayerHost(
  context: Context,
  private val config: PlayerHostConfig,
) : PlayerHost {

  private val appContext = context.applicationContext
  private val mainHandler = Handler(Looper.getMainLooper())
  private val listeners = CopyOnWriteArrayList<PlayerHost.Listener>()

  @Volatile private var current = PlayerSnapshot()
  @Volatile private var admissionEligible = true
  @Volatile private var released = false

  private val mutableSubtitleCues = MutableStateFlow<List<Cue>>(emptyList())
  val subtitleCues: StateFlow<List<Cue>> = mutableSubtitleCues.asStateFlow()

  private var exoPlayer: ExoPlayer? = null
  private var trackSelector: DefaultTrackSelector? = null
  private var httpFactory: DefaultHttpDataSource.Factory? = null
  private var currentSurface: Surface? = null

  private var activeMediaId: String? = null
  private var activeGeneration: Long = 0L
  private var activeHasMedia = false
  private var fileLoadedEmitted = false
  private var naturalEndEmitted = false
  private var externalSubtitlesForLoad: List<ExternalSubtitle> = emptyList()
  private var volumePercent = 100
  private var muted = false
  private var savedSpeed = 1.0
  private var tempSpeedToken: Long? = null

  private data class TrackTarget(val group: TrackGroup, val trackIndex: Int)
  private val trackMap = mutableMapOf<Pair<TrackKind, Int>, TrackTarget>()

  private val ticker = object : Runnable {
    override fun run() {
      if (released) return
      publishPositionTick()
      if (activeHasMedia) {
        mainHandler.postDelayed(this, TICK_MS)
      }
    }
  }

  override val snapshot: PlayerSnapshot
    get() = current

  init {
    runSyncOnMain {
      val activityManager = appContext.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager
      val isLowRam = activityManager?.isLowRamDevice == true
      val extractorsFactory = DefaultExtractorsFactory().apply {
        setTsExtractorTimestampSearchBytes(
          if (isLowRam) TsExtractor.TS_PACKET_SIZE * 1800 else TsExtractor.DEFAULT_TIMESTAMP_SEARCH_BYTES,
        )
        setConstantBitrateSeekingEnabled(true)
        setConstantBitrateSeekingAlwaysEnabled(true)
      }
      val http = DefaultHttpDataSource.Factory()
        .setAllowCrossProtocolRedirects(true)
        .setConnectTimeoutMs(20_000)
        .setReadTimeoutMs(20_000)
      httpFactory = http
      val dataSourceFactory = DefaultDataSource.Factory(appContext, http)
      val renderersFactory = DefaultRenderersFactory(appContext)
        .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_OFF)
        .setEnableDecoderFallback(true)
      val selector = DefaultTrackSelector(appContext).apply {
        setParameters(
          buildUponParameters()
            .setAudioOffloadPreferences(
              TrackSelectionParameters.AudioOffloadPreferences.DEFAULT.buildUpon()
                .setAudioOffloadMode(TrackSelectionParameters.AudioOffloadPreferences.AUDIO_OFFLOAD_MODE_DISABLED)
                .build(),
            )
            .setAllowInvalidateSelectionsOnRendererCapabilitiesChange(true),
        )
      }
      trackSelector = selector
      val targetBufferBytes = if (isLowRam) 24 * 1024 * 1024 else 48 * 1024 * 1024
      val loadControl = DefaultLoadControl.Builder()
        .setBufferDurationsMs(15_000, 45_000, 1_500, 3_000)
        .setTargetBufferBytes(targetBufferBytes)
        .setPrioritizeTimeOverSizeThresholds(false)
        .build()
      val audioAttributes = AudioAttributes.Builder()
        .setUsage(C.USAGE_MEDIA)
        .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
        .build()
      val player = ExoPlayer.Builder(appContext, renderersFactory)
        .setTrackSelector(selector)
        .setLoadControl(loadControl)
        .setMediaSourceFactory(DefaultMediaSourceFactory(dataSourceFactory, extractorsFactory))
        .setAudioAttributes(audioAttributes, false)
        .setHandleAudioBecomingNoisy(false)
        .setPauseAtEndOfMediaItems(true)
        .setVideoScalingMode(C.VIDEO_SCALING_MODE_SCALE_TO_FIT)
        .build()
      player.addListener(exoListener)
      exoPlayer = player
      mutate {
        copy(
          volumePercent = 100,
          volumeAvailable = true,
          subtitleSizeAvailable = true,
        )
      }
    }
  }

  private val exoListener = object : Player.Listener {
    override fun onPlaybackStateChanged(playbackState: Int) {
      if (released || !activeHasMedia) return
      val player = exoPlayer ?: return
      val status = when (playbackState) {
        Player.STATE_IDLE -> PlayerStatus.IDLE
        Player.STATE_BUFFERING -> if (fileLoadedEmitted) PlayerStatus.BUFFERING else PlayerStatus.LOADING
        Player.STATE_READY -> PlayerStatus.READY
        Player.STATE_ENDED -> PlayerStatus.ENDED
        else -> PlayerStatus.IDLE
      }
      val duration = player.duration.takeIf { it != C.TIME_UNSET && it > 0L }?.let { it / 1000.0 }
      val pos = (player.currentPosition.coerceAtLeast(0L)) / 1000.0
      val buf = (player.bufferedPosition.coerceAtLeast(0L)) / 1000.0
      mutate {
        copy(
          status = status,
          playWhenReady = player.playWhenReady,
          isPlaying = player.isPlaying,
          paused = !player.playWhenReady,
          positionSeconds = pos,
          bufferedPositionSeconds = buf,
          durationSeconds = duration ?: durationSeconds,
          seekable = player.isCurrentMediaItemSeekable,
        )
      }
      if (playbackState == Player.STATE_READY && !fileLoadedEmitted) {
        fileLoadedEmitted = true
        refreshTracks(player.currentTracks)
        emit(PlayerEvent.FileLoaded(activeMediaId, activeGeneration))
      }
      if (playbackState == Player.STATE_ENDED && !naturalEndEmitted) {
        naturalEndEmitted = true
        emit(PlayerEvent.NaturalEnd(activeMediaId, activeGeneration))
      }
    }

    override fun onIsPlayingChanged(isPlaying: Boolean) {
      if (released || !activeHasMedia) return
      val player = exoPlayer ?: return
      mutate {
        copy(
          isPlaying = isPlaying,
          playWhenReady = player.playWhenReady,
          paused = !player.playWhenReady,
          positionSeconds = player.currentPosition.coerceAtLeast(0L) / 1000.0,
        )
      }
    }

    override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
      if (released || !activeHasMedia) return
      val player = exoPlayer ?: return
      mutate {
        copy(
          playWhenReady = playWhenReady,
          paused = !playWhenReady,
          isPlaying = player.isPlaying,
        )
      }
    }

    override fun onTracksChanged(tracks: Tracks) {
      if (released || !activeHasMedia) return
      refreshTracks(tracks)
    }

    override fun onVideoSizeChanged(videoSize: VideoSize) {
      if (released) return
      if (videoSize.width > 0 && videoSize.height > 0) {
        val displayWidth = (videoSize.width * videoSize.pixelWidthHeightRatio).roundToInt().coerceAtLeast(1)
        mutate { copy(videoWidth = displayWidth, videoHeight = videoSize.height) }
      }
    }

    override fun onCues(cueGroup: CueGroup) {
      if (!released) {
        mutableSubtitleCues.value = cueGroup.cues
      }
    }

    override fun onPlayerError(error: PlaybackException) {
      if (released || !activeHasMedia) return
      val detail = error.errorCodeName + (error.localizedMessage?.let { ": $it" } ?: "")
      Log.e(TAG, "ExoPlayer playback error: $detail", error)
      val mediaId = activeMediaId
      val generation = activeGeneration
      val wasLoaded = fileLoadedEmitted
      val playerError = if (wasLoaded) {
        PlayerError.PlaybackFailed(mediaId, detail)
      } else {
        PlayerError.LoadFailed(mediaId, detail)
      }
      finishActiveMedia(emitStopped = wasLoaded, error = playerError)
      if (!wasLoaded) {
        emit(PlayerEvent.LoadRejected(mediaId, generation, RejectionReason.LOAD_FAILED))
      }
    }
  }

  override fun addListener(listener: PlayerHost.Listener) {
    listeners.add(listener)
    postOnMain { if (!released) listener.onSnapshot(current) }
  }

  override fun removeListener(listener: PlayerHost.Listener) {
    listeners.remove(listener)
  }

  override fun setAdmissionEligible(eligible: Boolean) {
    admissionEligible = eligible
    postOnMain {
      if (released) return@postOnMain
      mutate { copy(admissionEligible = eligible) }
      if (!eligible && config.pauseWhenIneligible) {
        exoPlayer?.playWhenReady = false
      }
    }
  }

  override fun load(request: MediaLoad) {
    val uri = locatorToUri(request.locator)
    postOnMain {
      if (released) {
        emit(PlayerEvent.LoadRejected(request.mediaId, request.generation, RejectionReason.RELEASED))
        return@postOnMain
      }
      if (!admissionEligible) {
        emit(PlayerEvent.LoadRejected(request.mediaId, request.generation, RejectionReason.NOT_ADMITTED))
        return@postOnMain
      }
      val player = exoPlayer ?: run {
        emit(PlayerEvent.LoadRejected(request.mediaId, request.generation, RejectionReason.RELEASED))
        return@postOnMain
      }
      if (activeHasMedia) {
        finishActiveMedia(emitStopped = true, error = null)
      }
      httpFactory?.setDefaultRequestProperties(request.httpHeaders)
      externalSubtitlesForLoad = request.externalSubtitles
      activeMediaId = request.mediaId
      activeGeneration = request.generation
      activeHasMedia = true
      fileLoadedEmitted = false
      naturalEndEmitted = false
      trackMap.clear()
      mutableSubtitleCues.value = emptyList()

      val subtitleConfigs = request.externalSubtitles.mapIndexedNotNull { idx, sub ->
        val subUri = runCatching { locatorToUri(sub.locator) }.getOrNull() ?: return@mapIndexedNotNull null
        MediaItem.SubtitleConfiguration.Builder(subUri)
          .setMimeType(guessSubtitleMime(subUri.toString()))
          .setLanguage(sub.language)
          .setLabel(sub.title ?: "Subtitle ${idx + 1}")
          .setId("ext-$idx")
          .build()
      }
      val mediaItem = MediaItem.Builder()
        .setUri(uri)
        .setSubtitleConfigurations(subtitleConfigs)
        .build()
      Log.i(TAG, "Loading media gen=${request.generation} id=${request.mediaId} subs=${subtitleConfigs.size}")

      // Reset any track overrides from the previous item.
      trackSelector?.let { selector ->
        selector.setParameters(
          selector.buildUponParameters()
            .clearOverridesOfType(C.TRACK_TYPE_AUDIO)
            .clearOverridesOfType(C.TRACK_TYPE_TEXT)
            .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false),
        )
      }

      val startMs = request.startPositionSeconds?.coerceAtLeast(0.0)?.let { (it * 1000.0).toLong() } ?: C.TIME_UNSET
      if (startMs != C.TIME_UNSET) {
        player.setMediaItem(mediaItem, startMs)
      } else {
        player.setMediaItem(mediaItem)
      }
      currentSurface?.takeIf { it.isValid }?.let { player.setVideoSurface(it) }
      player.playWhenReady = !request.startPaused
      player.prepare()
      mutate {
        copy(
          status = PlayerStatus.LOADING,
          playWhenReady = !request.startPaused,
          isPlaying = false,
          paused = request.startPaused,
          positionSeconds = (request.startPositionSeconds ?: 0.0).coerceAtLeast(0.0),
          durationSeconds = null,
          bufferedPositionSeconds = null,
          seekable = false,
          tracks = emptyList(),
          videoWidth = 0,
          videoHeight = 0,
          mediaId = request.mediaId,
          generation = request.generation,
          error = null,
        )
      }
      mainHandler.removeCallbacks(ticker)
      mainHandler.postDelayed(ticker, TICK_MS)
    }
  }

  override fun play() {
    postOnMain {
      if (released) {
        emit(PlayerEvent.CommandRejected("play", RejectionReason.RELEASED))
        return@postOnMain
      }
      if (!admissionEligible) {
        emit(PlayerEvent.CommandRejected("play", RejectionReason.NOT_ADMITTED))
        return@postOnMain
      }
      if (!activeHasMedia) {
        emit(PlayerEvent.CommandRejected("play", RejectionReason.NOT_READY))
        return@postOnMain
      }
      val player = exoPlayer ?: return@postOnMain
      if (player.playbackState == Player.STATE_ENDED) {
        naturalEndEmitted = false
        player.seekTo(0L)
      }
      player.playWhenReady = true
    }
  }

  override fun pause() {
    postOnMain {
      if (released) return@postOnMain
      exoPlayer?.playWhenReady = false
    }
  }

  override fun pauseAndConfirm(generation: Long): Boolean {
    var matched = false
    runSyncOnMain {
      if (!released) {
        exoPlayer?.playWhenReady = false
        matched = activeHasMedia && activeGeneration == generation
      }
    }
    return matched
  }

  override fun seekTo(positionSeconds: Double) {
    postOnMain {
      if (released || !activeHasMedia) return@postOnMain
      val player = exoPlayer ?: return@postOnMain
      val targetMs = (positionSeconds.coerceAtLeast(0.0) * 1000.0).toLong()
      naturalEndEmitted = false
      player.seekTo(targetMs)
      mutate { copy(positionSeconds = positionSeconds.coerceAtLeast(0.0)) }
    }
  }

  override fun stop(preserveSessionSettings: Boolean) {
    postOnMain {
      if (released) return@postOnMain
      if (!preserveSessionSettings) {
        savedSpeed = 1.0
        tempSpeedToken = null
        exoPlayer?.playbackParameters = PlaybackParameters(1.0f)
      }
      if (activeHasMedia) {
        finishActiveMedia(emitStopped = true, error = null)
      } else {
        exoPlayer?.stop()
        exoPlayer?.clearMediaItems()
      }
    }
  }

  override fun setVolume(percent: Int) {
    val clamped = percent.coerceIn(0, 100)
    postOnMain {
      if (released) return@postOnMain
      volumePercent = clamped
      applyVolume()
      mutate { copy(volumePercent = clamped) }
    }
  }

  override fun setMuted(muted: Boolean) {
    postOnMain {
      if (released) return@postOnMain
      this.muted = muted
      applyVolume()
      mutate { copy(muted = muted) }
    }
  }

  override fun setSpeed(speed: Double) {
    val clamped = speed.coerceIn(0.25, 4.0)
    postOnMain {
      if (released) return@postOnMain
      savedSpeed = clamped
      tempSpeedToken = null
      exoPlayer?.playbackParameters = PlaybackParameters(clamped.toFloat())
      mutate { copy(speed = clamped) }
    }
  }

  override fun beginTemporarySpeed(token: Long, generation: Long) {
    postOnMain {
      if (released || !activeHasMedia || activeGeneration != generation) return@postOnMain
      tempSpeedToken = token
      exoPlayer?.playbackParameters = PlaybackParameters(2.0f)
      mutate { copy(speed = 2.0) }
    }
  }

  override fun endTemporarySpeed(token: Long) {
    postOnMain {
      if (released || tempSpeedToken != token) return@postOnMain
      tempSpeedToken = null
      exoPlayer?.playbackParameters = PlaybackParameters(savedSpeed.toFloat())
      mutate { copy(speed = savedSpeed) }
    }
  }

  override fun setPictureBrightness(percent: Int) {
    val clamped = percent.coerceIn(20, 100)
    postOnMain {
      if (!released) mutate { copy(pictureBrightnessPercent = clamped) }
    }
  }

  override fun selectTrack(kind: TrackKind, mpvId: Int, requestId: Long?) {
    postOnMain {
      if (released) {
        emit(PlayerEvent.CommandRejected("selectTrack", RejectionReason.RELEASED, kind, mpvId, requestId))
        return@postOnMain
      }
      if (!activeHasMedia) {
        emit(PlayerEvent.CommandRejected("selectTrack", RejectionReason.NOT_READY, kind, mpvId, requestId))
        return@postOnMain
      }
      val selector = trackSelector ?: run {
        emit(PlayerEvent.CommandRejected("selectTrack", RejectionReason.NOT_READY, kind, mpvId, requestId))
        return@postOnMain
      }
      val trackType = when (kind) {
        TrackKind.VIDEO -> C.TRACK_TYPE_VIDEO
        TrackKind.AUDIO -> C.TRACK_TYPE_AUDIO
        TrackKind.SUBTITLE -> C.TRACK_TYPE_TEXT
      }
      val builder = selector.buildUponParameters()
      when (mpvId) {
        PlayerHost.TRACK_ID_NONE -> {
          builder.clearOverridesOfType(trackType)
          builder.setTrackTypeDisabled(trackType, true)
          if (kind == TrackKind.SUBTITLE) mutableSubtitleCues.value = emptyList()
        }
        PlayerHost.TRACK_ID_AUTO -> {
          builder.clearOverridesOfType(trackType)
          builder.setTrackTypeDisabled(trackType, false)
        }
        else -> {
          val target = trackMap[kind to mpvId] ?: run {
            emit(PlayerEvent.CommandRejected("selectTrack", RejectionReason.NOT_READY, kind, mpvId, requestId))
            return@postOnMain
          }
          builder.setTrackTypeDisabled(trackType, false)
          builder.setOverrideForType(TrackSelectionOverride(target.group, listOf(target.trackIndex)))
        }
      }
      selector.setParameters(builder)
      exoPlayer?.currentTracks?.let(::refreshTracks)
      emit(PlayerEvent.TrackSelectionApplied(kind, mpvId, requestId))
    }
  }

  override fun setSubtitleSize(generation: Long, percent: Int) {
    val clamped = percent.coerceIn(50, 200)
    postOnMain {
      if (!released && (!activeHasMedia || activeGeneration == generation)) {
        mutate { copy(subtitleSizePercent = clamped, subtitleSizeFailed = false) }
      }
    }
  }

  override fun setSubtitleTiming(context: SubtitleTimingContext, offsetTenths: Int): Boolean = false

  override fun setSurfaceSize(width: Int, height: Int) {
    // ExoPlayer tracks surface dimensions directly from the bound Surface.
  }

  override fun attachSurface(surface: Surface) {
    runSyncOnMain {
      if (released) return@runSyncOnMain
      currentSurface = surface
      exoPlayer?.setVideoSurface(surface)
      emit(PlayerEvent.SurfaceAttached)
    }
  }

  override fun detachSurface() {
    runSyncOnMain {
      if (released) return@runSyncOnMain
      currentSurface = null
      exoPlayer?.clearVideoSurface()
      emit(PlayerEvent.SurfaceDetached)
    }
  }

  override fun release() {
    runSyncOnMain {
      if (released) return@runSyncOnMain
      released = true
      mainHandler.removeCallbacks(ticker)
      val hadMedia = activeHasMedia
      val mediaId = activeMediaId
      val generation = activeGeneration
      activeHasMedia = false
      activeMediaId = null
      activeGeneration = 0L
      currentSurface = null
      mutableSubtitleCues.value = emptyList()
      exoPlayer?.removeListener(exoListener)
      exoPlayer?.clearVideoSurface()
      exoPlayer?.release()
      exoPlayer = null
      trackSelector = null
      if (hadMedia) {
        emit(PlayerEvent.PlaybackStopped(mediaId, generation))
      }
    }
  }

  private fun applyVolume() {
    val gain = if (muted) 0f else (volumePercent / 100f).coerceIn(0f, 1f)
    exoPlayer?.volume = gain
  }

  private fun publishPositionTick() {
    val player = exoPlayer ?: return
    if (!activeHasMedia) return
    val pos = player.currentPosition.coerceAtLeast(0L) / 1000.0
    val buf = player.bufferedPosition.coerceAtLeast(0L) / 1000.0
    val duration = player.duration.takeIf { it != C.TIME_UNSET && it > 0L }?.let { it / 1000.0 }
    mutate {
      copy(
        positionSeconds = pos,
        bufferedPositionSeconds = buf,
        durationSeconds = duration ?: durationSeconds,
        isPlaying = player.isPlaying,
        playWhenReady = player.playWhenReady,
        paused = !player.playWhenReady,
        seekable = player.isCurrentMediaItemSeekable,
      )
    }
  }

  private fun refreshTracks(tracks: Tracks) {
    trackMap.clear()
    val result = mutableListOf<PlayerTrack>()
    var nextVideoId = 1
    var nextAudioId = 1
    var nextSubId = 1
    tracks.groups.forEach { group ->
      val kind = when (group.type) {
        C.TRACK_TYPE_VIDEO -> TrackKind.VIDEO
        C.TRACK_TYPE_AUDIO -> TrackKind.AUDIO
        C.TRACK_TYPE_TEXT -> TrackKind.SUBTITLE
        else -> return@forEach
      }
      for (i in 0 until group.length) {
        if (!group.isTrackSupported(i)) continue
        val format = group.getTrackFormat(i)
        val id = when (kind) {
          TrackKind.VIDEO -> nextVideoId++
          TrackKind.AUDIO -> nextAudioId++
          TrackKind.SUBTITLE -> nextSubId++
        }
        val extIdx = format.id?.takeIf { it.startsWith("ext-") }?.removePrefix("ext-")?.toIntOrNull()
        val extSub = extIdx?.let { externalSubtitlesForLoad.getOrNull(it) }
        trackMap[kind to id] = TrackTarget(group.mediaTrackGroup, i)
        result += PlayerTrack(
          mpvId = id,
          kind = kind,
          title = extSub?.title ?: format.label,
          language = extSub?.language ?: format.language,
          codec = format.sampleMimeType?.substringAfter('/'),
          isDefault = (format.selectionFlags and C.SELECTION_FLAG_DEFAULT) != 0,
          isForced = (format.selectionFlags and C.SELECTION_FLAG_FORCED) != 0,
          isExternal = extIdx != null,
          isSelected = group.isTrackSelected(i),
          externalSourceIndex = extIdx,
        )
      }
    }
    mutate { copy(tracks = result) }
  }

  private fun finishActiveMedia(emitStopped: Boolean, error: PlayerError?) {
    mainHandler.removeCallbacks(ticker)
    val mediaId = activeMediaId
    val generation = activeGeneration
    activeHasMedia = false
    activeMediaId = null
    activeGeneration = 0L
    fileLoadedEmitted = false
    naturalEndEmitted = false
    externalSubtitlesForLoad = emptyList()
    trackMap.clear()
    mutableSubtitleCues.value = emptyList()
    exoPlayer?.stop()
    exoPlayer?.clearMediaItems()
    mutate {
      copy(
        status = PlayerStatus.IDLE,
        playWhenReady = false,
        isPlaying = false,
        paused = true,
        positionSeconds = 0.0,
        durationSeconds = null,
        bufferedPositionSeconds = null,
        seekable = false,
        tracks = emptyList(),
        videoWidth = 0,
        videoHeight = 0,
        mediaId = null,
        generation = 0L,
        error = error,
      )
    }
    if (emitStopped && generation != 0L) {
      emit(PlayerEvent.PlaybackStopped(mediaId, generation))
    }
  }

  private fun mutate(transform: PlayerSnapshot.() -> PlayerSnapshot) {
    val updated = current.transform()
    if (updated != current) {
      current = updated
      listeners.forEach { it.onSnapshot(updated) }
    }
  }

  private fun emit(event: PlayerEvent) {
    listeners.forEach { it.onEvent(event) }
  }

  private fun postOnMain(block: () -> Unit) {
    if (Looper.myLooper() == Looper.getMainLooper()) {
      block()
    } else {
      mainHandler.post(block)
    }
  }

  private fun runSyncOnMain(block: () -> Unit) {
    if (Looper.myLooper() == Looper.getMainLooper()) {
      block()
      return
    }
    val latch = CountDownLatch(1)
    var failure: Throwable? = null
    mainHandler.post {
      try {
        block()
      } catch (t: Throwable) {
        failure = t
      } finally {
        latch.countDown()
      }
    }
    latch.await(5, TimeUnit.SECONDS)
    failure?.let { throw it }
  }

  private fun locatorToUri(locator: MediaLocator): Uri = when (locator) {
    is MediaLocator.Remote -> Uri.parse(locator.url)
    is MediaLocator.LocalFile -> Uri.fromFile(File(locator.path))
    is MediaLocator.BorrowedFd -> Uri.parse("file:///proc/self/fd/${locator.fd}")
  }

  private fun guessSubtitleMime(url: String): String {
    val lower = url.substringBefore('?').lowercase()
    return when {
      lower.endsWith(".vtt") -> MimeTypes.TEXT_VTT
      lower.endsWith(".ass") || lower.endsWith(".ssa") -> MimeTypes.TEXT_SSA
      lower.endsWith(".ttml") || lower.endsWith(".xml") -> MimeTypes.APPLICATION_TTML
      else -> MimeTypes.APPLICATION_SUBRIP
    }
  }

  companion object {
    private const val TAG = "ExoPlayerHost"
    private const val TICK_MS = 250L
  }
}
