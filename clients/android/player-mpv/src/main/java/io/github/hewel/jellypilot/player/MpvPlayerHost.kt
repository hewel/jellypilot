package io.github.hewel.jellypilot.player

import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import java.io.File
import kotlin.math.abs
import kotlin.math.roundToInt
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * [PlayerHost] backed by one libmpv instance.
 *
 * All commands and native event handling run on a single serialized executor
 * thread, so every mutation of [snapshot] happens in one place and in order.
 * Native listener callbacks (mpv event thread) only enqueue work here; they
 * never touch Kotlin state directly, which keeps the observer lifetime
 * bounded by [release] and avoids locks held across reentrant callbacks.
 *
 * [attachSurface]/[detachSurface]/[release] block the caller until the
 * serialized work (including native surface relinquishment for detach) has
 * completed. Calling them from inside a [Listener] callback runs the work
 * inline instead of deadlocking.
 */
class MpvPlayerHost(context: Context, private val config: PlayerHostConfig) : PlayerHost {

  private val thread = HandlerThread("jellypilot-player").apply { start() }
  private val handler = Handler(thread.looper)
  private val listeners = CopyOnWriteArrayList<PlayerHost.Listener>()

  private val nativeListener = object : MpvJni.NativeListener {
    override fun onPropertyFlag(name: String, value: Int) =
      enqueue { applyFlagProperty(name, value != 0) }

    override fun onPropertyLong(name: String, value: Long) =
      enqueue { applyLongProperty(name, value) }

    override fun onPropertyDouble(name: String, value: Double) =
      enqueue { applyDoubleProperty(name, value) }

    override fun onPropertyString(name: String, value: String) =
      enqueue { applyStringProperty(name, value) }

    override fun onPropertyNone(name: String) =
      enqueue { applyNoneProperty(name) }

    override fun onEvent(eventId: Int) = enqueue { applyEvent(eventId) }

    override fun onStartFile(playlistEntryId: Long) =
      enqueue { applyStartFile(playlistEntryId) }

    override fun onEndFile(playlistEntryId: Long, reason: Int, error: Int) =
      enqueue { applyEndFile(playlistEntryId, reason, error) }

    override fun onLog(prefix: String, level: Int, text: String) = enqueue {
      // The independent panel renderer can fall back without losing picture gain.
      if (!released && level <= 30 && text.contains("JellyPilot picture dim failed")) {
        mutate { copy(pictureBrightnessAvailable = false,
          error = PlayerError.CommandFailed("pictureBrightness", "Video adjustment shader failed")) }
      }
      emit(PlayerEvent.LogMessage(prefix, level, redact(text)))
    }
  }

  @Volatile
  private var handle: Long = 0

  @Volatile
  private var released = false

  /**
   * Latest admission value, published synchronously by [setAdmissionEligible]
   * so commands already queued on the executor observe a revocation that
   * happened after they were posted. The snapshot field lags one executor
   * turn and is only for observers.
   */
  @Volatile
  private var admissionEligible = true

  // A later affirmative intent must not revive an older revoked command.
  private val intentLock = Any()
  private var playRevision = 0L
  private var playIntent = false

  private fun requestPlay(desired: Boolean): Long = synchronized(intentLock) {
    playIntent = desired
    ++playRevision
  }

  private fun revokePlay() = synchronized(intentLock) {
    ++playRevision
    playIntent = false
  }

  private fun shouldPlay(revision: Long): Boolean = synchronized(intentLock) {
    playIntent && revision == playRevision && admissionEligible && !shuttingDown
  }

  @Volatile
  private var shuttingDown = false

  @Volatile
  private var current = PlayerSnapshot()

  // Executor-thread mutable bookkeeping.
  //
  // Load serialization contract: at most one native load is outstanding
  // (`active`) and at most one replacement is queued (`pending`). A pending
  // load is submitted only after the outgoing record's native lifetime has
  // provably ended — its END_FILE was consumed, or teardown proved it never
  // started (see beginTeardown). This keeps every START_FILE/END_FILE pair
  // attributable to exactly one record.
  private var active: LoadRecord? = null
  private var pending: MediaLoad? = null
  private var pendingPlayRevision = 0L

  private var coreIdle = true
  private var pausedForCache = false
  private var eofReached = false
  private var surfaceAttached = false
  private var videoBackdrop: VideoBackdrop? = null
  private val framing = PictureFramingSession(
    readSample = { MpvJni.nativePictureSample(handle, it) },
    writeZoom = { MpvJni.nativeSetPropertyDouble(handle, "video-zoom", it) >= 0 },
  )
  private data class TemporarySpeed(val token: Long, val generation: Long, val original: Double)
  private var temporarySpeed: TemporarySpeed? = null
  private data class SubtitleSizeRequest(val generation: Long, val percent: Int)
  private val subtitleSizeLock = Any()
  private var pendingSubtitleSize: SubtitleSizeRequest? = null
  private var subtitleSizeQueued = false
  // The session preference stays in the snapshot even when native scale is
  // temporarily neutral because there is no eligible track.
  private var nativeSubtitleSizePercent: Int? = null
  private val subtitleTiming = SubtitleTimingSession()
  private data class TimingRequest(val context: SubtitleTimingContext, val tenths: Int, val epoch: Long)
  private val timingRequest = AtomicReference<TimingRequest?>(null)
  // Revocation must also reach commands already queued behind native work.
  private val timingEpoch = AtomicLong()
  private val secrets = mutableSetOf<String>()

  override val snapshot: PlayerSnapshot
    get() = current

  init {
    val latch = CountDownLatch(1)
    var failure: Throwable? = null
    handler.post {
      try {
        handle = MpvJni.nativeCreate(
          context.applicationContext,
          nativeListener,
          config.cacheDir,
          config.tlsCaFile,
        )
        initializePictureBrightness(context.applicationContext)
        val volume = MpvJni.nativeGetPropertyString(handle, "volume")?.toDoubleOrNull()
        if (volume != null && volume.isFinite() && MpvJni.nativeSetPropertyDouble(handle, "volume", volume) >= 0) {
          mutate { copy(volumeAvailable = true, volumePercent = volume.toInt().coerceIn(0, 100)) }
        }
        observeProperties()
      } catch (t: Throwable) {
        released = true
        if (handle != 0L) { MpvJni.nativeDestroy(handle); handle = 0 }
        failure = t
      } finally {
        latch.countDown()
      }
    }
    latch.await()
    failure?.let {
      thread.quitSafely()
      throw it
    }
  }

  // ------------------------------------------------------------------
  // Listener management
  // ------------------------------------------------------------------

  override fun addListener(listener: PlayerHost.Listener) {
    listeners.addIfAbsent(listener)
    listener.onSnapshot(current)
  }

  override fun removeListener(listener: PlayerHost.Listener) {
    listeners.remove(listener)
  }

  // ------------------------------------------------------------------
  // Public commands (any thread)
  // ------------------------------------------------------------------

  override fun setAdmissionEligible(eligible: Boolean) {
    // Publish synchronously: commands queued before this call but executed
    // after it must observe the revocation, not the stale snapshot value.
    admissionEligible = eligible
    if (!eligible) {
      synchronized(subtitleSizeLock) { pendingSubtitleSize = null }
      timingEpoch.incrementAndGet()
      // Losing admission revokes play intent immediately, so a queued
      // play/load or a FILE_LOADED callback cannot resurrect it.
      revokePlay()
    }
    enqueue {
      if (released) return@enqueue
      if (!eligible) {
        restoreTemporarySpeed()
        cancelPictureZoom()
      }
      val wasEligible = current.admissionEligible
      if (!eligible && current.playWhenReady) {
        // Queued starts are revoked synchronously above. Admission-only policy
        // must still describe an already-loaded, non-ending session as playing.
        val ongoingPlayback = !config.pauseWhenIneligible &&
          (current.status == PlayerStatus.READY || current.status == PlayerStatus.BUFFERING) &&
          active?.let { it.fileLoaded && !it.endQueued } == true
        if (!ongoingPlayback) mutate { copy(playWhenReady = false) }
      }
      mutate { copy(admissionEligible = eligible) }
      if (wasEligible && !eligible && config.pauseWhenIneligible) {
        // Strict foreground pause: losing eligibility pauses playback. The
        // write is unconditional because the `pause` property observation can
        // lag a play() issued moments earlier.
        setPaused(true)
      }
    }
  }

  private fun ifReleased(command: String): Boolean {
    if (!released && !shuttingDown) return false
    reject(command, RejectionReason.RELEASED)
    return true
  }

  override fun load(request: MediaLoad) {
    validateLoad(request)
    if (released || shuttingDown) {
      emitLoadRejected(request, RejectionReason.RELEASED)
      return
    }
    // A fresh explicit load asserts play intent from its own request, never
    // from the outgoing snapshot's playWhenReady.
    val revision = requestPlay(!request.startPaused)
    timingEpoch.incrementAndGet()
    enqueue {
      when {
        released || shuttingDown -> emitLoadRejected(request, RejectionReason.RELEASED)
        !admissionEligible -> emitLoadRejected(request, RejectionReason.NOT_ADMITTED)
        else -> acceptLoad(request, revision)
      }
    }
  }

  override fun play() {
    if (ifReleased("play")) return
    val revision = requestPlay(true)
    enqueue {
      when {
        released || shuttingDown -> reject("play", RejectionReason.RELEASED)
        !admissionEligible -> reject("play", RejectionReason.NOT_ADMITTED)
        !shouldPlay(revision) -> Unit
        pending != null -> {
          pendingPlayRevision = revision
          mutate { copy(playWhenReady = true) }
        }
        active == null || active?.endQueued == true -> reject("play", RejectionReason.NOT_READY)
        else -> {
          active?.playRevision = revision
          setPaused(false)
          mutate { copy(playWhenReady = true) }
        }
      }
    }
  }
  override fun pause() {
    if (ifReleased("pause")) return
    revokePlay()
    enqueue {
      if (released) return@enqueue
      restoreTemporarySpeed()
      setPaused(true)
      mutate { copy(playWhenReady = false) }
    }
  }

  /** A business admission can be released only after the queued native resume was revoked and paused. */
  fun pauseAndConfirm(generation: Long): Boolean {
    var acknowledged = false
    runBlocking {
      if (released || current.generation != generation) {
        acknowledged = true
      } else {
        revokePlay()
        val applied = MpvJni.nativeSetPropertyFlag(handle, "pause", true) >= 0
        acknowledged = applied && MpvJni.nativeGetPropertyString(handle, "pause") == "yes"
        if (acknowledged) mutate { copy(paused = true, playWhenReady = false, isPlaying = false) }
      }
    }
    return acknowledged
  }
  override fun seekTo(positionSeconds: Double) {
    if (ifReleased("seek")) return
    enqueue {
      when {
        released -> reject("seek", RejectionReason.RELEASED)
        liveStartedRecord()?.fileLoaded != true || !current.seekable -> reject("seek", RejectionReason.NOT_READY)
        else -> {
          val target = positionSeconds.coerceAtLeast(0.0)
          runCommand("seek", "seek", formatSeconds(target), "absolute+exact")
        }
      }
    }
  }

  override fun stop(preserveSessionSettings: Boolean) {
    if (ifReleased("stop")) return
    revokePlay()
    timingEpoch.incrementAndGet()
    enqueue {
      if (released) return@enqueue
      executeStop(preserveSessionSettings)
    }
  }

  override fun setVolume(percent: Int) {
    if (ifReleased("volume")) return
    enqueue {
      if (released) return@enqueue
      val clamped = percent.coerceIn(0, 100)
      if (MpvJni.nativeSetPropertyDouble(handle, "volume", clamped.toDouble()) < 0) {
        mutate { copy(volumeAvailable = false, error = PlayerError.CommandFailed("volume", "mpv rejected the value")) }
      }
    }
  }

  override fun setMuted(muted: Boolean) {
    if (ifReleased("mute")) return
    enqueue {
      if (released) return@enqueue
      if (MpvJni.nativeSetPropertyFlag(handle, "mute", muted) < 0) {
        mutate { copy(error = PlayerError.CommandFailed("mute", "mpv rejected the value")) }
      }
    }
  }

  override fun setSpeed(speed: Double) {
    if (ifReleased("speed")) return
    enqueue {
      if (released) return@enqueue
      if (liveStartedRecord()?.fileLoaded != true) {
        reject("speed", RejectionReason.NOT_READY)
        return@enqueue
      }
      restoreTemporarySpeed()
      val clamped = speed.coerceIn(0.25, 4.0)
      if (MpvJni.nativeSetPropertyDouble(handle, "speed", clamped) < 0) {
        mutate { copy(error = PlayerError.CommandFailed("speed", "mpv rejected the value")) }
      }
    }
  }

  /** A temporary override is owned by the native media lifetime, independently of Compose disposal. */
  fun beginTemporarySpeed(token: Long, generation: Long) {
    enqueue {
      if (released || !admissionEligible || liveStartedRecord()?.fileLoaded != true ||
        current.generation != generation || !current.isPlaying || current.paused) return@enqueue
      restoreTemporarySpeed()
      val original = MpvJni.nativeGetPropertyString(handle, "speed")?.toDoubleOrNull() ?: return@enqueue
      if (!original.isFinite() || original == 2.0) return@enqueue
      temporarySpeed = TemporarySpeed(token, generation, original)
      if (MpvJni.nativeSetPropertyDouble(handle, "speed", 2.0) < 0) {
        restoreTemporarySpeed()
        mutate { copy(error = PlayerError.CommandFailed("speed", "mpv rejected temporary speed")) }
      }
    }
  }

  fun endTemporarySpeed(token: Long) {
    enqueue { if (!released && temporarySpeed?.token == token) restoreTemporarySpeed() }
  }

  private fun restoreTemporarySpeed() {
    val temporary = temporarySpeed ?: return
    temporarySpeed = null
    if (current.generation != temporary.generation) return
    if (MpvJni.nativeSetPropertyDouble(handle, "speed", temporary.original) < 0) {
      mutate { copy(error = PlayerError.CommandFailed("speed", "Could not restore playback speed")) }
    }
  }

  fun setPictureMode(generation: Long, mode: PictureMode) = changeFraming(generation) { select(mode) }

  fun previewPictureZoom(generation: Long, zoom: Float) = changeFraming(generation) { previewZoom(zoom) }

  fun finishPictureZoom(generation: Long, commit: Boolean) = changeFraming(generation) { finishZoom(commit) }

  private fun changeFraming(generation: Long, change: PictureFramingSession.() -> Unit) = enqueue {
    if (released || shuttingDown || !admissionEligible || current.generation != generation ||
      liveStartedRecord()?.fileLoaded != true) return@enqueue
    framing.change()
    publishFraming()
  }

  private fun cancelPictureZoom() {
    framing.finishZoom(commit = false)
    publishFraming()
  }

  private fun publishFraming() {
    if (current.pictureFraming != framing.state) mutate { copy(pictureFraming = framing.state) }
  }

  private fun refreshVideoGeometry() {
    if (liveStartedRecord()?.fileLoaded != true) return
    val aspect = MpvJni.nativeGetPropertyString(handle, "video-out-params/aspect")?.toDoubleOrNull() ?: return
    val rotation = MpvJni.nativeGetPropertyString(handle, "video-out-params/rotate")?.toIntOrNull() ?: return
    if (!aspect.isFinite() || aspect <= 0.0) return
    framing.source(aspect, rotation)
    publishFraming()
  }

  override fun setPictureBrightness(percent: Int) {
    if (ifReleased("pictureBrightness")) return
    enqueue {
      if (released) return@enqueue
      if (liveStartedRecord()?.fileLoaded != true) {
        reject("pictureBrightness", RejectionReason.NOT_READY)
        return@enqueue
      }
      if (!current.pictureBrightnessAvailable || !writePictureBrightness(percent.coerceIn(20, 100))) {
        mutate { copy(error = PlayerError.CommandFailed("pictureBrightness", "mpv rejected video adjustment")) }
      }
    }
  }

  private fun initializePictureBrightness(context: Context) {
    File(config.cacheDir).mkdirs()
    val shaders = listOf("picture-dim.glsl", "panel-blur.glsl").joinToString(File.pathSeparator) { name ->
      val file = File(config.cacheDir, name)
      context.assets.open("shaders/$name").use { input ->
        file.outputStream().use { output -> input.copyTo(output) }
      }
      file.path
    }
    // Keep native subtitle anchors and video-only gain. gpu-next places the panel
    // filter on either side of the target overlays without changing the track.
    check(MpvJni.nativeSetPropertyString(handle, "blend-subtitles", "no") >= 0)
    check(MpvJni.nativeSetPropertyString(handle, "glsl-shaders", shaders) >= 0)
    check(writePictureBrightness(100)) { "Could not initialize video brightness" }
    mutate { copy(pictureBrightnessAvailable = true) }
  }

  fun setVideoBackdrop(generation: Long, backdrop: VideoBackdrop?) = enqueue {
    if (released || shuttingDown || current.generation != generation || current.status == PlayerStatus.IDLE ||
      videoBackdrop == backdrop) return@enqueue
    if (!writePictureOptions(current.pictureBrightnessPercent, backdrop)) {
      mutate { copy(error = PlayerError.CommandFailed("videoBackdrop", "mpv rejected the video backdrop")) }
    }
  }

  // Setting glsl-shader-opts replaces the entire map. Always submit gain and the
  // current mask together, including while paused or adjusting brightness.
  private fun writePictureOptions(percent: Int, backdrop: VideoBackdrop?): Boolean {
    val options = pictureShaderOptions(percent / 100f, backdrop)
    if (MpvJni.nativeSetPropertyString(handle, "glsl-shader-opts", options) < 0) return false
    videoBackdrop = backdrop
    return true
  }

  private fun writePictureBrightness(percent: Int): Boolean =
    writePictureOptions(percent, videoBackdrop) && readPictureBrightness() == percent

  private fun readPictureBrightness(): Int? {
    val options = MpvJni.nativeGetPropertyString(handle, "glsl-shader-opts") ?: return null
    val gain = options.split(',').firstOrNull { it.startsWith("picture-dim/gain=") }
      ?.substringAfter('=')?.toDoubleOrNull()?.takeIf { it.isFinite() && it in 0.2..1.0 } ?: return null
    val percent = (gain * 100).roundToInt()
    mutate { copy(pictureBrightnessPercent = percent) }
    return percent
  }

  private fun resetPictureSettings() {
    val brightnessReset = writePictureBrightness(100)
    val speedReset = MpvJni.nativeSetPropertyDouble(handle, "speed", 1.0) >= 0
    val speed = MpvJni.nativeGetPropertyString(handle, "speed")?.toDoubleOrNull()
    if (speed != null) mutate { copy(speed = speed) }
    if (!brightnessReset || !speedReset || speed != 1.0) {
      mutate { copy(error = PlayerError.CommandFailed("pictureSettings", "Could not reset playback settings")) }
    }
  }

  override fun selectTrack(kind: TrackKind, mpvId: Int) {
    if (ifReleased("selectTrack")) return
    if (kind == TrackKind.SUBTITLE) timingEpoch.incrementAndGet()
    enqueue {
      when {
        released -> reject("selectTrack", RejectionReason.RELEASED)
        active?.fileLoaded != true -> reject("selectTrack", RejectionReason.NOT_READY)
        else -> {
          val property = when (kind) {
            TrackKind.VIDEO -> "vid"
            TrackKind.AUDIO -> "aid"
            TrackKind.SUBTITLE -> "sid"
          }
          runCommand("selectTrack", "set", property, mpvTrackIdValue(mpvId))
          // Read immediately so rapid A → B → A selections each retire their
          // timing context even if mpv coalesces the property notifications.
          if (kind == TrackKind.SUBTITLE) refreshTracks()
        }
      }
    }
  }

  override fun setSubtitleSize(generation: Long, percent: Int) {
    synchronized(subtitleSizeLock) {
      if (!canSetSubtitleSize(generation)) return
      val stepped = ((percent.coerceIn(50, 200) + 5) / 10) * 10
      val pending = pendingSubtitleSize
      if (pending?.generation == generation && pending.percent == stepped) return
      pendingSubtitleSize = SubtitleSizeRequest(generation, stepped)
      // One posted preview and one in flight at most. The UI never waits for mpv.
      if (!subtitleSizeQueued) {
        subtitleSizeQueued = true
        enqueue(::applySubtitleSizePreview)
      }
    }
  }

  private fun canSetSubtitleSize(generation: Long): Boolean {
    val observed = current
    return !released && !shuttingDown && admissionEligible &&
      observed.generation == generation && observed.subtitleSizeAvailable
  }

  private fun applySubtitleSizePreview() {
    val request = synchronized(subtitleSizeLock) {
      subtitleSizeQueued = false
      pendingSubtitleSize.also { pendingSubtitleSize = null }
    } ?: return
    if (!canSetSubtitleSize(request.generation) || liveStartedRecord()?.fileLoaded != true) return
    val previous = current.subtitleSizePercent
    if (writeSubtitleSize(request.percent)) {
      if (request.percent != previous || current.subtitleSizeFailed) {
        mutate { copy(subtitleSizePercent = request.percent, subtitleSizeFailed = false) }
      }
    } else {
      // A write that succeeded without matching readback may already have
      // changed the renderer. Restore the last confirmed setting if possible.
      val restored = writeSubtitleSize(previous)
      if (!current.subtitleSizeFailed || current.subtitleSizeAvailable != restored) {
        mutate { copy(subtitleSizeAvailable = restored, subtitleSizeFailed = true) }
      }
    }
  }

  private fun writeSubtitleSize(percent: Int): Boolean {
    if (nativeSubtitleSizePercent == percent) return true
    val scale = percent / 100.0
    if (MpvJni.nativeSetPropertyDouble(handle, SUBTITLE_SCALE, scale) < 0) return false
    val observed = MpvJni.nativeGetPropertyString(handle, SUBTITLE_SCALE)?.toDoubleOrNull()
    val confirmed = observed != null && abs(observed - scale) < 0.00001
    nativeSubtitleSizePercent = if (confirmed) percent else null
    return confirmed
  }

  override fun setSubtitleTiming(context: SubtitleTimingContext, offsetTenths: Int): Boolean {
    val state = current.subtitleTiming
    if (released || shuttingDown || !admissionEligible || state.context != context ||
      state.availability != SubtitleTimingAvailability.AVAILABLE || state.pending) return false
    val request = TimingRequest(context, offsetTenths.coerceIn(-100, 100), timingEpoch.get())
    if (!timingRequest.compareAndSet(null, request)) return false
    val posted = handler.post {
      try {
        if (released || shuttingDown || !admissionEligible || timingEpoch.get() != request.epoch ||
          liveStartedRecord()?.fileLoaded != true || !subtitleTiming.begin(context)) {
          subtitleTiming.cancel(context)
          timingRequest.compareAndSet(request, null)
          publishSubtitleTiming()
          reject("subtitleTiming", RejectionReason.CANCELLED)
          return@post
        }
        publishSubtitleTiming()
        if (released || shuttingDown || !admissionEligible || timingEpoch.get() != request.epoch) {
          subtitleTiming.cancel(context)
          timingRequest.compareAndSet(request, null)
          publishSubtitleTiming()
          reject("subtitleTiming", RejectionReason.CANCELLED)
          return@post
        }
        val previous = subtitleTiming.state.offsetTenths
        val applied = try { writeSubtitleTiming(request.tenths) } catch (_: Exception) { false }
        if (!applied) {
          // A rejected/mismatched write must not leave an unacknowledged offset
          // behind. The user continues to see only the last confirmed value.
          try { writeSubtitleTiming(previous) } catch (_: Exception) { }
        }
        subtitleTiming.complete(context, request.tenths, applied)
        timingRequest.compareAndSet(request, null)
        publishSubtitleTiming()
      } finally {
        timingRequest.compareAndSet(request, null)
      }
    }
    if (!posted) timingRequest.compareAndSet(request, null)
    return posted
  }

  private fun writeSubtitleTiming(tenths: Int): Boolean {
    val seconds = tenths / 10.0
    if (MpvJni.nativeSetPropertyDouble(handle, "sub-delay", seconds) < 0) return false
    val observed = MpvJni.nativeGetPropertyString(handle, "sub-delay")?.toDoubleOrNull() ?: return false
    return observed.isFinite() && kotlin.math.abs(observed - seconds) < 0.00001
  }

  private fun publishSubtitleTiming() {
    if (current.subtitleTiming != subtitleTiming.state) mutate { copy(subtitleTiming = this@MpvPlayerHost.subtitleTiming.state) }
  }

  private fun clearSubtitleTiming() {
    subtitleTiming.clear()
    publishSubtitleTiming()
  }

  override fun setSurfaceSize(width: Int, height: Int) {
    if (released) return
    enqueue {
      if (released) return@enqueue
      if (width > 0 && height > 0 &&
        MpvJni.nativeSetPropertyString(handle, "android-surface-size", "${width}x$height") >= 0) {
        framing.resize(width, height)
        publishFraming()
      }
    }
  }

  // ------------------------------------------------------------------
  // Surface and lifecycle (blocking)
  // ------------------------------------------------------------------

  override fun attachSurface(surface: Surface) = runBlocking {
    if (released) return@runBlocking
    MpvJni.nativeAttachSurface(handle, surface)
    surfaceAttached = true
    emit(PlayerEvent.SurfaceAttached)
  }

  override fun detachSurface() = runBlocking {
    if (released || !surfaceAttached) return@runBlocking
    restoreTemporarySpeed()
    cancelPictureZoom()
    // Blocks until the mpv core confirms the VO released the ANativeWindow.
    MpvJni.nativeDetachSurface(handle)
    surfaceAttached = false
    emit(PlayerEvent.SurfaceDetached)
  }

  override fun release() {
    // Revoke play intent before queueing so callbacks already in flight
    // cannot resurrect it while teardown runs.
    shuttingDown = true
    timingEpoch.incrementAndGet()
    revokePlay()
    runBlocking {
      if (released) return@runBlocking
      released = true
      // Native teardown first: only once libmpv provably stopped touching the
      // media may consumers retire its borrowed descriptors.
      MpvJni.nativeDestroy(handle)
      handle = 0
      // The submitted load's terminal event is PlaybackStopped: destroy is the
      // end of its native use. START/END_FILEs queued during teardown are
      // dropped by the released guard in the apply* callbacks.
      active?.let { record ->
        active = null
        emit(PlayerEvent.PlaybackStopped(record.request.mediaId, record.request.generation))
      }
      // A queued replacement never reached mpv.
      pending?.let { emitLoadRejected(it, RejectionReason.RELEASED) }
      pending = null
      clearSubtitleTiming()
      timingRequest.set(null)
      secrets.clear()
      mutate {
        copy(
          status = PlayerStatus.IDLE,
          seekable = false,
          playWhenReady = false,
          isPlaying = false,
          paused = true,
          pictureBrightnessPercent = 100,
          pictureBrightnessAvailable = false,
          pictureFraming = PictureFraming(),
          volumeAvailable = false,
          speed = 1.0,
          tracks = emptyList(),
          subtitleSizePercent = 100,
          subtitleSizeAvailable = false,
          subtitleSizeFailed = false,
          mediaId = null,
          generation = 0,
        )
      }
      thread.quitSafely()
    }
  }

  // ------------------------------------------------------------------
  // Executor internals
  // ------------------------------------------------------------------

  private fun onExecutorThread(): Boolean = Thread.currentThread() === thread

  private fun enqueue(block: () -> Unit) {
    // Posts are rejected once the looper is gone (post-release); callers
    // already gate on `released` for observable behavior. An uncaught
    // exception would kill the HandlerThread and silently drop every later
    // command, so failures surface as a snapshot error instead.
    handler.post {
      try {
        block()
      } catch (t: Throwable) {
        mutate { copy(error = PlayerError.CommandFailed("internal", t.message ?: t.javaClass.name)) }
      }
    }
  }

  /** Runs [block] on the executor and waits for completion; inline on the executor thread. */
  private fun runBlocking(block: () -> Unit) {
    if (onExecutorThread()) {
      block()
      return
    }
    val latch = CountDownLatch(1)
    var failure: Throwable? = null
    val posted = handler.post {
      try {
        block()
      } catch (t: Throwable) {
        failure = t
      } finally {
        latch.countDown()
      }
    }
    // After release() the looper is gone; a rejected post must not hang the caller.
    if (posted) {
      latch.await()
      failure?.let { throw it }
    }
  }

  private fun mutate(transform: PlayerSnapshot.() -> PlayerSnapshot) {
    current = current.transform()
    val snapshot = current
    for (listener in listeners) {
      try {
        listener.onSnapshot(snapshot)
      } catch (t: Throwable) {
        // A misbehaving listener must not kill the executor thread.
        Log.w(TAG, "listener onSnapshot threw", t)
      }
    }
  }

  private fun emit(event: PlayerEvent) {
    for (listener in listeners) {
      try {
        listener.onEvent(event)
      } catch (t: Throwable) {
        Log.w(TAG, "listener onEvent threw", t)
      }
    }
  }

  private fun reject(command: String, reason: RejectionReason) {
    emit(PlayerEvent.CommandRejected(command, reason))
  }

  /**
   * Terminal event for a load that never reached native playback. Also emits
   * the generic [PlayerEvent.CommandRejected] for real refusals so UI
   * surfaces still see them; ordinary cancellation (superseded or stopped
   * before native start) is not a user-visible error.
   */
  private fun emitLoadRejected(request: MediaLoad, reason: RejectionReason) {
    if (reason != RejectionReason.CANCELLED) {
      reject("load", reason)
    }
    emit(PlayerEvent.LoadRejected(request.mediaId, request.generation, reason))
  }

  private fun runCommand(label: String, vararg args: String) {
    val result = MpvJni.nativeCommand(handle, arrayOf(*args))
    if (result < 0) {
      mutate {
        copy(error = PlayerError.CommandFailed(label, "mpv error $result"))
      }
    }
  }

  private fun setPaused(paused: Boolean) {
    if (MpvJni.nativeSetPropertyFlag(handle, "pause", paused) < 0) {
      mutate { copy(error = PlayerError.CommandFailed("pause", "mpv rejected the value")) }
    }
  }

  // ------------------------------------------------------------------
  // Load / stop
  // ------------------------------------------------------------------

  private fun validateLoad(request: MediaLoad) {
    fun check(locator: MediaLocator) {
      when (locator) {
        is MediaLocator.Remote ->
          require(
            locator.url.startsWith("http://") || locator.url.startsWith("https://"),
          ) { "Remote locator requires http(s): ${redactUrl(locator.url)}" }

        is MediaLocator.LocalFile ->
          require(locator.path.startsWith("/")) { "LocalFile requires an absolute path" }

        is MediaLocator.BorrowedFd ->
          require(locator.fd >= 0) { "BorrowedFd requires a valid descriptor" }
      }
    }
    check(request.locator)
    request.externalSubtitles.forEach { check(it.locator) }
    require(request.startPositionSeconds?.let { it.isFinite() && it >= 0.0 } != false) {
      "startPositionSeconds must be a finite non-negative value"
    }
  }

  private fun locatorUrl(locator: MediaLocator): String = when (locator) {
    is MediaLocator.Remote -> locator.url
    is MediaLocator.LocalFile -> locator.path
    is MediaLocator.BorrowedFd -> "fd://${locator.fd}"
  }

  /**
   * One load accepted by mpv, from `loadfile` success until retirement.
   * [entryId] is the `playlist_entry_id` returned by the command reply.
   */
  private class LoadRecord(
    val request: MediaLoad,
    val entryId: Long,
    /** Secret-bearing strings (URLs, header values) to redact while live. */
    val secrets: Set<String>,
    var playRevision: Long,
  ) {
    /** True once mpv emitted START_FILE for [entryId]. */
    var started: Boolean = false

    /** True once mpv reported FILE_LOADED for this record. */
    var fileLoaded: Boolean = false

    /** True once `stop` was issued for this record's teardown. */
    var endQueued: Boolean = false
  }

  /**
   * Accepts [request]: queues it as the pending replacement when a native
   * load is still outstanding, or submits it immediately when the core is
   * idle. A displaced pending load is cancelled — it never reached mpv.
   */
  private fun acceptLoad(request: MediaLoad, revision: Long) {
    restoreTemporarySpeed()
    clearSubtitleTiming()
    if (current.subtitleSizeAvailable) mutate { copy(subtitleSizeAvailable = false) }
    if (active != null) {
      pending?.let { emitLoadRejected(it, RejectionReason.CANCELLED) }
      pending = request
      pendingPlayRevision = revision
      beginTeardown()
    } else {
      submitLoad(request, revision)
    }
  }

  /**
   * Begins ending the active record's native lifetime: issues `stop` (which
   * clears the playlist, so an entry that has not started yet never will),
   * waits on the command barrier, then posts a continuation behind every
   * START_FILE/END_FILE callback the event thread already forwarded.
   *
   * The barrier alone is not teardown: a started file's END_FILE may still be
   * in flight when it returns. The continuation runs strictly after those
   * callbacks, so it observes the record's final started state.
   */
  private fun beginTeardown() {
    val record = active ?: return
    if (record.endQueued) return
    record.endQueued = true
    val stopped = MpvJni.nativeCommand(handle, arrayOf("stop"))
    check(stopped >= 0) { "mpv rejected stop: $stopped" }
    check(MpvJni.nativeBarrier(handle, BARRIER_TIMEOUT_MS)) {
      // Keep this record and its borrowed descriptors alive until END_FILE or
      // destroy. A timeout cannot prove the entry never started.
      "mpv teardown barrier timed out"
    }
    enqueue { finishTeardown(record) }
  }

  /**
   * Runs behind every native event callback queued before the barrier. An
   * accepted entry that still never started can safely retire: `stop` cleared
   * the playlist before it could begin, so no START_FILE/END_FILE will ever
   * arrive for it. A started record waits for its real END_FILE instead.
   */
  private fun finishTeardown(record: LoadRecord) {
    if (released || active !== record) return
    if (!record.started) {
      retireRecord(record, cancelled = true)
      submitPending()
    }
    // Started record: applyEndFile retires it and submits the pending load.
  }

  /** Removes [record] as active and emits its terminal event exactly once. */
  private fun retireRecord(record: LoadRecord, cancelled: Boolean) {
    check(active === record) { "retiring a record that is not active" }
    active = null
    // Clear this load's HTTP credentials; the next submit installs its own.
    MpvJni.nativeSetHttpHeaders(handle, emptyArray())
    rebuildSecrets()
    if (cancelled) {
      emitLoadRejected(record.request, RejectionReason.CANCELLED)
    } else {
      emit(PlayerEvent.PlaybackStopped(record.request.mediaId, record.request.generation))
    }
  }

  /** Submits the queued replacement once no native load is outstanding. */
  private fun submitPending() {
    val request = pending ?: return
    pending = null
    when {
      released || shuttingDown -> emitLoadRejected(request, RejectionReason.RELEASED)
      !admissionEligible -> emitLoadRejected(request, RejectionReason.NOT_ADMITTED)
      else -> submitLoad(request, pendingPlayRevision)
    }
  }

  /**
   * Issues `loadfile` for [request]. Callers guarantee no native load is
   * outstanding, so the file-local `pause` write and the new entry's events
   * cannot interleave with an outgoing file's tail.
   */
  private fun submitLoad(request: MediaLoad, revision: Long) {
    val recordSecrets = collectSecrets(request)
    secrets += recordSecrets

    val headerLines = request.httpHeaders.map { (name, value) -> "$name: $value" }
    if (MpvJni.nativeSetHttpHeaders(handle, headerLines.toTypedArray()) < 0) {
      rebuildSecrets()
      mutate {
        copy(error = PlayerError.LoadFailed(request.mediaId, "mpv rejected HTTP headers"))
      }
      emitLoadRejected(request, RejectionReason.LOAD_FAILED)
      return
    }

    // Desired pause state for the incoming file. `pause` is file-local, so it
    // is set while no file is loaded and applies to the next loadfile. The
    // desired state comes from this request's intent as revoked or reasserted
    // up to this moment — never the outgoing snapshot's playWhenReady.
    val wantPlay = shouldPlay(revision)
    val startPaused = !wantPlay
    MpvJni.nativeSetPropertyFlag(handle, "pause", startPaused)
    // sub-delay is a persistent mpv option; every new media starts at zero,
    // including a continuous episode replacement that keeps player settings.
    MpvJni.nativeSetPropertyDouble(handle, "sub-delay", 0.0)
    val subtitleSizeReset = writeSubtitleSize(100)
    if (videoBackdrop != null) writePictureOptions(current.pictureBrightnessPercent, null)
    framing.beginMedia(request.framingGroup)

    eofReached = false
    pausedForCache = false
    coreIdle = true
    mutate {
      copy(
        status = PlayerStatus.LOADING,
        pictureFraming = framing.state,
        seekable = false,
        playWhenReady = wantPlay,
        isPlaying = false,
        paused = startPaused,
        positionSeconds = 0.0,
        durationSeconds = null,
        bufferedPositionSeconds = null,
        tracks = emptyList(),
        subtitleSizeAvailable = false,
        subtitleSizeFailed = !subtitleSizeReset,
        videoWidth = 0,
        videoHeight = 0,
        mediaId = request.mediaId,
        generation = request.generation,
        error = null,
      )
    }

    val args = mutableListOf("loadfile", locatorUrl(request.locator), "replace", "-1")
    request.startPositionSeconds?.let { args += "start=${formatSeconds(it)}" }
    val entryId = MpvJni.nativeLoadFile(handle, args.toTypedArray())
    if (entryId < 0) {
      rebuildSecrets()
      mutate {
        copy(
          status = PlayerStatus.IDLE,
          seekable = false,
          mediaId = null,
          generation = 0,
          error = PlayerError.LoadFailed(request.mediaId, "loadfile rejected"),
        )
      }
      emitLoadRejected(request, RejectionReason.LOAD_FAILED)
      return
    }
    // The entry is installed. From here it either starts (START_FILE, then
    // exactly one END_FILE) or is cancelled before start by a later stop.
    active = LoadRecord(request, entryId, recordSecrets, revision)
  }

  private fun executeStop(preserveSessionSettings: Boolean) {
    restoreTemporarySpeed()
    clearSubtitleTiming()
    // A queued replacement is cancelled outright; the active load's terminal
    // event is deferred until its native lifetime provably ends.
    pending?.let { emitLoadRejected(it, RejectionReason.CANCELLED) }
    pending = null
    if (!preserveSessionSettings) {
      videoBackdrop = null
      resetPictureSettings()
    }
    beginTeardown()
    val subtitleSizeReset = writeSubtitleSize(100)
    framing.reset(preserveMode = preserveSessionSettings)
    eofReached = false
    pausedForCache = false
    coreIdle = true
    mutate {
      copy(
        status = PlayerStatus.IDLE,
        seekable = false,
        playWhenReady = false,
        isPlaying = false,
        paused = true,
        positionSeconds = 0.0,
        pictureFraming = framing.state,
        durationSeconds = null,
        bufferedPositionSeconds = null,
        tracks = emptyList(),
        subtitleSizePercent = if (preserveSessionSettings) subtitleSizePercent else 100,
        subtitleSizeAvailable = false,
        subtitleSizeFailed = !subtitleSizeReset,
        videoWidth = 0,
        videoHeight = 0,
        mediaId = null,
        generation = 0,
      )
    }
  }

  /** Rebuilds the redaction set from the load that is still live. */
  private fun rebuildSecrets() {
    secrets.clear()
    active?.let { secrets += it.secrets }
  }

  private fun applyFlagProperty(name: String, value: Boolean) {
    if (released) return
    when (name) {
      "pause" -> {
        if (value) restoreTemporarySpeed()
        // Ungated: pause writes issued while a file is still opening (e.g.
        // admission loss during load) must reach the snapshot; FILE_LOADED
        // reconciles desired-vs-actual unconditionally.
        mutate { copy(paused = value) }
        recomputePlaying()
      }
      "paused-for-cache" -> {
        val record = liveStartedRecord() ?: return
        if (value) restoreTemporarySpeed()
        pausedForCache = value
        if (record.fileLoaded && !eofReached) {
          mutate {
            copy(
              status = if (value) PlayerStatus.BUFFERING else PlayerStatus.READY,
            )
          }
        }
        recomputePlaying()
      }
      "core-idle" -> {
        if (value) restoreTemporarySpeed()
        coreIdle = value
        recomputePlaying()
      }
      "idle-active" -> {
        if (value && liveStartedRecord()?.fileLoaded == true) {
          clearSubtitleTiming()
          // mpv went idle without an END_FILE we acted on; reflect the unload
          // in the snapshot. The record stays active: its real END_FILE (or
          // release) still delivers the terminal retirement.
          mutate {
            copy(
              status = PlayerStatus.IDLE,
              seekable = false,
              isPlaying = false,
              tracks = emptyList(),
              subtitleSizeAvailable = false,
              mediaId = null,
              generation = 0,
            )
          }
        }
      }
      "eof-reached" -> {
        if (value && !eofReached && liveStartedRecord()?.fileLoaded == true) {
          restoreTemporarySpeed()
          eofReached = true
          mutate { copy(status = PlayerStatus.ENDED, isPlaying = false) }
          emit(PlayerEvent.NaturalEnd(current.mediaId, current.generation))
        }
      }
      "mute" -> mutate { copy(muted = value) }
      "seekable" -> if (liveStartedRecord()?.fileLoaded == true) mutate { copy(seekable = value) }
      "seeking" -> Unit // position discontinuity is reflected via time-pos
    }
  }

  /** Teardown keeps the native record until END_FILE, after its visible state has already retired. */
  private fun liveStartedRecord(): LoadRecord? = active?.takeIf {
    it.started && !it.endQueued && current.status != PlayerStatus.IDLE &&
      current.generation == it.request.generation && current.mediaId == it.request.mediaId
  }

  private fun applyLongProperty(name: String, value: Long) {
    if (released || liveStartedRecord() == null) return
    when (name) {
      "video-params/w" -> mutate { copy(videoWidth = value.toInt()) }
      "video-params/h" -> mutate { copy(videoHeight = value.toInt()) }
    }
  }

  private fun applyDoubleProperty(name: String, value: Double) {
    if (released) return
    when (name) {
      // File-scoped observations only apply while their file is the live
      // started one; a queued callback from an outgoing file must not
      // decorate the replacement's state.
      "time-pos" -> if (liveStartedRecord() != null) {
        mutate { copy(positionSeconds = value.coerceAtLeast(0.0)) }
        if (current.isPlaying) samplePicture()
      }
      "duration" -> if (liveStartedRecord() != null) {
        mutate {
          copy(durationSeconds = if (value.isFinite() && value >= 0.0) value else null)
        }
      }
      "demuxer-cache-duration" -> if (liveStartedRecord() != null) {
        mutate {
          copy(
            bufferedPositionSeconds =
              if (value.isFinite() && value >= 0.0) positionSeconds + value else null,
          )
        }
      }
      "volume" -> mutate { copy(volumePercent = value.toInt().coerceIn(0, 100)) }
      "speed" -> mutate { copy(speed = value) }
    }
  }

  private fun applyStringProperty(name: String, value: String) = Unit

  private fun applyNoneProperty(name: String) {
    if (released) return
    if (name == "glsl-shader-opts") {
      readPictureBrightness()
      return
    }
    if (liveStartedRecord() == null) return
    when (name) {
      "track-list", "aid", "vid", "sid" -> refreshTracks()
    }
  }

  private fun applyStartFile(playlistEntryId: Long) {
    if (released) return
    // START_FILE carries the entry id returned by loadfile; a callback for an
    // entry that is no longer the active record is stale and ignored.
    if (active?.entryId == playlistEntryId) {
      active?.started = true
    }
  }

  private fun samplePicture() {
    if (!surfaceAttached || !admissionEligible || shuttingDown) return
    val record = liveStartedRecord() ?: return
    if (!record.fileLoaded || current.status == PlayerStatus.ENDED) return
    val now = SystemClock.uptimeMillis()
    framing.sampleIfDue(now)
    publishFraming()
    if (current.isPlaying) return
    val retryAt = framing.pendingFirstFrameRetry?.takeIf { it > now } ?: return
    handler.postAtTime({
      if (active === record && framing.pendingFirstFrameRetry == retryAt && !current.isPlaying) samplePicture()
    }, retryAt)
  }

  private fun applyEvent(eventId: Int) {
    if (released) return
    when (eventId) {
      MPV_EVENT_FILE_LOADED -> {
        // FILE_LOADED carries no entry id; under the serialized load contract
        // it belongs to the live started record. A queued callback from a
        // file that already ended finds no started record and is dropped, so
        // it can neither decorate new state nor attach new subtitles.
        val record = liveStartedRecord() ?: return
        record.fileLoaded = true
        // Reconcile desired-vs-actual pause. Play intent parked while loading
        // only unpause when admission still holds; an explicit pause or an
        // admission loss during loading must not be undone here. The write is
        // unconditional because the `pause` property observation can lag.
        val wantPlay = shouldPlay(record.playRevision)
        setPaused(!wantPlay)
        // External subtitles are added once the file is open so they bind to
        // this file, not the outgoing one.
        record.request.externalSubtitles.forEachIndexed { index, sub ->
          val args = mutableListOf("sub-add", locatorUrl(sub.locator))
          args += if (index == 0) "select" else "auto"
          sub.title?.let { args += it }
          if (sub.title != null && sub.language != null) {
            args += sub.language
          }
          MpvJni.nativeCommand(handle, args.toTypedArray())
        }
        mutate { copy(status = PlayerStatus.READY, playWhenReady = wantPlay,
          seekable = MpvJni.nativeGetPropertyString(handle, "seekable") == "yes") }
        emit(PlayerEvent.FileLoaded(current.mediaId, current.generation))
        refreshTracks()
        refreshVideoGeometry()
      }
      MPV_EVENT_VIDEO_RECONFIG -> refreshVideoGeometry()
      MPV_EVENT_PLAYBACK_RESTART -> {
        // The first decoded frame may already be visible during paused track setup.
        refreshVideoGeometry()
        samplePicture()
      }
    }
  }

  private fun applyEndFile(playlistEntryId: Long, reason: Int, error: Int) {
    if (released) return
    // END_FILE carries the entry id of the file that actually played; only
    // the active record can match. A stray or superseded id is ignored.
    val record = active?.takeIf { it.entryId == playlistEntryId } ?: return
    restoreTemporarySpeed()
    val mediaId = record.request.mediaId
    val generation = record.request.generation
    pausedForCache = false
    coreIdle = true

    // Only touch the visible state when the retired load still owns it; a
    // superseded load's END_FILE must not clobber the replacement's snapshot.
    if (current.status != PlayerStatus.IDLE &&
      current.generation == generation && current.mediaId == mediaId) {
      clearSubtitleTiming()
      if (reason == END_FILE_REASON_ERROR) {
        mutate {
          copy(
            status = PlayerStatus.IDLE,
            seekable = false,
            isPlaying = false,
            paused = true,
            tracks = emptyList(),
            subtitleSizeAvailable = false,
            error = if (record.fileLoaded) PlayerError.PlaybackFailed(mediaId, "mpv error $error")
              else PlayerError.LoadFailed(mediaId, "mpv error $error"),
          )
        }
      } else {
        mutate {
          copy(
            status = PlayerStatus.IDLE,
            seekable = false,
            isPlaying = false,
            paused = true,
            tracks = emptyList(),
            subtitleSizeAvailable = false,
          )
        }
      }
    }
    retireRecord(record, cancelled = false)
    // The outgoing native lifetime has ended; a queued replacement may now
    // be submitted.
    submitPending()
  }

  private fun recomputePlaying() {
    val playing = liveStartedRecord()?.fileLoaded == true && !current.paused && !coreIdle && !pausedForCache &&
      (current.status == PlayerStatus.READY || current.status == PlayerStatus.BUFFERING)
    if (playing != current.isPlaying) {
      mutate { copy(isPlaying = playing) }
    }
  }

  private fun refreshTracks() {
    if (liveStartedRecord()?.fileLoaded != true) return
    val count = MpvJni.nativeGetPropertyString(handle, "track-list/count")?.toIntOrNull() ?: return
    val tracks = buildList {
      for (i in 0 until count) {
        val type = MpvJni.nativeGetPropertyString(handle, "track-list/$i/type") ?: continue
        val kind = when (type) {
          "video" -> TrackKind.VIDEO
          "audio" -> TrackKind.AUDIO
          "sub" -> TrackKind.SUBTITLE
          else -> continue
        }
        val id = MpvJni.nativeGetPropertyString(handle, "track-list/$i/id")?.toIntOrNull()
          ?: continue
        val externalSource = MpvJni.nativeGetPropertyString(handle, "track-list/$i/external-filename")
        val externalIndex = externalSource?.let { source ->
          active?.request?.externalSubtitles?.indexOfFirst { locatorUrl(it.locator) == source }?.takeIf { it >= 0 }
        }
        add(
          PlayerTrack(
            mpvId = id,
            kind = kind,
            title = MpvJni.nativeGetPropertyString(handle, "track-list/$i/title")?.let(::redact),
            language = MpvJni.nativeGetPropertyString(handle, "track-list/$i/lang"),
            codec = MpvJni.nativeGetPropertyString(handle, "track-list/$i/codec"),
            isDefault = MpvJni.nativeGetPropertyString(handle, "track-list/$i/default") == "yes",
            isForced = MpvJni.nativeGetPropertyString(handle, "track-list/$i/forced") == "yes",
            isExternal = MpvJni.nativeGetPropertyString(handle, "track-list/$i/external") == "yes",
            isSelected = MpvJni.nativeGetPropertyString(handle, "track-list/$i/selected") == "yes",
            externalSourceIndex = externalIndex,
          ),
        )
      }
    }
    val selectedCodec = tracks.firstOrNull { it.kind == TrackKind.SUBTITLE && it.isSelected }?.codec
    val sizeSupported = selectedCodec != null && selectedCodec !in NON_TEXT_SUBTITLE_CODECS
    val sizeReady = writeSubtitleSize(if (sizeSupported) current.subtitleSizePercent else 100)
    val sizeAvailable = sizeSupported && sizeReady
    val sizeFailed = !sizeReady || (sizeAvailable && current.subtitleSizeAvailable && current.subtitleSizeFailed)
    if (tracks != current.tracks || sizeAvailable != current.subtitleSizeAvailable ||
      sizeFailed != current.subtitleSizeFailed) {
      mutate { copy(tracks = tracks, subtitleSizeAvailable = sizeAvailable, subtitleSizeFailed = sizeFailed) }
    }
    subtitleTiming.select(current.generation, tracks, ::writeSubtitleTiming)
    publishSubtitleTiming()
  }

  // ------------------------------------------------------------------
  // Redaction
  // ------------------------------------------------------------------

  /**
   * Removes every collected secret (media URLs, header values) plus URL
   * userinfo and common token query parameters from text leaving the host.
   */
  private fun redact(text: String): String {
    var result = text
    for (secret in secrets) {
      if (secret.isNotEmpty()) {
        result = result.replace(secret, REDACTED)
      }
    }
    result = USERINFO_REGEX.replace(result, "$1$2")
    result = TOKEN_QUERY_REGEX.replace(result, "$1=<redacted>")
    return result
  }

  private fun redactUrl(url: String): String =
    USERINFO_REGEX.replace(url, "$1$2")

  private fun observeProperties() {
    val flag = MPV_FORMAT_FLAG
    val int64 = MPV_FORMAT_INT64
    val double = MPV_FORMAT_DOUBLE
    val none = MPV_FORMAT_NONE
    MpvJni.nativeObserveProperty(handle, "pause", flag)
    MpvJni.nativeObserveProperty(handle, "paused-for-cache", flag)
    MpvJni.nativeObserveProperty(handle, "core-idle", flag)
    MpvJni.nativeObserveProperty(handle, "idle-active", flag)
    MpvJni.nativeObserveProperty(handle, "eof-reached", flag)
    MpvJni.nativeObserveProperty(handle, "mute", flag)
    MpvJni.nativeObserveProperty(handle, "seeking", flag)
    MpvJni.nativeObserveProperty(handle, "seekable", flag)
    MpvJni.nativeObserveProperty(handle, "time-pos", double)
    MpvJni.nativeObserveProperty(handle, "duration", double)
    MpvJni.nativeObserveProperty(handle, "demuxer-cache-duration", double)
    MpvJni.nativeObserveProperty(handle, "volume", double)
    MpvJni.nativeObserveProperty(handle, "speed", double)
    MpvJni.nativeObserveProperty(handle, "glsl-shader-opts", none)
    MpvJni.nativeObserveProperty(handle, "track-list", none)
    MpvJni.nativeObserveProperty(handle, "video-params/w", int64)
    MpvJni.nativeObserveProperty(handle, "video-params/h", int64)
    MpvJni.nativeObserveProperty(handle, "aid", none)
    MpvJni.nativeObserveProperty(handle, "vid", none)
    MpvJni.nativeObserveProperty(handle, "sid", none)
  }

  private fun formatSeconds(value: Double): String =
    if (value == value.toLong().toDouble()) value.toLong().toString() else value.toString()

  private companion object {
    const val TAG = "MpvPlayerHost"
    const val BARRIER_TIMEOUT_MS = 5000
    const val REDACTED = "<redacted>"
    const val SUBTITLE_SCALE = "sub-scale"
    // mpv's sd_lavc scales bitmap rectangles around their centers, potentially
    // clipping image-based overlays; this control adjusts text size only.
    val NON_TEXT_SUBTITLE_CODECS = setOf(
      "arib_caption", "dvb_subtitle", "dvb_teletext", "dvd_subtitle",
      "hdmv_pgs_subtitle", "null", "pgs", "vobsub", "xsub",
    )

    const val MPV_FORMAT_NONE = 0
    const val MPV_FORMAT_FLAG = 3
    const val MPV_FORMAT_INT64 = 4
    const val MPV_FORMAT_DOUBLE = 5

    const val MPV_EVENT_FILE_LOADED = 8
    const val MPV_EVENT_VIDEO_RECONFIG = 17
    const val MPV_EVENT_PLAYBACK_RESTART = 21

    const val END_FILE_REASON_ERROR = 4

    // scheme://user:pass@host -> scheme://host
    val USERINFO_REGEX = Regex("""([a-zA-Z][a-zA-Z0-9+.-]*://)[^/@\s]+@""")

    // ?api_key=… / &token=… -> ?api_key=<redacted>
    val TOKEN_QUERY_REGEX = Regex(
      """(?i)([?&](?:api_key|apikey|access_token|token|auth|sig|signature|key|credential|password|pwd|secret)=)[^&\s]*""",
    )
  }
}

private const val DISC_SLOTS = 5

internal fun pictureShaderOptions(gain: Float, backdrop: VideoBackdrop?): String = buildString {
  // Appending floats directly uses locale-independent decimal points.
  append("picture-dim/gain=").append(gain)
  // mpv resets omitted parameters to their shader defaults, including OFF.
  if (backdrop == null || !backdrop.isActive) return@buildString

  append(",panel-blur/jp_panel_mode=").append(if (backdrop.previewSubtitles) "PREVIEW" else "PANEL")
  append(",panel-blur/side_fade=").append(backdrop.side)
  append(",panel-blur/blur_px=").append(backdrop.radius.coerceAtLeast(1f))
  var slot = 0
  for (disc in backdrop.discs) {
    if (!disc.isActive) continue
    append(",panel-blur/disc").append(slot).append("_x=").append(disc.centerX)
    append(",panel-blur/disc").append(slot).append("_y=").append(disc.centerY)
    append(",panel-blur/disc").append(slot).append("_r=").append(disc.radius)
    if (++slot == DISC_SLOTS) break
  }
  for (i in slot until DISC_SLOTS) append(",panel-blur/disc").append(i).append("_r=0")
}

/** Collects the secret-bearing strings of [request] for log redaction. */
private fun collectSecrets(request: MediaLoad): Set<String> {
  val secrets = mutableSetOf<String>()
  fun add(locator: MediaLocator) {
    if (locator is MediaLocator.Remote) secrets += locator.url
  }
  add(request.locator)
  request.externalSubtitles.forEach { add(it.locator) }
  secrets += request.httpHeaders.values
  return secrets
}
