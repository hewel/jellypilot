package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w390dp-h844dp")
class PhoneBrowseSheetTest {
  @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
  private var pageActions = 0

  private var open by mutableStateOf(true)

  private fun showSheet() {
    compose.setContent {
      MaterialTheme {
        val host = rememberPhoneBrowseSheetHost()
        var selected by remember { mutableStateOf(false) }
        BackHandler { pageActions++ }
        CompositionLocalProvider(LocalPhoneBrowseSheetHost provides host) {
          Box(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxSize().sheetBackground(host, null).clickable { pageActions++ }) {
              Text("Page")
              if (open) PhoneBrowseSheet("Tracks", { open = false }, if (selected) "English selected" else null) {
                PhoneSheetChoiceRow("English", selected) { selected = true }
              }
            }
            PhoneBrowseSheetHostLayer(host, null, browseBlurEnabled(reducedMotion = true))
          }
        }
      }
    }
    compose.onNodeWithText("Tracks").assertIsDisplayed()
    compose.onNodeWithText("Page").assertDoesNotExist()
  }

  @Test
  @Config(qualifiers = "w1024dp-h768dp")
  fun wideSheetCentersLiveChoicesAndConsumesBackAndScrimTaps() {
    showSheet()
    val english = compose.onNodeWithText("English")
    english.assertWidthIsEqualTo(520.dp).assertLeftPositionInRootIsEqualTo(252.dp)
    english.assertIsNotSelected().performTouchInput { click() }.assertIsSelected()
    compose.onNodeWithText("English selected").assertIsDisplayed()
    compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
    compose.onNodeWithText("Page").assertIsDisplayed()
    compose.runOnIdle { open = true }
    compose.onNodeWithText("Tracks").assertIsDisplayed()
    compose.onRoot().performTouchInput { click(center.copy(x = width * 0.03f)) }
    compose.onNodeWithText("Page").assertIsDisplayed()
    compose.runOnIdle { assertEquals(0, pageActions) }
  }

  @Test fun backDismissesOnlyTheSheet() {
    showSheet()
    compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
    compose.onNodeWithText("Tracks").assertDoesNotExist()
    compose.onNodeWithText("Page").assertIsDisplayed()
    compose.runOnIdle { assertEquals(0, pageActions) }
  }

  @Test fun headerBlocksTapsAndScrimDismissesWithoutClickingThrough() {
    showSheet()
    compose.onNodeWithText("Tracks").performTouchInput { click() }
    compose.onNodeWithText("English").assertIsDisplayed()
    compose.onRoot().performTouchInput { click(center.copy(y = height * 0.1f)) }
    compose.onNodeWithText("Tracks").assertDoesNotExist()
    compose.runOnIdle { assertEquals(0, pageActions) }
    compose.onRoot().performTouchInput { click(center.copy(y = height * 0.1f)) }
    compose.runOnIdle { assertEquals(1, pageActions) }
  }

  @Test fun reducedMotionKeepsLiveSelectionAndCloseAction() {
    showSheet()
    compose.onNodeWithText("English").assertIsNotSelected().performTouchInput { click() }.assertIsSelected()
    compose.onNodeWithText("English selected").assertIsDisplayed()
    compose.onNodeWithContentDescription(compose.activity.getString(R.string.close)).performClick()
    compose.onNodeWithText("Page").assertIsDisplayed()
    compose.runOnIdle { assertEquals(0, pageActions) }
  }
}
