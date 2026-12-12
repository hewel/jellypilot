package io.github.hewel.jellypilot.player

import kotlin.math.log2

/** Presets preserve the display aspect ratio. Only FILL deliberately crops visible content. */
enum class PictureMode { ORIGINAL, SMART, FILL }

/** [zoom] is relative to fitting the complete video. Choosing a preset clears a manual pinch. */
data class PictureFraming(
  val mode: PictureMode = PictureMode.SMART,
  val zoom: Float = 1f,
  val manual: Boolean = false,
  val failed: Boolean = false,
)

/** Owned by the player executor. The sample is always taken before the output zoom, even on rechecks. */
internal class PictureFramingSession(
  private val readSample: (IntArray) -> Double,
  private val writeZoom: (Double) -> Boolean,
) {
  var state = PictureFraming()
    private set
  private var beforePinch: PictureFraming? = null
  private var surfaceAspect = 0.0
  private var videoAspect = 0.0
  private val detector = BlackBarDetector()
  private var insets = PictureInsets()
  private var group: String? = null
  private var hint: PictureInsets? = null
  private var hintAspect = 0.0
  private var misses = 0
  private var nextSampleMs = 0L
  private var lastPts = Double.NaN
  private var samples = 0
  private val pixels by lazy(LazyThreadSafetyMode.NONE) { IntArray(SAMPLE_WIDTH * SAMPLE_HEIGHT) }

  fun beginMedia(framingGroup: String?) {
    reset(preserveMode = true)
    if (framingGroup == null || framingGroup != group) hint = null
    group = framingGroup
  }

  fun reset(preserveMode: Boolean) {
    if (!preserveMode) {
      group = null
      hint = null
    } else if (videoAspect != 0.0) {
      hint = insets.takeIf { group != null && !state.manual && (it.horizontal > 0 || it.vertical > 0) }
      hintAspect = videoAspect
    }
    beforePinch = null
    videoAspect = 0.0
    clearSamples()
    applyPreset(if (preserveMode) state.mode else PictureMode.SMART)
  }

  fun resize(width: Int, height: Int) {
    surfaceAspect = width.toDouble() / height
    if (!state.manual) applyPreset(state.mode)
  }

  fun source(aspect: Double, rotation: Int) {
    val oriented = if (rotation % 180 == 0) aspect else 1.0 / aspect
    if (videoAspect == oriented) return
    if (oriented != hintAspect) hint = null
    videoAspect = oriented
    clearSamples()
    if (!state.manual) applyPreset(state.mode)
  }

  fun select(mode: PictureMode) {
    beforePinch = null
    // Don't reuse a crop after an interval when the picture was not being monitored.
    if (state.manual || mode == PictureMode.ORIGINAL) {
      hint = null
      clearSamples()
    }
    applyPreset(mode)
  }

  fun previewZoom(zoom: Float) {
    if (!zoom.isFinite()) return
    if (beforePinch == null) beforePinch = state
    apply(PictureFraming(state.mode, zoom.coerceIn(1f, maxOf(4f, state.zoom)), manual = true))
  }

  fun finishZoom(commit: Boolean) {
    val previous = beforePinch ?: return
    beforePinch = null
    if (!commit) {
      if (previous.manual) apply(previous) else applyPreset(previous.mode)
    }
  }

  private fun clearSamples() {
    detector.reset()
    insets = PictureInsets()
    lastPts = Double.NaN
    samples = 0
    misses = 0
    nextSampleMs = 0L
  }

  // A paused first frame has no advancing time-pos to drive a retry.
  val pendingFirstFrameRetry: Long?
    get() = nextSampleMs.takeIf { !state.manual && samples == 0 && misses in 1..3 }

  fun sampleIfDue(nowMs: Long) {
    if (state.manual || state.mode == PictureMode.ORIGINAL || videoAspect == 0.0 || surfaceAspect == 0.0 ||
      nowMs < nextSampleMs) return
    val pts = readSample(pixels)
    if (!pts.isFinite()) {
      val starting = samples < 5
      if (samples > 0) {
        clearSamples()
        applyPreset(state.mode)
      }
      // The first playback clock tick can precede the first usable GPU frame.
      nextSampleMs = nowMs + if (starting && ++misses <= 3) 80L else 3_000L
      return
    }
    misses = 0
    val fresh = pts != lastPts
    if (fresh) {
      lastPts = pts
      val detected = detector.sample(pixels, SAMPLE_WIDTH, SAMPLE_HEIGHT, hint)
      if (detector.hasBrightFrame) hint = null
      if (insets != detected) {
        insets = detected
        applyPreset(state.mode)
      }
    }
    // Bound the startup burst even for repeated frames. Reacquire promptly after a dark intro.
    samples++
    nextSampleMs = nowMs + when {
      samples < 5 || fresh && detector.confirmingBars -> 80L
      samples < 12 || !detector.hasBrightFrame -> 300L
      state.zoom > 1f -> 750L
      else -> 2_000L
    }
  }

  private fun applyPreset(mode: PictureMode) {
    if (mode == PictureMode.ORIGINAL || surfaceAspect == 0.0 || videoAspect == 0.0) {
      apply(PictureFraming(mode))
      return
    }
    // Each factor is the zoom needed to reach one pair of screen edges from mpv's fit.
    // Use display aspect (pixel aspect and rotation included), not the decoded pixel dimensions.
    fun span(inset: Double, size: Int): Double {
      // Fill can discard the detector's safety rim and half a sample of rounding.
      val edge = if (mode == PictureMode.FILL && inset > 0) inset + (BlackBarDetector.SAFETY_PIXELS + 0.5) / size else inset
      return 1.0 - 2 * edge
    }
    val width = maxOf(1.0, surfaceAspect / videoAspect) / span(insets.horizontal, SAMPLE_WIDTH)
    val height = maxOf(1.0, videoAspect / surfaceAspect) / span(insets.vertical, SAMPLE_HEIGHT)
    val zoom = if (mode == PictureMode.FILL) maxOf(width, height) else minOf(width, height)
    apply(PictureFraming(mode, zoom.toFloat()))
  }

  private fun apply(request: PictureFraming) {
    state = if (request.zoom == state.zoom || writeZoom(log2(request.zoom.toDouble()))) request
      else state.copy(failed = true)
  }

  private companion object {
    // Fixed GPU readback dimensions in the Android gpu-next patch. Not the presentation aspect.
    const val SAMPLE_WIDTH = 256
    const val SAMPLE_HEIGHT = 144
  }
}
