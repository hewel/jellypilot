package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.ffi.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "en-rUS-w390dp-h844dp")
class RemoteControlScreenTest {
  @get:Rule val compose = createComposeRule()
  private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
  private val capabilities = RemoteControlCapabilities(
    canPause = true, canResume = true, canStop = true, canSeek = true, canSetVolume = true, canPlayNow = true,
  )
  private val television = RemoteControlTarget(
    key = RemoteControlTargetKey("session-tv", "device-tv"), deviceName = "Living room TV", clientName = "Jellyfin TV",
    userName = "Ada", nowPlaying = RemoteControlNowPlaying("movie-1", "The Arrival", 10.0, 100.0, false),
    volume = 25u, capabilities = capabilities,
  )
  private val desktop = television.copy(key = RemoteControlTargetKey("session-pc", "device-pc"), deviceName = "Office PC")
  private val snapshot = RemoteControlSnapshot(
    revision = 1uL, scope = ProfileScopeRef("profile-a", 2uL), generation = 3uL,
    status = RemoteControllerStatus.READY, targets = listOf(television, desktop), selected = television.key,
    refreshing = false, commandPending = false, error = null,
  )
  private val state = mutableStateOf(RemoteControllerUiState(snapshot = snapshot, serverName = "Home media"))
  private val commands = mutableListOf<Triple<ULong, RemoteControlTargetKey, RemoteControlCommand>>()

  private fun mount() {
    compose.setContent {
      MaterialTheme {
        RemoteControlScreen(state.value, {}, {}, {}, { generation, key, command ->
          commands += Triple(generation, key, command)
        }, { _, _ -> })
      }
    }
  }

  private fun seekSlider() = compose.onNodeWithContentDescription(context.getString(R.string.seek)).performScrollTo()

  @Test fun incomingPositionsCannotReplaceADragPreviewAndReleaseSendsOneSeek() {
    state.value = state.value.copy(snapshot = snapshot.copy(targets = listOf(television)))
    mount()
    val seek = seekSlider()
    seek.performTouchInput { down(center); moveTo(centerRight - Offset(30f, 0f)) }
    val preview = seek.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current
    compose.runOnIdle {
      assertTrue(commands.isEmpty())
      state.value = state.value.copy(snapshot = snapshot.copy(revision = 2uL, refreshing = true, targets = listOf(
        television.copy(nowPlaying = television.nowPlaying!!.copy(positionSeconds = 20.0)),
      )))
    }
    assertEquals(preview, seek.fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo].current)
    seek.performTouchInput { up() }
    compose.runOnIdle {
      assertEquals(1, commands.size)
      assertEquals(snapshot.generation, commands.single().first)
      assertEquals(television.key, commands.single().second)
      assertEquals(preview.toDouble(), (commands.single().third as RemoteControlCommand.Seek).seconds, 0.01)
    }
  }

  @Test fun releaseCannotRetargetADragAfterSelectionOrGenerationChanges() {
    mount()
    val seek = seekSlider()
    seek.performTouchInput { down(center); moveTo(centerRight - Offset(30f, 0f)) }
    compose.runOnIdle {
      state.value = state.value.copy(snapshot = snapshot.copy(selected = desktop.key, generation = 4uL))
    }
    seek.performTouchInput { up() }
    compose.runOnIdle { assertTrue(commands.isEmpty()) }
    seek.performTouchInput { down(center); moveTo(centerRight - Offset(40f, 0f)) }
    compose.runOnIdle {
      state.value = state.value.copy(snapshot = state.value.snapshot!!.copy(generation = 5uL))
    }
    seek.performTouchInput { up() }
    compose.runOnIdle { assertTrue(commands.isEmpty()) }
  }
}
