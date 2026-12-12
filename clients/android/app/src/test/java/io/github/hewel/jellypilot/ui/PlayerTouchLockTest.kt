package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.R
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w667dp-h375dp")
class PlayerTouchLockTest {
  @get:Rule val compose = createComposeRule()
  private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
  private val button get() = compose.onNodeWithContentDescription(context.getString(R.string.player_unlock))

  @Test fun thePictureRevealsOnlyTheLockAndUnlockRequiresAnUninterruptedHold() {
    val locked = mutableStateOf(false)
    compose.setContent {
      MaterialTheme {
        if (locked.value) LockedPlayerSurface(active = true, accessible = false, reducedMotion = false) { locked.value = false }
        else PlayerLockButton { locked.value = true }
      }
    }
    val open = compose.onNodeWithContentDescription(context.getString(R.string.player_lock))
    open.performClick()
    button.assertIsDisplayed()
    compose.mainClock.advanceTimeBy(2_300)
    button.assertDoesNotExist()
    val picture = compose.onNodeWithTag("locked-player")
    picture.performTouchInput { click(center) }
    button.assertIsDisplayed().performTouchInput { down(center); advanceEventTime(300); up() }
    open.assertDoesNotExist()
    button.performTouchInput { down(center); moveTo(centerRight + Offset(12f, 0f)) }
    compose.mainClock.advanceTimeBy(700)
    button.performTouchInput { up() }
    open.assertDoesNotExist()
    compose.mainClock.autoAdvance = false
    button.performTouchInput { down(center) }
    compose.mainClock.advanceTimeBy(500)
    open.assertDoesNotExist()
    compose.mainClock.advanceTimeBy(150)
    compose.onRoot().performTouchInput { up() }
    compose.mainClock.autoAdvance = true
    open.assertIsDisplayed()
  }

  @Test fun focusLossCancelsUnlockAndAccessibilityCanUnlockWithoutHolding() {
    var unlocks = 0
    val active = mutableStateOf(true)
    compose.setContent {
      MaterialTheme {
        LockedPlayerSurface(active.value, accessible = true, reducedMotion = true) { unlocks++ }
      }
    }
    compose.mainClock.autoAdvance = false
    button.performTouchInput { down(center) }
    compose.mainClock.advanceTimeBy(200)
    compose.runOnIdle { active.value = false }
    compose.mainClock.advanceTimeBy(700)
    button.performTouchInput { up() }
    compose.runOnIdle { assertEquals(0, unlocks); active.value = true }
    compose.mainClock.advanceTimeBy(3_000)
    compose.mainClock.autoAdvance = true
    button.assertIsDisplayed().performSemanticsAction(SemanticsActions.OnClick)
    compose.runOnIdle { assertEquals(1, unlocks) }
  }
}
