package io.github.hewel.jellypilot.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BlackBarDetectorTest {
  @Test fun letterboxCropRequiresDistinctBrightFramesAndLeavesPicturePadding() {
    val detector = BlackBarDetector()
    val first = frame(scene = 1, top = 18, bottom = 19)
    val second = frame(scene = 2, top = 18, bottom = 19)
    repeat(5) {
      assertEquals(PictureInsets(), detector.sample(first, WIDTH, HEIGHT))
      assertEquals(PictureInsets(), detector.sample(second, WIDTH, HEIGHT))
    }
    val alphaOnlyChange = IntArray(first.size) { first[it] or (0xff shl 24) }
    assertEquals(PictureInsets(), detector.sample(alphaOnlyChange, WIDTH, HEIGHT))

    // 256x107 active picture in a 256x144 source models a 2.39:1 movie in 16:9.
    val result = detector.sample(frame(scene = 3, top = 18, bottom = 19), WIDTH, HEIGHT)
    assertEquals(0.0, result.horizontal, 0.0)
    assertTrue(result.vertical in 0.10..0.12)
  }

  @Test fun pillarboxWorksWithEitherChannelOrderAndCanCoexistWithLetterbox() {
    val portraitWidth = HEIGHT
    val portraitHeight = WIDTH
    val rgb = BlackBarDetector()
    val bgr = BlackBarDetector()
    for (scene in 1..3) {
      val pixels = frame(scene, left = 24, right = 24, width = portraitWidth, height = portraitHeight)
      val swapped = IntArray(pixels.size) { i ->
        val pixel = pixels[i]
        ((pixel and 0xff) shl 16) or (pixel and 0xff00) or (pixel ushr 16)
      }
      val result = rgb.sample(pixels, portraitWidth, portraitHeight)
      assertEquals(result, bgr.sample(swapped, portraitWidth, portraitHeight))
      if (scene == 3) {
        assertTrue(result.horizontal in 0.14..0.16)
        assertEquals(0.0, result.vertical, 0.0)
      }
    }

    for (scene in 4..6) {
      val pixels = frame(scene, left = 24, right = 24, top = 35, bottom = 35, width = portraitWidth, height = portraitHeight)
      val result = rgb.sample(pixels, portraitWidth, portraitHeight)
      if (scene == 6) {
        assertTrue(result.horizontal in 0.14..0.16)
        assertTrue(result.vertical in 0.12..0.135)
      }
    }
  }

  @Test fun darkFadedSparseAndAsymmetricFramesDoNotMakeNewBars() {
    val detector = BlackBarDetector()
    assertEquals(PictureInsets(), detector.sample(IntArray(WIDTH * HEIGHT), WIDTH, HEIGHT))
    for (scene in 1..4) {
      assertEquals(PictureInsets(), detector.sample(frame(scene, top = 20, bottom = 20, dim = true), WIDTH, HEIGHT))
    }
    for (scene in 5..8) {
      val pixels = IntArray(WIDTH * HEIGHT)
      paint(pixels, 92, 118, 60, 68, 0xffcc00 + scene)
      assertEquals(PictureInsets(), detector.sample(pixels, WIDTH, HEIGHT))
    }
    for (scene in 9..13) {
      assertEquals(PictureInsets(), detector.sample(frame(scene, top = 25, bottom = 4), WIDTH, HEIGHT))
    }
  }

  @Test fun darkTransitionKeepsConfirmedCropAndWiderContentLoosensOnFirstSample() {
    val detector = BlackBarDetector()
    var crop = PictureInsets()
    for (scene in 1..3) {
      crop = detector.sample(frame(scene, left = 24, right = 24, top = 18, bottom = 18), WIDTH, HEIGHT)
    }
    assertTrue(crop.horizontal > 0.07 && crop.vertical > 0.10)
    assertEquals(crop, detector.sample(IntArray(WIDTH * HEIGHT), WIDTH, HEIGHT))
    assertEquals(crop, detector.sample(frame(4, dim = true), WIDTH, HEIGHT))

    val wider = detector.sample(frame(5, left = 24, right = 24), WIDTH, HEIGHT)
    assertEquals(crop.horizontal, wider.horizontal, 0.0)
    assertEquals(0.0, wider.vertical, 0.0)
    assertEquals(PictureInsets(), detector.sample(frame(6), WIDTH, HEIGHT))
  }

  @Test fun subtitleInLowerBarImmediatelyWidensSymmetricallyAndBriefGapsDoNotRezoom() {
    val detector = BlackBarDetector()
    for (scene in 1..3) {
      val result = detector.sample(frame(scene, top = 18, bottom = 18), WIDTH, HEIGHT)
      if (scene == 3) assertTrue(result.vertical > 0.10)
    }

    var protected = PictureInsets()
    for (scene in 4..24) {
      val pixels = frame(scene, top = 18, bottom = 18)
      if (scene % 5 == 4) {
        for (x in 70 until 185 step 9) paint(pixels, x, x + 3, 134, 138, 0xf4f4f4)
      }
      val result = detector.sample(pixels, WIDTH, HEIGHT)
      if (scene == 4) {
        assertTrue(result.vertical in 0.02..0.04)
        protected = result
      } else {
        assertEquals(protected, result)
      }
    }
    for (scene in 25..34) {
      assertEquals(protected, detector.sample(frame(scene, top = 18, bottom = 18), WIDTH, HEIGHT))
    }
    var recovered = protected
    for (scene in 35..44) {
      recovered = detector.sample(frame(scene, top = 18, bottom = 18), WIDTH, HEIGHT)
    }
    assertTrue(recovered.vertical > 0.10)
  }

  @Test fun brightLogoInSideBarIsProtectedEvenInAnOtherwiseDarkScene() {
    val detector = BlackBarDetector()
    for (scene in 1..3) {
      val result = detector.sample(frame(scene, left = 24, right = 24), WIDTH, HEIGHT)
      if (scene == 3) assertTrue(result.horizontal > 0.07)
    }
    val pixels = frame(4, left = 24, right = 24, dim = true)
    paint(pixels, 246, 251, 8, 12, 0x0000c0)
    val result = detector.sample(pixels, WIDTH, HEIGHT)
    assertTrue(result.horizontal in 0.008..0.016)
    assertEquals(0.0, result.vertical, 0.0)
  }

  @Test fun smallBoundaryChangesDoNotJitterAndResetRequiresFreshEvidence() {
    val detector = BlackBarDetector()
    val first = frame(1, top = 18, bottom = 18)
    val second = frame(2, top = 19, bottom = 19)
    val third = frame(3, top = 20, bottom = 20)
    detector.sample(first, WIDTH, HEIGHT)
    detector.sample(second, WIDTH, HEIGHT)
    val crop = detector.sample(third, WIDTH, HEIGHT)
    assertTrue(crop.vertical > 0.10)
    for (scene in 4..25) {
      val depth = 18 + scene % 3
      assertEquals(crop, detector.sample(frame(scene, top = depth, bottom = depth), WIDTH, HEIGHT))
    }

    detector.reset()
    assertEquals(PictureInsets(), detector.sample(first, WIDTH, HEIGHT))
    assertEquals(PictureInsets(), detector.sample(second, WIDTH, HEIGHT))
    assertEquals(crop, detector.sample(third, WIDTH, HEIGHT))
  }

  private fun frame(
    scene: Int,
    left: Int = 0,
    right: Int = 0,
    top: Int = 0,
    bottom: Int = 0,
    width: Int = WIDTH,
    height: Int = HEIGHT,
    dim: Boolean = false,
  ): IntArray = IntArray(width * height) { i ->
    val x = i % width
    val y = i / width
    if (x in left until width - right && y in top until height - bottom) {
      val level = (7 * x + 11 * y + 17 * scene) % 128
      if (dim) (40 + level % 26) shl 8 else ((84 + level) shl 16) or 0x3010
    } else {
      0x111111
    }
  }

  private fun paint(pixels: IntArray, left: Int, right: Int, top: Int, bottom: Int, color: Int) {
    for (y in top until bottom) pixels.fill(color, y * WIDTH + left, y * WIDTH + right)
  }

  private companion object {
    const val WIDTH = 256
    const val HEIGHT = 144
  }
}
