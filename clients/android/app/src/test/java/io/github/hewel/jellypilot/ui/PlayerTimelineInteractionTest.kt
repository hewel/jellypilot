package io.github.hewel.jellypilot.ui

import android.app.Application
import android.graphics.Insets
import android.view.WindowInsets as PlatformInsets
import android.view.View
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.PlayerSnapshot
import io.github.hewel.jellypilot.player.PlayerStatus
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w844dp-h390dp")
class PlayerTimelineInteractionTest {
  @get:Rule val compose = createComposeRule()
  private val seekLabel get() = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.seek)

  @Test fun asymmetricCutoutsDoNotInsetOrShiftThePlayerInEitherOrientation() {
    lateinit var view: View
    lateinit var safe: WindowInsets
    lateinit var density: Density
    val snapshot = PlayerSnapshot(status = PlayerStatus.READY, paused = true, seekable = true,
      durationSeconds = 7200.0, positionSeconds = 30.0)
    compose.setContent {
      MaterialTheme {
        view = LocalView.current
        safe = WindowInsets.safeDrawing
        density = LocalDensity.current
        Box(Modifier.size(844.dp, 390.dp).testTag("video")) {
          PlayerFullControls(snapshot, null, true, {}, {}, {}, {}, {}) {}
        }
      }
    }
    val play = InstrumentationRegistry.getInstrumentation().targetContext.getString(R.string.play)
    val bottom = compose.onNodeWithTag("phone-player-bottom-chrome")
    val original = bottom.getUnclippedBoundsInRoot()
    for ((left, right) in listOf(84 to 0, 0 to 84, 84 to 32, 0 to 0)) {
      compose.runOnIdle {
        val cutout = PlatformInsets.Type.displayCutout()
        view.dispatchApplyWindowInsets(PlatformInsets.Builder()
          .setInsets(cutout, Insets.of(left, 0, right, 0))
          .setVisible(cutout, true).build())
        assertEquals(left, safe.getLeft(density, LayoutDirection.Ltr))
        assertEquals(right, safe.getRight(density, LayoutDirection.Ltr))
      }
      assertEquals(original, bottom.getUnclippedBoundsInRoot())
      val screen = compose.onNodeWithTag("video").getUnclippedBoundsInRoot()
      for (label in listOf(play, seekLabel)) {
        val control = compose.onNodeWithContentDescription(label).getUnclippedBoundsInRoot()
        assertEquals(label, (screen.left + screen.right).value, (control.left + control.right).value, 1f)
      }
    }
  }

  @Test fun thumbCenterFollowsTheRailAcrossItsWholeRange() {
    val snapshot = mutableStateOf(PlayerSnapshot(status = PlayerStatus.READY, seekable = true, durationSeconds = 100.0))
    compose.setContent {
      MaterialTheme {
        Column(Modifier.width(501.dp)) { PlayerTimeline(snapshot.value, true, {}, {}) }
      }
    }
    compose.onNodeWithContentDescription(seekLabel).assertHeightIsAtLeast(48.dp)
    for (position in listOf(0.0, 30.88, 50.0, 100.0)) {
      compose.runOnIdle { snapshot.value = snapshot.value.copy(positionSeconds = position) }
      val rail = compose.onNodeWithTag("player-slider-track", true).fetchSemanticsNode().boundsInRoot
      val thumb = compose.onNodeWithTag("player-slider-thumb", true).fetchSemanticsNode().boundsInRoot
      assertEquals(rail.center.y, thumb.center.y, 0.51f)
      assertEquals(rail.left + rail.width * position.toFloat() / 100f, thumb.center.x, 1f)
    }
  }

  @Test fun playbackUpdatesCannotOverrideAnActiveDragAndReleaseSeeksOnce() {
    val snapshot = mutableStateOf(PlayerSnapshot(status = PlayerStatus.READY, seekable = true, durationSeconds = 100.0, positionSeconds = 10.0))
    val seeks = mutableListOf<Double>()
    var dragging = false
    compose.setContent {
      MaterialTheme { Column(Modifier.width(500.dp)) { PlayerTimeline(snapshot.value, true, { dragging = it }, { seeks += it }) } }
    }
    val slider = compose.onNodeWithContentDescription(seekLabel)
    slider.performTouchInput { down(center); moveTo(centerRight - androidx.compose.ui.geometry.Offset(30f, 0f)) }
    val preview = slider.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current
    compose.runOnIdle {
      assertTrue(dragging)
      assertTrue(seeks.isEmpty())
      snapshot.value = snapshot.value.copy(positionSeconds = 20.0)
    }
    assertEquals(preview, slider.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current)
    slider.performTouchInput { up() }
    compose.runOnIdle {
      assertFalse(dragging)
      assertEquals(1, seeks.size)
      assertEquals(preview.toDouble(), seeks.single(), 0.01)
    }
  }

  @Test fun accessibilitySeekCommitsAndUnknownDurationDisablesSeeking() {
    val snapshot = mutableStateOf(PlayerSnapshot(status = PlayerStatus.READY, seekable = true, durationSeconds = 100.0, positionSeconds = 10.0))
    val seeks = mutableListOf<Double>()
    compose.setContent {
      MaterialTheme {
        Column(Modifier.width(500.dp)) {
          PlayerTimeline(snapshot.value, true, {}, {
            seeks += it
            snapshot.value = snapshot.value.copy(positionSeconds = it)
          })
        }
      }
    }
    val slider = compose.onNodeWithContentDescription(seekLabel)
    slider.performSemanticsAction(SemanticsActions.SetProgress) { it(75f) }
    compose.onNodeWithText("01:15").assertExists()
    compose.onNodeWithText("−00:25").assertExists()
    compose.runOnIdle {
      assertEquals(listOf(75.0), seeks)
      snapshot.value = snapshot.value.copy(seekable = false)
    }
    slider.assertIsNotEnabled()
    compose.runOnIdle {
      snapshot.value = snapshot.value.copy(seekable = true, durationSeconds = null)
    }
    slider.assertIsNotEnabled()
    compose.onNodeWithText("—").assertExists()
  }

  @Test fun chromeStaysVisibleDuringPauseBufferingAndKeyboardFocus() {
    val paused = mutableStateOf(true)
    val playing = mutableStateOf(false)
    lateinit var chrome: PlayerChromeState
    compose.setContent {
      chrome = rememberPlayerChrome(1L, paused.value, touchExploration = false, playing = playing.value)
    }
    fun afterTimeout() {
      settleTimeline()
      compose.mainClock.advanceTimeBy(3_100)
    }
    afterTimeout()
    compose.runOnIdle { assertTrue(chrome.visible); paused.value = false }
    afterTimeout()
    compose.runOnIdle { assertTrue(chrome.visible); chrome.focused = true; playing.value = true }
    afterTimeout()
    compose.runOnIdle { assertTrue(chrome.visible); chrome.focused = false }
    afterTimeout()
    compose.runOnIdle { assertFalse(chrome.visible); playing.value = false; paused.value = true }
    afterTimeout()
    compose.runOnIdle { assertTrue(chrome.visible) }
  }

  @Test fun holdingTheTimelineWithoutMovingKeepsControlsUntilRelease() {
    val snapshot = PlayerSnapshot(status = PlayerStatus.READY, seekable = true, paused = false, durationSeconds = 100.0, positionSeconds = 50.0)
    compose.setContent {
      val chrome = rememberPlayerChrome(1L, paused = false, touchExploration = false)
      LaunchedEffect(Unit) { chrome.reveal() }
      MaterialTheme {
        if (chrome.visible) Column(Modifier.width(500.dp)) {
          PlayerTimeline(snapshot, true, { chrome.dragging = it }, {})
        }
      }
    }
    settleTimeline()
    val slider = compose.onNodeWithContentDescription(seekLabel)
    slider.performTouchInput { down(center) }
    settleTimeline()
    compose.mainClock.advanceTimeBy(3_100)
    settleTimeline()
    slider.assertExists()
    slider.performTouchInput { up() }
    settleTimeline()
    compose.mainClock.advanceTimeBy(3_100)
    settleTimeline()
    slider.assertDoesNotExist()
  }

  private fun settleTimeline() {
    compose.mainClock.autoAdvance = true
    compose.waitForIdle()
    compose.mainClock.autoAdvance = false
  }
}
