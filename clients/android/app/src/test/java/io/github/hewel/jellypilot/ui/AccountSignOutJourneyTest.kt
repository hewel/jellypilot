package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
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

/** Cohesive UI contract checks for opt-in sign-out confirmation and detail track selection semantics. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w390dp-h844dp")
class AccountSignOutJourneyTest {
  @get:Rule val compose = createComposeRule()
  private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
  private fun text(id: Int, vararg args: Any) = if (args.isEmpty()) context.getString(id) else context.getString(id, *args)

  @Test fun signOutRequiresExplicitConfirmationAndWatchlistDeletionIsOptIn() {
    val active = ProfileUi("parent", "Ada", "Living room", "Jellyfin", true, "https://media.example.invalid")
    val child = ProfileUi("child", "Kids", "Living room", "Jellyfin", false, "https://media.example.invalid")
    val connectionsOnly = mutableStateOf(false)
    val requests = mutableListOf<Pair<String, Boolean>>()
    val actions = AccountActions({}, {}, {}, { key, delete -> requests += key to delete }, {}, {}, {}, {}, {}, {}, {})
    compose.setContent {
      MaterialTheme {
        AccountOverview(
          AppUiState(activeName = active.name, activeProfileKey = active.key,
            profiles = listOf(active, child), connectionHealth = ConnectionHealth.Connected),
          actions, connectionsOnly = connectionsOnly.value,
        )
      }
    }

    val activeSignOut = text(R.string.account_signout, active.name)
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(activeSignOut))
    compose.onNodeWithText(activeSignOut).performClick()
    compose.runOnIdle { assertEquals(emptyList<Pair<String, Boolean>>(), requests) }
    compose.onNodeWithText(text(R.string.cancel)).performClick()
    compose.onNodeWithText(activeSignOut).performClick()
    compose.onNodeWithText(text(R.string.sign_out)).performClick()
    compose.runOnIdle { assertEquals(listOf(active.key to false), requests) }

    compose.runOnIdle { connectionsOnly.value = true }
    val childSignOut = text(R.string.account_signout, child.name)
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(childSignOut))
    compose.onNodeWithText(childSignOut).performClick()
    compose.onNodeWithText(text(R.string.forget_watchlist)).performClick()
    compose.onNodeWithText(text(R.string.sign_out)).performClick()
    compose.runOnIdle { assertEquals(listOf(active.key to false, child.key to true), requests) }
  }

  @Test fun disconnectLeavesTheSavedProfileAvailableForReconnectWithoutConfirmingSignOut() {
    val active = ProfileUi("viewer", "Ada", "Living room", "Jellyfin", true, "https://media.example.invalid")
    val state = mutableStateOf(AppUiState(activeName = active.name, activeProfileKey = active.key,
      profiles = listOf(active), selectedProfileKey = active.key, connectionHealth = ConnectionHealth.Connected))
    val activations = mutableListOf<String>()
    val actions = AccountActions(
      openPage = {},
      activate = { activations += it },
      disconnect = {
        state.value = state.value.copy(activeName = null, activeProfileKey = null,
          profiles = listOf(active.copy(active = false)), connectionHealth = ConnectionHealth.Unchecked)
      },
      signOut = { _, _ -> error("Disconnect must not sign out") },
      add = {}, changePreferences = {}, retryCleanup = {}, retryWatchlistCleanup = {},
      retryConnectionCheck = { error("A disconnected profile must be restored, not probed") },
      remoteControl = {}, personalLists = {},
    )
    compose.setContent { MaterialTheme { AccountOverview(state.value, actions) } }

    val disconnect = text(R.string.disconnect)
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(disconnect))
    compose.onNodeWithText(disconnect).performClick()
    compose.onNodeWithText(text(R.string.sign_out)).assertDoesNotExist()

    val retry = text(R.string.retry_connection)
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(retry))
    compose.onNodeWithText(retry).performClick()
    compose.runOnIdle { assertEquals(listOf(active.key), activations) }
  }

  @Test fun detailTrackSheetDistinguishesProviderIndexExplicitOffAndRetryRecovery() {
    val audio = mutableStateOf(false)
    val state = mutableStateOf(DetailTracksUi("episode", subtitles = listOf(
      DetailTrackUi(41, "English · SRT", isDefault = true), DetailTrackUi(208, "简体中文 · ASS"),
    )))
    val choices = mutableListOf<Int?>()
    compose.setContent {
      MaterialTheme {
        DetailTrackSheet(audio.value, state.value, {}, {
          state.value = DetailTracksUi("episode", audio = listOf(DetailTrackUi(73, "Commentary", codec = "aac", isExternal = true)))
        }) { selection ->
          choices += selection
          state.value = if (audio.value) state.value.copy(selectedAudio = selection) else state.value.copy(selectedSubtitle = selection)
        }
      }
    }
    compose.onNodeWithText("简体中文 · ASS").performClick().assertIsSelected()
    compose.onNodeWithText("English · SRT").assertIsNotSelected()
    compose.onNodeWithText(text(R.string.subtitles_off)).performClick().assertIsSelected()
    compose.onNodeWithText(text(R.string.playback_preferences_default)).performClick().assertIsSelected()
    compose.runOnIdle {
      assertEquals(listOf(208, -1, null), choices)
      audio.value = true
      state.value = DetailTracksUi("episode", error = "Track request failed")
    }
    compose.onNodeWithText("Track request failed").assertIsDisplayed()
    compose.onNodeWithText(text(R.string.playback_preferences_default)).assertDoesNotExist()
    compose.onNodeWithText(text(R.string.retry)).performClick()
    compose.onNodeWithText("Commentary").performClick()
    compose.runOnIdle { assertEquals(listOf(208, -1, null, 73), choices) }
  }
}
