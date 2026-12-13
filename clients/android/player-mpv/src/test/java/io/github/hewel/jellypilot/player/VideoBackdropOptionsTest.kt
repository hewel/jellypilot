package io.github.hewel.jellypilot.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class VideoBackdropOptionsTest {
  private fun options(backdrop: VideoBackdrop) = pictureShaderOptions(0.6f, backdrop)
    .split(',').associate { it.substringBefore('=') to it.substringAfter('=') }

  @Test fun cleanPlaybackOnlySetsGain() {
    val inactive = listOf(-1f, 0f, 0.5f).map { BackdropDisc(10f, 20f, it) }
    for (backdrop in listOf(null, VideoBackdrop(radius = 12f), VideoBackdrop(radius = 12f, discs = inactive))) {
      assertEquals("picture-dim/gain=0.6", pictureShaderOptions(0.6f, backdrop))
    }
  }

  @Test fun discOnlyBackdropClearsUnusedSlots() {
    val discs = listOf(BackdropDisc(10.5f, 32f, 24f), BackdropDisc(90f, 32f, 32f))
    val values = options(VideoBackdrop(radius = 12f, discs = discs))
    assertEquals("0.6", values["picture-dim/gain"])
    assertEquals("PANEL", values["panel-blur/jp_panel_mode"])
    assertEquals("0", values["panel-blur/side_fade"])
    assertEquals("12.0", values["panel-blur/blur_px"])
    assertEquals("10.5", values["panel-blur/disc0_x"])
    assertEquals("32.0", values["panel-blur/disc0_y"])
    assertEquals("24.0", values["panel-blur/disc0_r"])
    assertEquals("90.0", values["panel-blur/disc1_x"])
    assertEquals("32.0", values["panel-blur/disc1_r"])
    for (i in 2..4) assertEquals("0", values["panel-blur/disc${i}_r"])
  }

  @Test fun landscapePanelsKeepDirectionAndSubtitleModeAndClearAllDiscs() {
    for ((side, mode) in listOf(-1200 to "PANEL", 1200 to "PREVIEW")) {
      val values = options(VideoBackdrop(side, 48f, previewSubtitles = mode == "PREVIEW"))
      assertEquals(mode, values["panel-blur/jp_panel_mode"])
      assertEquals(side.toString(), values["panel-blur/side_fade"])
      assertEquals("48.0", values["panel-blur/blur_px"])
      for (i in 0..4) assertEquals("0", values["panel-blur/disc${i}_r"])
    }
  }

  @Test fun onlyFirstFiveActiveDiscsAreSentAndBlurHasAMinimum() {
    val discs = listOf(-1f, 1f, 0f, 2f, 0.5f, 3f, 4f, 5f, 6f).map { BackdropDisc(20f, 30f, it) }
    val values = options(VideoBackdrop(radius = 0f, discs = discs))
    assertEquals("1.0", values["panel-blur/blur_px"])
    for (i in 0..4) assertEquals((i + 1).toFloat().toString(), values["panel-blur/disc${i}_r"])
    assertFalse(values.keys.any { it.startsWith("panel-blur/disc5_") })
  }
}
