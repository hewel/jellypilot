package io.github.hewel.jellypilot.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R

internal data class PersonalListActions(
  val selectList: (PersonalListKind) -> Unit,
  val openItem: (String) -> Unit,
  val browseLibrary: () -> Unit,
  val remove: (List<String>) -> Unit,
  val undo: () -> Unit,
  val dismissUndo: () -> Unit,
  val loadMore: () -> Unit,
  val retry: () -> Unit = loadMore,
)

@Composable
internal fun ListsScreen(state: AppUiState, model: AppViewModel) = PersonalLists(state, PersonalListActions(
  model::selectList, model::showDetail, { model.navigate(Destination.Library) }, model::removeListItems,
  model::undoListRemoval, model::dismissListUndo, model::loadMoreList,
  model::refreshPersonalList,
))

private data class RestoreNotice(
  val id: Long,
  val kind: PersonalListKind,
  val count: Int,
  val title: String?,
  val episodeCode: String?,
  val confirmed: Boolean = false,
)

@Composable
internal fun PersonalLists(state: AppUiState, actions: PersonalListActions) {
  val backPreview = LocalBackPreview.current
  val kind = state.selectedList
  val watchLater = kind == PersonalListKind.Watchlist
  val undo = state.listUndo
  val busy = state.listBusy || undo?.busy == true
  val loading = state.busy || busy
  val collectionCount = if (watchLater) state.listCount else state.favoriteCount
  val justCleared = undo?.kind == kind && collectionCount == 0 && !state.listHasMore
  val touchExploration = rememberTouchExploration()
  var managing by remember(kind) { mutableStateOf(false) }
  var selected by remember(kind) { mutableStateOf(emptySet<String>()) }
  val watchlistGrid = rememberLazyGridState()
  val favoritesGrid = rememberLazyGridState()
  val grid = if (watchLater) watchlistGrid else favoritesGrid
  val visibleFocus = remember { mutableMapOf<String, FocusRequester>() }
  val emptyFocus = remember { FocusRequester() }
  var focusActive by remember { mutableStateOf(false) }
  var moveFocusAfterRemove by remember { mutableStateOf(false) }
  var moveFocusAfterRestore by remember { mutableStateOf(false) }
  var removedAnchor by rememberSaveable { mutableStateOf<String?>(null) }
  var nextFocus by rememberSaveable { mutableStateOf<String?>(null) }
  var restoreNotice by remember { mutableStateOf<RestoreNotice?>(null) }

  fun closeManagement() {
    managing = false
    selected = emptySet()
  }

  BackHandler(managing && !backPreview) { closeManagement() }
  LaunchedEffect(undo?.id, backPreview) {
    if (backPreview || undo == null || (undo.kind != null && undo.kind != kind)) return@LaunchedEffect
    closeManagement()
    if (!moveFocusAfterRemove) return@LaunchedEffect
    moveFocusAfterRemove = false
    val target = nextFocus
    val index = state.listItems.indexOfFirst { it.id == target }
    if (index >= 0 && target != null && target !in visibleFocus) grid.scrollToItem(index)
    withFrameNanos { }
    if (state.listItems.isEmpty() && state.error == null && !state.listHasMore && (!loading || justCleared)) emptyFocus.requestFocus()
    else target?.let { visibleFocus[it]?.requestFocus() }
  }

  LaunchedEffect(undo?.id, restoreNotice, backPreview) {
    val notice = restoreNotice ?: return@LaunchedEffect
    if (backPreview || notice.confirmed) return@LaunchedEffect
    if (undo != null) {
      if (undo.id != notice.id) restoreNotice = null
      return@LaunchedEffect
    }
    if (moveFocusAfterRestore && notice.kind == kind) {
      val index = state.listItems.indexOfFirst { it.id == removedAnchor }
      if (index >= 0) {
        grid.scrollToItem(index)
        withFrameNanos { }
        removedAnchor?.let { visibleFocus[it]?.requestFocus() }
      }
    }
    moveFocusAfterRestore = false
    restoreNotice = notice.copy(confirmed = true)
  }

  val selectedItems = remember(selected, state.listItems) {
    if (selected.isEmpty()) emptyList() else state.listItems.filter { it.id in selected }
  }
  val restored = restoreNotice?.takeIf { it.confirmed }
  val footer: (@Composable ColumnScope.() -> Unit)? = if (managing || undo != null || restored != null) {
    {
      if (undo != null) {
        val undoKind = undo.kind ?: kind
        val lastItem = if (undoKind == PersonalListKind.Watchlist) state.listCount == 0 else state.favoriteCount == 0
        val message = when {
          undo.count == 1 && lastItem -> stringResource(R.string.browse_removed_last, stringResource(undoKind.title))
          undo.count == 1 -> stringResource(
            if (undoKind == PersonalListKind.Watchlist) R.string.browse_removed_watchlist_single else R.string.browse_removed_favorites_single,
          )
          else -> pluralStringResource(
            if (undoKind == PersonalListKind.Watchlist) R.plurals.browse_removed_watchlist else R.plurals.browse_removed_favorites,
            undo.count, undo.count,
          )
        }
        CollectionUndo(
          undo, message,
          onUndo = {
            moveFocusAfterRestore = focusActive || touchExploration
            restoreNotice = RestoreNotice(undo.id, undoKind, undo.count, undo.itemTitle, undo.episodeCode)
            actions.undo()
          },
          dismiss = { restoreNotice = null; actions.dismissUndo() },
          subtitle = collectionItemLabel(undo.itemTitle, undo.episodeCode),
          enabled = !state.listBusy,
        )
      } else if (restored != null) {
        val message = if (restored.count == 1) stringResource(
          if (restored.kind == PersonalListKind.Watchlist) R.string.browse_restored_watchlist_single else R.string.browse_restored_favorites_single,
        ) else pluralStringResource(
          if (restored.kind == PersonalListKind.Watchlist) R.plurals.browse_restored_watchlist else R.plurals.browse_restored_favorites,
          restored.count, restored.count,
        )
        CollectionNotice(
          restored.id, message, collectionItemLabel(restored.title, restored.episodeCode),
          dismiss = { restoreNotice = null },
        )
      }
      if (managing) ManagementFooter(
        selectedItems.size, if (watchLater) R.string.remove_selected else R.string.unfavorite_selected,
        enabled = selectedItems.isNotEmpty() && !loading && selectedItems.none { it.updating },
      ) {
        restoreNotice = null
        removedAnchor = selectedItems.first().id
        val first = state.listItems.indexOfFirst { it.id in selected }
        nextFocus = state.listItems.subList(first, state.listItems.size).firstOrNull { it.id !in selected }?.id
          ?: state.listItems.subList(0, first).lastOrNull { it.id !in selected }?.id
        moveFocusAfterRemove = focusActive || touchExploration
        actions.remove(selectedItems.map { it.id })
      }
    }
  } else null
  Column(Modifier.fillMaxSize().onFocusChanged { focusActive = it.hasFocus }.focusGroup()) {
    Row(
      Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 12.dp),
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
      val title = when {
        !managing -> R.string.browse_personal_lists_title
        watchLater -> R.string.manage_watchlist
        else -> R.string.manage_favorites
      }
      Text(stringResource(title), Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
      TextButton(
        onClick = {
          if (managing) closeManagement()
          else {
            if (restoreNotice?.confirmed == true) restoreNotice = null
            managing = true
          }
        },
        enabled = managing || (state.listItems.isNotEmpty() && !loading),
        modifier = Modifier.heightIn(min = 48.dp), contentPadding = PaddingValues(horizontal = 8.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary),
      ) { Text(stringResource(if (managing) R.string.done else R.string.manage)) }
    }
    PersonalListTabs(state) {
      if (it != kind) {
        closeManagement()
        actions.selectList(it)
      }
    }
    if (state.listItems.isNotEmpty()) {
      if (loading) BrowseLoading(state.preferences.reducedMotion, Modifier.fillMaxWidth(), inline = true)
      else state.error?.let { BrowseErrorBanner(it, actions.retry) }
    }
    BrowseCollectionBody(Modifier.weight(1f), footer) { bottomPadding ->
      when {
        state.listItems.isNotEmpty() -> BrowsePosterGrid(grid, bottomPadding, topPadding = 0.dp) { titleLines ->
          items(state.listItems, key = { "media:${it.id}" }) { item ->
            val focus = rememberBrowseItemFocus(item.id, visibleFocus)
            Poster(
              item, Modifier.focusRequester(focus),
              selected = if (managing) item.id in selected else null,
              enabled = !managing || (!busy && !item.updating),
              titleLines = titleLines,
            ) {
              if (managing) selected = if (item.id in selected) selected - item.id else selected + item.id
              else actions.openItem(item.id)
            }
          }
          if (state.listHasMore) item(key = "personal-list:load-more", span = { GridItemSpan(maxLineSpan) }) {
            TextButton(onClick = actions.loadMore, enabled = !loading,
              modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(stringResource(R.string.load_more)) }
          }
        }
        loading && !justCleared -> BrowseLoading(state.preferences.reducedMotion, Modifier.fillMaxSize().padding(bottom = bottomPadding))
        state.error != null -> BrowseMessage(state.error, bottomPadding, action = stringResource(R.string.retry), onAction = actions.retry)
        state.listHasMore -> BrowseMessage(
          stringResource(R.string.browse_empty_page), bottomPadding,
          icon = if (watchLater) R.drawable.ic_bookmark else R.drawable.ic_heart,
          action = stringResource(R.string.load_more), onAction = actions.loadMore,
        )
        else -> BrowseMessage(
          stringResource(if (watchLater) R.string.empty_watchlist else R.string.empty_favorites),
          bottomPadding,
          hint = stringResource(if (watchLater) R.string.empty_watchlist_hint else R.string.empty_favorites_hint),
          icon = if (watchLater) R.drawable.ic_bookmark else R.drawable.ic_heart,
          action = stringResource(R.string.browse_library), actionFocus = emptyFocus,
          onAction = actions.browseLibrary,
        )
      }
    }
  }
}

@Composable
private fun PersonalListTabs(state: AppUiState, select: (PersonalListKind) -> Unit) {
  Row(
    Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 16.dp).height(IntrinsicSize.Min).selectableGroup(),
    horizontalArrangement = Arrangement.spacedBy(8.dp),
  ) {
    PersonalListKind.entries.forEach { kind ->
      val active = state.selectedList == kind
      val watchLater = kind == PersonalListKind.Watchlist
      val shape = MaterialTheme.shapes.medium
      val colors = MaterialTheme.colorScheme
      val title = stringResource(kind.title)
      val count = if (watchLater) state.listCount.takeUnless { it == 0 && state.busy } else state.favoriteCount
      Surface(
        modifier = Modifier.weight(1f).fillMaxHeight().heightIn(min = 48.dp).clip(shape)
          .selectable(active, role = Role.Tab) { select(kind) },
        shape = shape,
        color = if (active) colors.primaryContainer else colors.surfaceContainerHigh,
        contentColor = if (active) colors.onPrimaryContainer else LocalPilotColors.current.body,
        border = if (active) BorderStroke(1.dp, colors.secondary) else null,
      ) {
        Row(
          Modifier.padding(horizontal = 8.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        ) {
          if (active) PilotIcon(if (watchLater) R.drawable.ic_bookmark else R.drawable.ic_heart, modifier = Modifier.size(20.dp))
          Text(
            if (count == null) title else stringResource(R.string.browse_tab_count, title, count),
            Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center,
          )
        }
      }
    }
  }
}

@Composable
private fun ManagementFooter(selected: Int, action: Int, enabled: Boolean, remove: () -> Unit) {
  Surface(color = MaterialTheme.colorScheme.background, modifier = Modifier.fillMaxWidth()) {
    val count = stringResource(R.string.selected_count, selected)
    val removeButton: @Composable () -> Unit = {
      FilledTonalButton(
        onClick = remove, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp), shape = MaterialTheme.shapes.medium,
        colors = ButtonDefaults.filledTonalButtonColors(
          containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
          contentColor = MaterialTheme.colorScheme.error,
        ),
      ) { Text(stringResource(action), textAlign = TextAlign.Center) }
    }
    if (LocalDensity.current.fontScale > 1.3f) Column(
      Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
      horizontalAlignment = Alignment.End,
    ) {
      Text(count, Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodyMedium)
      removeButton()
    } else Row(
      Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Text(count, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
      removeButton()
    }
  }
}

