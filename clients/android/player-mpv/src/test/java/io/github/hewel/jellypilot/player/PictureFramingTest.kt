package io.github.hewel.jellypilot.player

import kotlin.math.pow
import org.junit.Assert.*
import org.junit.Test

class PictureFramingTest {
  private class Video {
    var frame = 0
    var pts: Double? = null
    var bars = 18
    var reject = false
    var displayed = 1.0
    val session = PictureFramingSession(readSample = { pixels ->
      frame++
      pixels.fill(0)
      pixels.fill(0x80a0b0 + frame, bars * 256, pixels.size - bars * 256)
      pts ?: frame.toDouble()
    }, writeZoom = { value ->
      if (!reject) displayed = 2.0.pow(value)
      !reject
    }).apply {
      beginMedia("series")
      resize(1568, 713)
      source(16.0 / 9, 0)
    }
    fun start() = repeat(3) { session.sampleIfDue(it * 400L) }
  }

  @Test fun ultrawidePhoneFitsLetterboxedMovieWithoutClippingThenOffersTrueCover() {
    val video = Video()
    with(video.session) {
      video.start()
      val fitWidth = (1568.0 / 713) / (16.0 / 9)
      assertEquals(fitWidth, video.displayed, 0.0001)
      select(PictureMode.FILL)
      assertTrue(video.displayed >= 144.0 / 108)
      assertTrue(video.displayed < 1.36)
      select(PictureMode.SMART)
      assertEquals(fitWidth, video.displayed, 0.0001)
      video.bars = 0
      sampleIfDue(1200)
      assertEquals(1.0, video.displayed, 0.0)
      select(PictureMode.ORIGINAL)
      video.bars = 18
      sampleIfDue(6000)
      assertEquals(4, video.frame)
      assertEquals(1.0, video.displayed, 0.0)
    }
  }

  @Test fun portraitRotationAndSurfaceChangesUseTheDisplayAspectNotTheCodedSize() {
    val video = Video()
    with(video.session) {
      select(PictureMode.FILL)
      resize(1920, 1080)
      assertEquals(1.0, video.displayed, 0.0)
      source(4.0 / 3, 90)
      assertEquals((16.0 / 9) / 0.75, video.displayed, 0.0001)
      resize(900, 1200)
      assertEquals(1.0, video.displayed, 0.0)
    }
  }

  @Test fun cancellingAPinchRestoresTheCropWhileCommittedZoomLastsUntilPresetOrReplacement() {
    val video = Video()
    with(video.session) {
      video.start()
      val fitted = state
      previewZoom(1.4f)
      previewZoom(2.1f)
      finishZoom(commit = false)
      assertEquals(fitted, state)
      previewZoom(2f)
      finishZoom(commit = true)
      sampleIfDue(5000)
      assertEquals(3, video.frame)
      assertEquals(2.0, video.displayed, 0.0)
      select(PictureMode.SMART)
      assertFalse(state.manual)
      assertEquals(1.0, video.displayed, 0.0)
      select(PictureMode.FILL)
      previewZoom(1.8f)
      reset(preserveMode = true)
      finishZoom(commit = false)
      assertEquals(PictureFraming(PictureMode.FILL), state)
      source(16.0 / 9, 0)
      assertEquals((1568.0 / 713) / (16.0 / 9), video.displayed, 0.0001)
      reset(preserveMode = false)
      assertEquals(PictureFraming(), state)
    }
  }

  @Test fun staleFramesDoNotConfirmBarsAndAnUnavailableSampleReleasesTheCrop() {
    val video = Video()
    video.pts = 12.0
    video.start()
    assertEquals(1.0, video.displayed, 0.0)
    video.pts = null
    with(video.session) {
      sampleIfDue(1200)
      sampleIfDue(1600)
      assertTrue(video.displayed > 1.2)
      video.pts = Double.NaN
      sampleIfDue(2000)
      assertEquals(1.0, video.displayed, 0.0)
      sampleIfDue(2750)
      assertEquals(6, video.frame)
    }
  }

  @Test fun nextEpisodeConfirmsThePreviousBarsOnItsFirstMatchingFrameEvenAfterADarkOpening() {
    val video = Video()
    with(video.session) {
      video.start()
      val framed = video.displayed
      assertTrue(framed > 1.2)
      reset(preserveMode = true)
      beginMedia("series")
      source(16.0 / 9, 0)
      video.bars = 72
      sampleIfDue(1000)
      assertEquals(1.0, video.displayed, 0.0)
      video.bars = 18
      sampleIfDue(1100)
      assertEquals(framed, video.displayed, 0.0001)
      video.bars = 0
      sampleIfDue(1200)
      assertEquals(1.0, video.displayed, 0.0)
    }
  }

  @Test fun newPictureOrSessionCannotInheritUnverifiedCropping() {
    for ((group, aspect, depth, preserve) in listOf(
      Case("series", 16.0 / 9, 0), Case("series", 16.0 / 9, 11),
      Case("series", 4.0 / 3, 18), Case("other", 16.0 / 9, 18),
      Case("series", 16.0 / 9, 18, preserve = false),
    )) {
      val video = Video()
      video.start()
      with(video.session) {
        reset(preserveMode = preserve)
        beginMedia(group)
        source(aspect, 0)
        video.bars = depth
        sampleIfDue(1000)
        assertEquals(1.0, video.displayed, 0.0)
        sampleIfDue(1100)
        sampleIfDue(1200)
        assertEquals(depth > 0, video.displayed > 1.0)
      }
    }
  }

  private data class Case(val group: String, val aspect: Double, val bars: Int, val preserve: Boolean = true)

  @Test fun rendererNotReadyAtStartupDoesNotPostponeAcquisitionForSeconds() {
    val video = Video()
    video.pts = Double.NaN
    video.session.sampleIfDue(0)
    video.pts = null
    for (time in 100L..300L step 100L) video.session.sampleIfDue(time)
    assertTrue(video.displayed > 1.2)
  }

  @Test fun pausedStartupRetriesOnlyUntilTheFirstFrameAndStopsOnRetirement() {
    val video = Video()
    video.start()
    with(video.session) {
      reset(preserveMode = true)
      beginMedia("series")
      source(16.0 / 9, 0)
      video.pts = Double.NaN
      sampleIfDue(0)
      val retry = requireNotNull(pendingFirstFrameRetry)
      previewZoom(1.4f)
      assertNull(pendingFirstFrameRetry)
      finishZoom(commit = false)
      video.pts = 0.0
      sampleIfDue(retry)
      assertTrue(video.displayed > 1.2)
      assertNull(pendingFirstFrameRetry)
      video.pts = Double.NaN
      sampleIfDue(500)
      reset(preserveMode = false)
      assertNull(pendingFirstFrameRetry)
      assertEquals(1.0, video.displayed, 0.0)
    }
  }

  @Test fun rejectedZoomDoesNotPublishASelectionThatWasNotApplied() {
    val video = Video()
    video.reject = true
    video.session.select(PictureMode.FILL)
    assertTrue(video.session.state.failed)
    assertEquals(PictureMode.SMART, video.session.state.mode)
    video.reject = false
    video.session.select(PictureMode.FILL)
    assertFalse(video.session.state.failed)
    assertEquals(PictureMode.FILL, video.session.state.mode)
    assertTrue(video.displayed > 1.2)
  }
}
