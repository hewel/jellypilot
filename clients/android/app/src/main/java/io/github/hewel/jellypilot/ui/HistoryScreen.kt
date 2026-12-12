package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R

@Composable
internal fun HistoryScreen(state: AppUiState, model: AppViewModel) {
  val backPreview = LocalBackPreview.current
  val scroll = rememberLazyListState()
  val visibleFocus = remember { mutableMapOf<String, FocusRequester>() }
  val emptyFocus = remember { FocusRequester() }
  val undo = state.historyUndo
  val loading = state.busy || state.historyBusy
  val touchExploration = rememberTouchExploration()
  var removedId by remember { mutableStateOf<String?>(null) }
  var nextId by remember { mutableStateOf<String?>(null) }
  var restoring by remember { mutableStateOf(false) }
  var moveFocus by remember { mutableStateOf(false) }
  var focused by remember { mutableStateOf(false) }
  LaunchedEffect(undo?.id, backPreview) {
    if (backPreview || !moveFocus || (undo == null && !restoring)) return@LaunchedEffect
    moveFocus = false
    val restored = undo == null
    val target = if (restored) removedId else nextId
    if (restored) restoring = false
    val index = state.historyItems.indexOfFirst { it.id == target }
    if (index >= 0 && target != null && (restored || target !in visibleFocus)) scroll.scrollToItem(index)
    withFrameNanos { }
    if (undo != null && state.historyItems.isEmpty() && state.error == null && (!loading || !state.historyHasMore)) emptyFocus.requestFocus()
    else target?.let { visibleFocus[it]?.requestFocus() }
  }

  val footer: (@Composable ColumnScope.() -> Unit)? = if (undo == null) null else {
    {
      val title = collectionItemLabel(undo.itemTitle, undo.episodeCode)
      CollectionUndo(
        undo, stringResource(R.string.browse_history_removed_title),
        onUndo = { restoring = true; moveFocus = focused || touchExploration; model.undoHistoryRemoval() },
        dismiss = { restoring = false; moveFocus = false; model.dismissHistoryUndo() },
        subtitle = if (title == null) stringResource(R.string.history_progress_kept)
        else stringResource(R.string.browse_history_removed_detail, title),
        enabled = !state.historyBusy,
      )
    }
  }
  Column(Modifier.fillMaxSize().onFocusChanged { focused = it.hasFocus }.focusGroup()) {
    if (state.historyItems.isNotEmpty()) {
      if (loading) BrowseLoading(state.preferences.reducedMotion, Modifier.fillMaxWidth(), inline = true)
      else state.error?.let { BrowseErrorBanner(it, if (state.historyHasMore) model::loadMoreHistory else model::refreshHistory) }
    }
    BrowseCollectionBody(Modifier.weight(1f), footer) { bottomPadding ->
      when {
        state.historyItems.isNotEmpty() -> BoxWithConstraints(Modifier.fillMaxSize()) {
          val compact = maxWidth < 360.dp || LocalDensity.current.fontScale > 1.3f
          LazyColumn(
            Modifier.fillMaxSize(), state = scroll,
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = bottomPadding),
            verticalArrangement = Arrangement.spacedBy(12.dp),
          ) {
            items(state.historyItems, key = { "media:${it.id}" }) { item ->
              val focus = rememberBrowseItemFocus(item.id, visibleFocus)
              HistoryRow(item, compact, onOpen = { model.showDetail(item.id) }, onPlay = { model.playItem(item.id, item.played) },
                removeFocus = focus, canRemove = !loading && undo?.busy != true) {
                restoring = false
                removedId = item.id
                val index = state.historyItems.indexOfFirst { it.id == item.id }
                nextId = state.historyItems.getOrNull(index + 1)?.id ?: state.historyItems.getOrNull(index - 1)?.id
                moveFocus = focused || touchExploration
                model.removeHistoryItem(item.id)
              }
            }
            if (state.historyHasMore) item(key = "history:load-more") {
              TextButton(onClick = model::loadMoreHistory, enabled = !loading && undo?.busy != true,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) { Text(stringResource(R.string.load_more)) }
            }
          }
        }
        loading && (undo == null || state.historyHasMore) -> BrowseLoading(state.preferences.reducedMotion, Modifier.fillMaxSize().padding(bottom = bottomPadding))
        state.error != null -> BrowseMessage(state.error, bottomPadding, action = stringResource(R.string.retry), onAction = model::refreshHistory)
        else -> {
          val hasMore = state.historyHasMore
          BrowseMessage(
            stringResource(if (hasMore) R.string.browse_empty_page else R.string.empty_history), bottomPadding,
            hint = if (hasMore) null else stringResource(R.string.empty_history_hint),
            action = stringResource(R.string.browse_library), actionFocus = emptyFocus,
            extraAction = if (hasMore) {
              { TextButton(onClick = model::loadMoreHistory, enabled = undo?.busy != true, modifier = Modifier.heightIn(min = 48.dp)) {
                Text(stringResource(R.string.load_more))
              } }
            } else null,
            onAction = { model.navigate(Destination.Library) },
          )
        }
      }
    }
  }
}

@Composable
private fun HistoryRow(
  item: MediaUi,
  compact: Boolean,
  onOpen: () -> Unit,
  onPlay: () -> Unit,
  removeFocus: FocusRequester,
  canRemove: Boolean,
  onRemove: () -> Unit,
) {
  val details: @Composable (Modifier) -> Unit = { modifier ->
    Row(
      modifier.heightIn(min = 48.dp).clip(MaterialTheme.shapes.medium).clickable(role = Role.Button, onClick = onOpen),
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Box(Modifier.width(if (compact) 80.dp else 96.dp).clip(MaterialTheme.shapes.medium)) {
        Artwork(item.backdrop ?: item.artwork, null, Modifier.fillMaxWidth().aspectRatio(16f / 9f), rounded = false)
        if (item.progress > 0f && !item.played) LinearProgressIndicator(
          progress = { item.progress }, modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(3.dp),
          trackColor = Color.White.copy(alpha = 0.24f), gapSize = 0.dp, drawStopIndicator = {},
        )
      }
      Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(item.title, style = MaterialTheme.typography.titleSmall)
        val caption = mediaCaption(item)
        if (caption.isNotEmpty()) Text(caption, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
        if (item.played) Text(stringResource(R.string.watched), style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
        if (!compact && item.overview.isNotBlank()) Text(item.overview, maxLines = 2, overflow = TextOverflow.Ellipsis,
          style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
      }
    }
  }
  val actions: @Composable () -> Unit = {
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
      IconButton(onClick = onPlay, enabled = item.playable, modifier = Modifier.size(48.dp)) {
        PilotIcon(R.drawable.ic_player_play, playbackLabel(item), Modifier.size(20.dp))
      }
      IconButton(onClick = onRemove, enabled = canRemove, modifier = Modifier.focusRequester(removeFocus).size(48.dp)) {
        PilotIcon(R.drawable.ic_trash, stringResource(R.string.remove_history), Modifier.size(20.dp))
      }
    }
  }
  if (compact) Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End) {
    details(Modifier.fillMaxWidth())
    actions()
  } else Row(
    Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
  ) {
    details(Modifier.weight(1f))
    actions()
  }
}
