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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class, qualifiers = "w390dp-h844dp")
class PersonalListsInteractionTest {
  @get:Rule val compose = createComposeRule()
  private val context get() = InstrumentationRegistry.getInstrumentation().targetContext
  private fun text(id: Int, vararg args: Any) = context.getString(id, *args)
  private fun movie(id: String, title: String) = MediaUi(id, title, "Movie", "2024", null, "", false, false)

  @Test fun offTabRemovalAndPartialUndoKeepTheCollectionAndOutstandingCountVisible() {
    val state = mutableStateOf(AppUiState(
      favoriteCount = 0, listItems = listOf(movie("saved", "A saved movie")), listCount = 1,
      listUndo = ListUndoUi(7, 1, kind = PersonalListKind.Favorites, itemTitle = "Final favorite"),
    ))
    val actions = PersonalListActions({}, {}, {}, {}, {}, {}, {})
    compose.setContent { MaterialTheme { PersonalLists(state.value, actions) } }
    compose.onNodeWithText(text(R.string.browse_removed_last, text(R.string.favorites))).assertIsDisplayed()
    val failure = text(R.string.sdk_request_failed)
    compose.runOnIdle {
      state.value = state.value.copy(favoriteCount = 1, listUndo = ListUndoUi(8, 2, kind = PersonalListKind.Favorites, error = failure))
    }
    val outstanding = context.resources.getQuantityString(R.plurals.browse_removed_favorites, 2, 2)
    compose.onNodeWithText(outstanding).assertIsDisplayed()
    compose.onNodeWithText(failure).assertIsDisplayed()
    compose.onNodeWithText(text(R.string.undo)).assertIsEnabled()
  }

  @Test fun batchRemovalWaitsForConfirmationAndUndoTargetsTheOriginatingList() {
    val saved = listOf(movie("first", "First saved film"), movie("second", "Second saved film"))
    val favorite = movie("favorite", "One favorite film")
    val state = mutableStateOf(AppUiState(listItems = saved, listCount = saved.size, favoriteCount = 1))
    val removals = mutableListOf<List<String>>()
    var undoRequests = 0
    val actions = PersonalListActions(
      selectList = { kind ->
        state.value = state.value.copy(selectedList = kind, listItems = if (kind == PersonalListKind.Favorites) listOf(favorite) else saved)
      },
      openItem = { error("Management selections must not open Detail") }, browseLibrary = {},
      remove = { ids -> removals += ids; state.value = state.value.copy(listBusy = true) },
      undo = {
        undoRequests++
        state.value = state.value.copy(listUndo = state.value.listUndo?.copy(busy = true))
      },
      dismissUndo = { state.value = state.value.copy(listUndo = null) }, loadMore = {},
    )
    compose.setContent { MaterialTheme { PersonalLists(state.value, actions) } }

    compose.onNodeWithText(text(R.string.manage)).performClick()
    compose.onNodeWithText(saved.first().title).assertIsOff().performClick().assertIsOn()
    compose.onNodeWithText(saved.last().title).assertIsOff().performClick().assertIsOn()
    compose.onNodeWithText(text(R.string.remove_selected)).performClick().assertIsNotEnabled()
    compose.onNodeWithText(saved.first().title).assertExists()
    compose.onNodeWithText(text(R.string.undo)).assertDoesNotExist()
    compose.runOnIdle {
      assertEquals(listOf(saved.map { it.id }), removals)
      state.value = state.value.copy(listItems = emptyList(), listCount = 0, listBusy = false,
        listUndo = ListUndoUi(7, saved.size, kind = PersonalListKind.Watchlist))
    }

    compose.onNodeWithText(text(R.string.empty_watchlist)).assertIsDisplayed()
    compose.onNodeWithText(text(R.string.browse_tab_count, text(R.string.favorites), 1)).performClick().assertIsSelected()
    compose.onNodeWithText(favorite.title).assertIsDisplayed()
    compose.onNodeWithText(text(R.string.undo)).performClick().assertIsNotEnabled()
    compose.runOnIdle {
      assertEquals(1, undoRequests)
      state.value = state.value.copy(listCount = saved.size, listUndo = null)
    }
    val restored = context.resources.getQuantityString(R.plurals.browse_restored_watchlist, saved.size, saved.size)
    compose.onNodeWithText(restored).assertIsDisplayed()
    compose.onNodeWithText(favorite.title).assertIsDisplayed()
    compose.onNodeWithText(text(R.string.browse_tab_count, text(R.string.watchlist), saved.size)).performClick().assertIsSelected()
    compose.onNodeWithText(saved.first().title).assertIsDisplayed()
    compose.onNodeWithText(saved.last().title).assertIsDisplayed()
  }
}
