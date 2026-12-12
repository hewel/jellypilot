package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R

/**
 * Sparse browse grid over the SDK session window. Cells are absolute display
 * indexes; slots the SDK has not delivered render as fixed-height
 * placeholders, and viewport demand is reported back through
 * [AppViewModel.setBrowserDisplayRange].
 */
@Composable
internal fun BrowserGrid(
  browser: BrowserUi,
  model: AppViewModel,
  gridState: LazyGridState,
  reducedMotion: Boolean,
  topPadding: Dp = 16.dp,
  emptyContent: @Composable (bottomPadding: Dp) -> Unit,
) {
  val backPreview = LocalBackPreview.current
  val dock = LocalBottomNavInset.current
  val bottomPadding = dock + 16.dp
  val count = if (browser.isVirtual) browser.totalCount.coerceAtMost(Int.MAX_VALUE.toUInt()).toInt() else browser.slots.size
  // Report the visible window expanded by one viewport on each side, rounded
  // outward to complete rows; the SDK owns page scheduling from this demand.
  LaunchedEffect(gridState, browser.generation, browser.viewportRevision, count, backPreview) {
    if (backPreview) return@LaunchedEffect
    snapshotFlow {
      val visible = gridState.layoutInfo.visibleItemsInfo
      if (visible.isEmpty() || count == 0) return@snapshotFlow null
      val first = visible.minOf { it.index }.toLong()
      if (first >= count) return@snapshotFlow null
      val last = visible.maxOf { it.index }.toLong().coerceAtMost(count.toLong() - 1)
      val rowTop = visible.minOf { it.offset.y }
      val columns = visible.count { it.offset.y == rowTop }.coerceAtLeast(1).toLong()
      val span = visible.size.toLong()
      val start = ((first - span).coerceAtLeast(0) / columns) * columns
      val end = (((last + span + columns) / columns) * columns).coerceAtMost(count.toLong())
      start to end
    }.collect { range ->
      if (range != null) model.setBrowserDisplayRange(browser.generation, browser.viewportRevision, range.first.toUInt(), range.second.toUInt())
    }
  }
  if (count == 0 && browser.status == BrowseUiStatus.Failed) {
    BrowseMessage(
      browser.error ?: stringResource(R.string.sdk_request_failed), bottomPadding,
      action = if (browser.retryable) stringResource(R.string.retry) else null,
      actionEnabled = !browser.retryBusy, onAction = model::retryBrowser,
    )
    return
  }
  if (count == 0 && browser.status == BrowseUiStatus.Loading) {
    BrowseLoading(reducedMotion, Modifier.fillMaxSize().padding(bottom = dock))
    return
  }
  Column(Modifier.fillMaxSize()) {
    if (browser.loadingMore && !browser.refreshing) BrowseLoading(reducedMotion, Modifier.fillMaxWidth(), inline = true)
    // A virtual list's end can be thousands of rows away. Paging failures
    // must remain actionable even when every visible slot is a placeholder.
    (browser.error ?: browser.refreshError)?.let { error ->
      BrowseErrorBanner(error, if (browser.retryable) model::retryBrowser else null, enabled = !browser.retryBusy)
    }
    if (count == 0) emptyContent(bottomPadding)
    else BrowsePosterGrid(gridState, bottomPadding, Modifier.weight(1f), topPadding) { titleLines ->
      items(count, key = { it }) { index ->
        val absolute = index.toUInt()
        val slot = if (absolute >= browser.visibleStart && absolute < browser.loadedEnd) {
          browser.slots.getOrNull((absolute - browser.visibleStart).toInt())
        } else null
        if (slot != null) Poster(slot, titleLines = titleLines) { model.showDetail(slot.id) }
        else PosterPlaceholder(titleLines = titleLines)
      }
    }
  }
}
