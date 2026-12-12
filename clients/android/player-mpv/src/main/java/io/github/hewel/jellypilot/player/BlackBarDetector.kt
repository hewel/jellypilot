package io.github.hewel.jellypilot.player

/** Safe insets per side, as fractions of the full source width and height. */
internal data class PictureInsets(val horizontal: Double = 0.0, val vertical: Double = 0.0)

/** Tracks encoded black bars in small, uncropped, display-oriented video frames. */
internal class BlackBarDetector {
  private val horizontal = Axis()
  private val vertical = Axis()
  private val recentFrames = LongArray(RECOVERY_SAMPLES)
  private var recentCount = 0
  private var recentIndex = 0
  private var insets = NO_INSETS
  var confirmingBars = false
    private set

  /** Call serially in playback order with tightly packed 8-bit RGB/BGR; alpha is ignored. */
  fun sample(pixels: IntArray, width: Int, height: Int, hint: PictureInsets? = null): PictureInsets {
    if (horizontal.brightLines.size != width || vertical.brightLines.size != height) reset()
    horizontal.prepare(width)
    vertical.prepare(height)
    val columns = horizontal.brightLines
    val rows = vertical.brightLines
    columns.fill(0)

    var left = width
    var right = -1
    var top = height
    var bottom = -1
    var brightCount = 0
    var fingerprint = 0L
    var index = 0
    for (y in 0 until height) {
      var rowVisible = false
      var rowBrightCount = 0
      for (x in 0 until width) {
        val rgb = pixels[index++] and 0x00ffffff
        fingerprint = (fingerprint xor rgb.toLong()) * 1099511628211L
        // Channel maximum is invariant under RGB/BGR order and preserves saturated overlays.
        val level = maxOf(rgb ushr 16, rgb ushr 8 and 0xff, rgb and 0xff)
        if (level >= VISIBLE_LEVEL) {
          left = minOf(left, x)
          right = maxOf(right, x)
          rowVisible = true
        }
        if (level >= BRIGHT_LEVEL) {
          rowBrightCount++
          columns[x]++
        }
      }
      if (rowVisible) {
        top = minOf(top, y)
        bottom = y
      }
      brightCount += rowBrightCount
      rows[y] = rowBrightCount
    }

    // Sparse lights or a nearly black frame aren't evidence of new bars. A bright caption
    // in such a frame can still require a wider crop; faint noise in a fade cannot.
    val brightScene = brightCount * 12 >= width * height
    val distinct = brightScene && remember(fingerprint)
    val safeX = if (brightScene) minOf(left, width - 1 - right) else horizontal.firstBrightDepth()
    val safeY = if (brightScene) minOf(top, height - 1 - bottom) else vertical.firstBrightDepth()
    val oldX = horizontal.crop
    val oldY = vertical.crop
    horizontal.update(safeX, if (brightScene) horizontal.pairedBarDepth(height) else 0, distinct, hint?.horizontal)
    vertical.update(safeY, if (brightScene) vertical.pairedBarDepth(width) else 0, distinct, hint?.vertical)
    confirmingBars = distinct && (horizontal.confirming || vertical.confirming)
    if (horizontal.crop != oldX || vertical.crop != oldY) {
      insets = PictureInsets(horizontal.crop.toDouble() / width, vertical.crop.toDouble() / height)
    }
    return insets
  }

  val hasBrightFrame: Boolean get() = recentCount != 0

  /** Discard crop and accumulated evidence before sampling a new media load. */
  fun reset() {
    horizontal.reset()
    vertical.reset()
    recentCount = 0
    recentIndex = 0
    confirmingBars = false
    insets = NO_INSETS
  }

  private fun remember(fingerprint: Long): Boolean {
    for (i in 0 until recentCount) {
      if (recentFrames[i] == fingerprint) return false
    }
    recentFrames[recentIndex] = fingerprint
    recentIndex = (recentIndex + 1) % recentFrames.size
    if (recentCount < recentFrames.size) recentCount++
    return true
  }

  private class Axis {
    var brightLines = IntArray(0)
      private set
    var crop = 0
      private set
    private var pendingMin = 0
    private var pendingMax = 0
    private var pendingCount = 0
    private var recovering = false
    val confirming: Boolean get() = !recovering && pendingCount > 0

    fun prepare(size: Int) {
      if (brightLines.size != size) brightLines = IntArray(size)
    }

    fun firstBrightDepth(): Int {
      for (depth in 0 until brightLines.size / 2) {
        if (brightLines[depth] != 0 || brightLines[brightLines.lastIndex - depth] != 0) return depth
      }
      return brightLines.size / 2
    }

    fun pairedBarDepth(lineLength: Int): Int {
      val brightPixels = (lineLength + 4) / 5
      val leading = pictureEdge(brightPixels, reversed = false)
      val trailing = pictureEdge(brightPixels, reversed = true)
      val symmetryTolerance = maxOf(2, brightLines.size / 64)
      if (leading <= 0 || trailing <= 0 || kotlin.math.abs(leading - trailing) > symmetryTolerance) return 0
      return minOf(leading, trailing)
    }

    private fun pictureEdge(brightPixels: Int, reversed: Boolean): Int {
      // A broad boundary on two adjacent lines is stronger evidence than a flare or a glyph.
      for (depth in 0 until brightLines.size / 2) {
        val line = if (reversed) brightLines.lastIndex - depth else depth
        val next = if (reversed) line - 1 else line + 1
        if (brightLines[line] >= brightPixels && brightLines[next] >= brightPixels) return depth
      }
      return -1
    }

    fun update(safeDepth: Int, barDepth: Int, distinct: Boolean, hint: Double?) {
      val safeCrop = (safeDepth - SAFETY_PIXELS).coerceAtLeast(0)
      if (safeCrop < crop) {
        crop = safeCrop
        pendingCount = 0
        recovering = true
      }

      val candidate = minOf(safeCrop, barDepth - SAFETY_PIXELS)
      if (candidate <= crop + JITTER_PIXELS) {
        pendingCount = 0
        return
      }
      if (pendingCount == 0 || maxOf(candidate, pendingMax) - minOf(candidate, pendingMin) > JITTER_PIXELS) {
        pendingMin = candidate
        pendingMax = candidate
        pendingCount = 0
      } else {
        pendingMin = minOf(pendingMin, candidate)
        pendingMax = maxOf(pendingMax, candidate)
      }
      if (!distinct) return
      pendingCount++
      // A previous episode can confirm a new measurement, never override the safe depth
      // of this frame. Dark scenes, asymmetric bars and visible captions still win.
      val requiredSamples = when {
        recovering -> RECOVERY_SAMPLES
        hint != null && kotlin.math.abs(candidate - hint * brightLines.size) <= JITTER_PIXELS -> 1
        else -> INITIAL_SAMPLES
      }
      if (pendingCount >= requiredSamples) {
        crop = pendingMin
        pendingCount = 0
        recovering = false
      }
    }

    fun reset() {
      crop = 0
      pendingCount = 0
      recovering = false
    }
  }

  companion object {
    const val SAFETY_PIXELS = 2
    private val NO_INSETS = PictureInsets()
    private const val VISIBLE_LEVEL = 25
    private const val BRIGHT_LEVEL = 72
    private const val JITTER_PIXELS = 2
    private const val INITIAL_SAMPLES = 3
    private const val RECOVERY_SAMPLES = 12
  }
}
