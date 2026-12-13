package io.github.hewel.jellypilot.ui

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertTrue
import org.junit.Test

class HeroAtmosphereTest {
  private fun poster(lower: Int, upper: Int = lower): LightHeroAtmosphere {
    val pixels = IntArray(24 * 14) { if (it < 24 * 7) upper else lower }
    val atmosphere = deriveLightHeroAtmosphere(pixels, 24, 14)
    val ink = Color(0xFF0F172A).luminance()
    for (surface in listOf(atmosphere.mist, atmosphere.parchment)) {
      assertTrue((surface.luminance() + 0.05f) / (ink + 0.05f) >= 10f)
    }
    assertTrue(atmosphere.titleShadow.luminance() < 0.02f)
    return atmosphere
  }

  @Test fun warmLowerArtworkOutweighsBlueSky() {
    for (color in listOf(0xFFDA8020, 0xFFC82C18)) {
      val mist = poster(color.toInt(), 0xFF0055FF.toInt()).mist
      assertTrue(mist.red > mist.blue)
    }
  }

  @Test fun coolArtworkKeepsItsHue() {
    for (color in listOf(0xFF009A9A, 0xFF1028EA)) {
      val mist = poster(color.toInt()).mist
      assertTrue(mist.blue > mist.red)
    }
  }

  @Test fun neutralAndExtremePostersLeaveMutedSurfaces() {
    for (color in listOf(0xFF000000, 0xFFFFFFFF, 0xFF818181, 0xFF080000, 0xFFFFFEF6)) {
      val mist = poster(color.toInt()).mist
      assertTrue(maxOf(mist.red, mist.green, mist.blue) - minOf(mist.red, mist.green, mist.blue) < 0.05f)
    }
  }
}
