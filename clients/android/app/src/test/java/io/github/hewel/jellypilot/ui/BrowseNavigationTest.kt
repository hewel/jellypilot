package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [35], application = Application::class, qualifiers = "zh-rCN-w320dp-h640dp")
class BrowseNavigationTest {
  @get:Rule val compose = createComposeRule()

  @Test fun largeChineseLabelsRemainSelectableAndLastActionClearsDock() = exerciseNarrowWindow(dark = true)

  @Test @Config(qualifiers = "en-rUS-w320dp-h640dp")
  fun largeEnglishLabelsRemainSelectableAndLastActionClearsDock() = exerciseNarrowWindow(dark = false)

  private fun exerciseNarrowWindow(dark: Boolean) {
    val context = InstrumentationRegistry.getInstrumentation().targetContext
    var opened by mutableStateOf(false)
    compose.setContent {
      CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, fontScale = 2f)) {
        PilotTheme(dark) {
          var active by remember { mutableStateOf(Destination.Home) }
          BrowseViewport(if (opened) null else active, reducedMotion = !dark, navigate = { active = it },
            modifier = Modifier.fillMaxSize()) {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = LocalBottomNavInset.current)) {
              items(20) { Text("Episode $it", Modifier.height(64.dp)) }
              item { Button(onClick = { opened = true }) { Text("Last episode") } }
            }
          }
        }
      }
    }

    val tabs = SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)
    compose.onAllNodes(tabs).assertCountEquals(4)
    for (destination in listOf(Destination.Lists, Destination.Library, Destination.Account, Destination.Home)) {
      val tab = compose.onNode(hasText(context.getString(destination.title)) and tabs).assertIsDisplayed()
      tab.assertWidthIsAtLeast(48.dp).assertHeightIsAtLeast(48.dp).performTouchInput { click() }
      tab.assertIsSelected()
      compose.onAllNodes(tabs and isSelected()).assertCountEquals(1)
    }
    compose.onNode(hasScrollToIndexAction()).performScrollToIndex(20)
    val last = compose.onNodeWithText("Last episode").assertIsDisplayed()
    val dockTop = compose.onAllNodes(tabs)[0].getUnclippedBoundsInRoot().top
    assertTrue("Last action hidden under the floating bar", last.getUnclippedBoundsInRoot().bottom <= dockTop)
    last.performTouchInput { click() }
    compose.onAllNodes(tabs).assertCountEquals(0)
    compose.runOnIdle { assertTrue(opened) }
  }
}
