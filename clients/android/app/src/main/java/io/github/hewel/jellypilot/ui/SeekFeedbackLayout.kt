package io.github.hewel.jellypilot.ui

/** Coordinates are picture-local dp, with the same safe edges as gesture recognition. */
internal fun seekFeedbackPosition(
  anchor: GesturePoint, bounds: GestureBounds, width: Float, height: Float,
  reservedWidth: Float = width, reservedHeight: Float = height,
): GesturePoint {
  // Preserve the side and center chosen for the first-use hint after a downward cancel shrinks it.
  val bottom = gestureFeedbackBottom(bounds, reservedHeight)
  val above = anchor.y - 36
  val below = anchor.y + 36
  val fitsAbove = above - reservedHeight >= bounds.top && above <= bottom
  val fitsBelow = below >= bounds.top && below + reservedHeight <= bottom
  val center = if (fitsAbove || fitsBelow) anchor.x else (bounds.left + bounds.right) / 2
  val left = bounds.left + reservedWidth / 2
  val right = (bounds.right - reservedWidth / 2).coerceAtLeast(left)
  val y = when {
    fitsAbove -> above - height
    fitsBelow -> below
    else -> bounds.top
  }
  return GesturePoint(center.coerceIn(left, right) - width / 2, y)
}

// libmpv composites subtitles into the picture; reserve the lower 64 dp for them.
internal fun gestureFeedbackBottom(bounds: GestureBounds, height: Float): Float =
  (bounds.bottom - 64).coerceAtLeast(bounds.top + height)
