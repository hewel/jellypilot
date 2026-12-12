package io.github.hewel.jellypilot.ui

import android.app.Application
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.*
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Cohesive Compose journey tests for player panel stack navigation, focus restoration, and track/setting contracts. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "en-rUS-w667dp-h375dp")
class PlayerPanelsJourneyTest {
  @get:Rule val compose = createComposeRule()
  private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
  private fun text(id: Int, vararg args: Any) = if (args.isEmpty()) context.getString(id) else context.getString(id, *args)

  @Test fun nestedPanelStackRestoresRowFocusAndCloseExitsToOriginalTrigger() {
    val chrome = PlayerChromeState(visible = true, paused = true).apply { open(PlayerPanel.More) }
    val snapshot = PlayerSnapshot(
      status = PlayerStatus.READY, paused = true, videoWidth = 1920, videoHeight = 1080,
      tracks = listOf(track(41, TrackKind.AUDIO, "Original audio", true), track(8, TrackKind.SUBTITLE, "English subtitles", true)),
      subtitleTiming = SubtitleTimingState(context = SubtitleTimingContext(1, 8, 1), availability = SubtitleTimingAvailability.AVAILABLE),
    )
    val playback = PlaybackUi(title = "Episode", autoSkipAvailable = true)
    var selectedAudio: Pair<TrackKind, Int>? = null
    compose.setContent {
      CompositionLocalProvider(LocalDensity provides Density(LocalDensity.current.density, fontScale = 2f)) {
        PanelHost {
          chrome.panel?.let { panel ->
            val canGoBack = panel != chrome.panelOrigin && panel != PlayerPanel.More
            PlayerPanelContent(panel, snapshot, playback, actions(
              selectTrack = { kind, id -> selectedAudio = kind to id }, close = chrome::close,
              open = chrome::open, back = if (canGoBack) chrome::back else null,
            ), restoreRow = chrome.restoreRow, phone = true)
          }
        }
      }
    }

    // More -> Video -> Back restores focus on Video row.
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_video_details)))
    compose.onNodeWithText(text(R.string.player_video_details)).performClick()
    compose.onNodeWithText(text(R.string.video_resolution, 1920, 1080)).assertIsDisplayed()
    compose.onNodeWithContentDescription(text(R.string.back)).performClick()
    compose.onNodeWithText(text(R.string.player_video_details)).assertIsFocused()

    // More -> Picture -> GestureHelp -> Back -> Back restores focus along stack -> Close exits to More.
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_gestures_picture_title)))
    compose.onNodeWithText(text(R.string.player_gestures_picture_title)).performClick()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.picture_scale)))
    compose.onNodeWithText(text(R.string.picture_scale)).performClick()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.picture_scale_smart)))
    compose.onNodeWithText(text(R.string.picture_scale_smart)).assertIsSelected()
    compose.onNodeWithContentDescription(text(R.string.back)).performClick()
    compose.onNodeWithText(text(R.string.picture_scale)).assertIsFocused()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_gestures_view_help)))
    compose.onNodeWithText(text(R.string.player_gestures_view_help)).performClick()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_gestures_hold_detail)))
    compose.onNodeWithText(text(R.string.player_gestures_hold_detail)).assertIsDisplayed()
    compose.onNodeWithContentDescription(text(R.string.back)).performClick()
    compose.onNodeWithText(text(R.string.player_gestures_view_help)).assertIsFocused()
    compose.onNodeWithContentDescription(text(R.string.back)).performClick()
    compose.onNodeWithText(text(R.string.player_gestures_picture_title)).assertIsFocused().performClick()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_gestures_view_help)))
    compose.onNodeWithText(text(R.string.player_gestures_view_help)).performClick()
    compose.onNodeWithContentDescription(text(R.string.close)).performClick()
    compose.runOnIdle {
      assertNull(chrome.panel); assertEquals(PlayerPanel.More, chrome.restoreTrigger); assertTrue(chrome.visible)
      chrome.restoredFocus(); chrome.open(PlayerPanel.Subtitles)
    }

    // Subtitles -> SubtitleTiming -> Back restores footer entry -> Close exits to Subtitles trigger.
    compose.onNodeWithTag("subtitle-timing-entry").assertIsDisplayed().performClick()
    compose.onNodeWithContentDescription(text(R.string.back)).assertIsDisplayed().performClick()
    compose.onNodeWithTag("subtitle-timing-entry").assertIsFocused().performClick()
    compose.onNodeWithContentDescription(text(R.string.close)).performClick()
    compose.runOnIdle {
      assertNull(chrome.panel); assertEquals(PlayerPanel.Subtitles, chrome.restoreTrigger)
      chrome.restoredFocus(); chrome.open(PlayerPanel.Audio)
    }

    // Direct Audio has no Back button, stays open on selection, and Close/platform back restore Audio trigger.
    compose.onNodeWithContentDescription(text(R.string.back)).assertDoesNotExist()
    compose.onNodeWithText("Original audio").assertIsSelected().performClick()
    compose.runOnIdle { assertEquals(TrackKind.AUDIO to 41, selectedAudio); assertEquals(PlayerPanel.Audio, chrome.panel) }
    compose.onNodeWithContentDescription(text(R.string.close)).performClick()
    compose.runOnIdle {
      assertNull(chrome.panel); assertEquals(PlayerPanel.Audio, chrome.restoreTrigger)
      chrome.restoredFocus(); chrome.open(PlayerPanel.Audio); chrome.back()
      assertNull(chrome.panel); assertEquals(PlayerPanel.Audio, chrome.restoreTrigger); assertTrue(chrome.visible)
    }
  }

  @Test fun trackPanelsUseRealMpvIdsFormatUntitledTracksAndKeepAudioOnSubtitleOff() {
    val panel = mutableStateOf(PlayerPanel.Audio)
    val snapshot = mutableStateOf(PlayerSnapshot(tracks = listOf(
      track(41, TrackKind.AUDIO, "", true).copy(title = null, language = "eng", isDefault = true),
      track(208, TrackKind.AUDIO, " ").copy(language = "zh"),
      track(9, TrackKind.AUDIO, "").copy(title = null, language = null),
      track(77, TrackKind.SUBTITLE, "English subtitles"),
    )))
    val choices = mutableListOf<Pair<TrackKind, Int>>()
    var closes = 0
    compose.setContent {
      PanelHost {
        PlayerPanelContent(panel.value, snapshot.value, null, actions(
          selectTrack = { kind, id ->
            choices += kind to id
            snapshot.value = snapshot.value.copy(tracks = snapshot.value.tracks.map {
              if (it.kind == kind) it.copy(isSelected = it.mpvId == id) else it
            })
          },
          close = { closes++ },
        ), phone = true)
      }
    }

    compose.onNodeWithText("English subtitles").assertDoesNotExist()
    compose.onAllNodesWithText("English", useUnmergedTree = true).assertCountEquals(1)
    compose.onAllNodesWithText("Chinese", useUnmergedTree = true).assertCountEquals(1)
    compose.onNodeWithText(text(R.string.player_track_number, 9)).assertIsDisplayed()
    compose.onNodeWithText("Chinese").performClick().assertIsSelected()
    compose.onNodeWithText("English").assertIsNotSelected()
    compose.runOnIdle {
      assertEquals(listOf(TrackKind.AUDIO to 208), choices); assertEquals(0, closes)
      // Authoritative native track observation overrides local selection.
      snapshot.value = snapshot.value.copy(tracks = snapshot.value.tracks.map {
        if (it.kind == TrackKind.AUDIO) it.copy(isSelected = it.mpvId == 41) else it
      })
    }
    compose.onNodeWithText("English").assertIsSelected()
    compose.onNodeWithText("Chinese").assertIsNotSelected()

    compose.runOnIdle { panel.value = PlayerPanel.Subtitles }
    compose.onNodeWithText("English").assertDoesNotExist()
    compose.onNodeWithText(text(R.string.subtitles_off)).assertIsSelected()
    compose.onNodeWithText("English subtitles").performClick().assertIsSelected()
    compose.onNodeWithText(text(R.string.subtitles_off)).performClick().assertIsSelected()
    compose.onNodeWithText("English subtitles").assertIsNotSelected()
    compose.runOnIdle {
      assertEquals(listOf(TrackKind.AUDIO to 208, TrackKind.SUBTITLE to 77, TrackKind.SUBTITLE to PlayerHost.TRACK_ID_NONE), choices)
      assertEquals(41, snapshot.value.tracks.single { it.kind == TrackKind.AUDIO && it.isSelected }.mpvId)
      assertEquals(0, closes)
    }
  }

  @Test fun subtitleSizeTracksConfirmedStepsAndDisablesWhenSubtitlesTurnOff() {
    val chrome = PlayerChromeState(visible = true, paused = true).apply { open(PlayerPanel.Subtitles) }
    val current = mutableStateOf(PlayerSnapshot(status = PlayerStatus.READY, paused = true,
      tracks = listOf(track(8, TrackKind.SUBTITLE, "English", true)),
      subtitleSizeAvailable = true, subtitleSizePercent = 100))
    val requests = mutableListOf<Int>()
    compose.setContent {
      PanelHost {
        PlayerPanelContent(requireNotNull(chrome.panel), current.value, null,
          actions(open = chrome::open, back = if (chrome.panel == PlayerPanel.SubtitleSize) chrome::back else null)
            .copy(setSubtitleSize = { requests += it }), restoreRow = chrome.restoreRow, phone = true)
      }
    }
    val entry = compose.onNodeWithTag("subtitle-size-entry")
    entry.assertIsDisplayed().performClick()
    val reset = compose.onNodeWithContentDescription(text(R.string.subtitle_size_reset))
    reset.assertIsNotEnabled()
    val larger = compose.onNodeWithContentDescription(text(R.string.subtitle_size_increase))
    larger.performClick()
    compose.runOnIdle {
      assertEquals(listOf(110), requests)
      current.value = current.value.copy(subtitleSizePercent = 110)
    }
    val slider = compose.onNodeWithContentDescription(text(R.string.subtitle_size_title))
    slider.performSemanticsAction(SemanticsActions.SetProgress) { it(197f) }
    compose.runOnIdle {
      assertEquals(200, requests.last())
      current.value = current.value.copy(subtitleSizePercent = 200)
    }
    larger.assertIsNotEnabled()
    reset.performClick()
    compose.runOnIdle {
      assertEquals(100, requests.last())
      current.value = current.value.copy(subtitleSizePercent = 50)
    }
    compose.onNodeWithContentDescription(text(R.string.subtitle_size_decrease)).assertIsNotEnabled()
    compose.onNodeWithContentDescription(text(R.string.back)).performClick()
    entry.assertIsFocused()
    compose.runOnIdle {
      current.value = current.value.copy(subtitleSizeAvailable = false,
        tracks = current.value.tracks.map { it.copy(isSelected = false) })
    }
    entry.assertIsNotEnabled()
    compose.onNodeWithTag("subtitle-timing-entry").assertIsNotEnabled()
  }

  @Test fun phoneEpisodeNavigationRemainsVisibleWhenScrollingToAnotherEpisode() {
    val queue = List(18) { MediaUi("$it", "Episode $it", "Episode", "", null, "", false, false) }
    compose.setContent {
      MaterialTheme {
        Box(Modifier.size(340.dp, 358.dp)) {
          PlayerPanelContent(PlayerPanel.Queue, PlayerSnapshot(),
            PlaybackUi("Series", queue = queue, currentItemId = "12", canPrevious = true, canNext = true),
            actions(), phone = true)
        }
      }
    }
    compose.onNodeWithText("Episode 12").assertIsDisplayed().assertIsSelected()
    compose.onNode(hasScrollAction()).performScrollToNode(hasText("Episode 0"))
    compose.onNodeWithText("Episode 0").assertIsDisplayed()
    compose.onNodeWithContentDescription(text(R.string.previous_episode)).assertIsDisplayed().assertIsEnabled()
    compose.onNodeWithContentDescription(text(R.string.next_episode)).assertIsDisplayed().assertIsEnabled()
  }

  @Test fun loadedFileGatesPictureAndSpeedCommandsAndRequiresObservedConfirmation() {
    val snapshot = mutableStateOf(PlayerSnapshot(
      status = PlayerStatus.LOADING, paused = true, speed = 1.5, pictureBrightnessAvailable = true, pictureBrightnessPercent = 80,
    ))
    val panel = mutableStateOf(PlayerPanel.Picture)
    val gesturesEnabled = mutableStateOf(true)
    val brightnessRequests = mutableListOf<Int>()
    val gestureRequests = mutableListOf<Boolean>()
    compose.setContent {
      PanelHost {
        PlayerPanelContent(panel.value, snapshot.value, null, actions().copy(
          setPictureBrightness = brightnessRequests::add,
          gesturesEnabled = gesturesEnabled.value, setGesturesEnabled = gestureRequests::add,
        ), phone = true)
      }
    }

    val brightness = text(R.string.player_picture_brightness)
    val rate = text(R.string.player_speed_value, "1.5")
    compose.onNodeWithContentDescription(brightness).assertIsNotEnabled()
    compose.runOnIdle { panel.value = PlayerPanel.Speed }
    compose.onNodeWithText(rate).assertIsNotEnabled()

    compose.runOnIdle { snapshot.value = snapshot.value.copy(status = PlayerStatus.BUFFERING) }
    compose.onNodeWithText(rate).assertIsEnabled()
    compose.runOnIdle { panel.value = PlayerPanel.Picture }
    compose.onNodeWithContentDescription(brightness).assertIsEnabled()
      .performSemanticsAction(SemanticsActions.SetProgress) { it(35f) }
    compose.runOnIdle { assertEquals(listOf(35), brightnessRequests) }
    // Label waits for confirmed native snapshot rather than updating optimistically.
    compose.onNodeWithText(text(R.string.player_volume_percent, 80)).assertIsDisplayed()
    compose.runOnIdle { snapshot.value = snapshot.value.copy(pictureBrightnessPercent = 35) }
    compose.onNodeWithText(text(R.string.player_volume_percent, 35)).assertIsDisplayed()

    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.player_gestures_title)))
    compose.onNodeWithText(text(R.string.player_gestures_title)).assertIsOn().performClick()
    compose.runOnIdle { assertEquals(listOf(false), gestureRequests); assertEquals(listOf(35), brightnessRequests) }
    compose.onNodeWithText(text(R.string.player_gestures_title)).assertIsOn()
    compose.runOnIdle { gesturesEnabled.value = false }
    compose.onNodeWithText(text(R.string.player_gestures_title)).assertIsOff()

    compose.onNode(hasScrollAction()).performScrollToIndex(0)
    compose.runOnIdle { snapshot.value = snapshot.value.copy(pictureBrightnessAvailable = false) }
    compose.onNodeWithContentDescription(brightness).assertIsNotEnabled()
    compose.onNodeWithText(text(R.string.player_picture_unavailable)).assertIsDisplayed()
    compose.runOnIdle { snapshot.value = snapshot.value.copy(status = PlayerStatus.IDLE, pictureBrightnessAvailable = true) }
    compose.onNodeWithContentDescription(brightness).assertIsNotEnabled()
  }

  @Test fun choosingAPresetReplacesManualZoomOnlyAfterTheHostAcceptsIt() {
    val snapshot = mutableStateOf(PlayerSnapshot(status = PlayerStatus.LOADING,
      pictureFraming = PictureFraming(zoom = 1.4f, manual = true)))
    val requested = mutableListOf<PictureMode>()
    compose.setContent {
      PanelHost {
        PlayerPanelContent(PlayerPanel.PictureScale, snapshot.value, null,
          actions().copy(setPictureMode = requested::add), phone = true)
      }
    }
    compose.onNodeWithText(text(R.string.picture_scale_smart)).assertIsNotSelected().assertIsNotEnabled()
    compose.runOnIdle { snapshot.value = snapshot.value.copy(status = PlayerStatus.READY) }
    compose.onNode(hasScrollAction()).performScrollToNode(hasText(text(R.string.picture_scale_fill)))
    compose.onNodeWithText(text(R.string.picture_scale_fill)).performClick().assertIsNotSelected()
    compose.runOnIdle {
      assertEquals(listOf(PictureMode.FILL), requested)
      snapshot.value = snapshot.value.copy(pictureFraming = PictureFraming(PictureMode.FILL, 1.25f))
    }
    compose.onNodeWithText(text(R.string.picture_scale_fill)).assertIsSelected()
    compose.onNodeWithText(text(R.string.picture_scale_reset)).assertDoesNotExist()
  }

  @Test fun queuePanelPaginatesAndSelectingAnEpisodeClosesThePanel() {
    val completed = MediaUi("completed", "Completed episode", "Episode", "", null, "", favorite = false, played = true)
    val playback = mutableStateOf(PlaybackUi(
      title = "Series", queue = listOf(MediaUi("current", "Current episode", "Episode", "", null, "", false, false), completed),
      currentItemId = "current", queueHasMore = true, canNext = true,
    ))
    var nextCalls = 0; var pageCalls = 0; var closes = 0; var selected: MediaUi? = null
    compose.setContent {
      PanelHost {
        PlayerPanelContent(PlayerPanel.Queue, PlayerSnapshot(), playback.value, actions(
          selectEpisode = { selected = it }, nextEpisode = { nextCalls++ },
          loadMoreEpisodes = { pageCalls++; playback.value = playback.value.copy(queueLoading = true) }, close = { closes++ },
        ))
      }
    }
    compose.onNodeWithText(text(R.string.previous_episode)).assertIsNotEnabled()
    compose.onNodeWithText(text(R.string.next_episode)).performClick()
    compose.onNodeWithText("Current episode").assertIsSelected()
    compose.onNodeWithText(text(R.string.load_more)).performClick().assertIsNotEnabled()
    compose.onNodeWithText("Completed episode").performClick()
    compose.runOnIdle { assertEquals(1, nextCalls); assertEquals(1, pageCalls); assertEquals(completed, selected); assertEquals(1, closes) }
  }

  @Composable private fun PanelHost(content: @Composable () -> Unit) {
    MaterialTheme { Box(Modifier.size(width = 340.dp, height = 440.dp)) { content() } }
  }

  private fun track(id: Int, kind: TrackKind, title: String, selected: Boolean = false) = PlayerTrack(
    mpvId = id, kind = kind, title = title, language = "en", codec = "AAC",
    isDefault = false, isForced = false, isExternal = false, isSelected = selected,
  )

  private fun actions(
    selectTrack: (TrackKind, Int) -> Unit = { _, _ -> }, selectEpisode: (MediaUi) -> Unit = {},
    nextEpisode: () -> Unit = {}, loadMoreEpisodes: () -> Unit = {},
    close: () -> Unit = {}, open: (PlayerPanel) -> Unit = {}, back: (() -> Unit)? = null,
  ) = PlayerPanelActions(selectTrack, selectEpisode, {}, nextEpisode, loadMoreEpisodes, {}, close, open, back)
}
