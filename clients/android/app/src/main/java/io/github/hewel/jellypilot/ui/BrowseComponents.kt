package io.github.hewel.jellypilot.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R

@Composable
internal fun BrowsePosterGrid(
  state: LazyGridState,
  bottomPadding: Dp,
  modifier: Modifier = Modifier,
  topPadding: Dp = 16.dp,
  content: LazyGridScope.(titleLines: Int) -> Unit,
) {
  BoxWithConstraints(modifier.fillMaxSize()) {
    val largeText = LocalDensity.current.fontScale > 1.3f
    val narrow = maxWidth < 360.dp
    val columns = when {
      maxWidth >= 520.dp -> GridCells.Adaptive(if (largeText) 160.dp else 112.dp)
      narrow || largeText -> GridCells.Fixed(2)
      else -> GridCells.Fixed(3)
    }
    LazyVerticalGrid(
      columns = columns, state = state, modifier = Modifier.fillMaxSize(),
      contentPadding = PaddingValues(start = 16.dp, top = topPadding, end = 16.dp, bottom = bottomPadding),
      horizontalArrangement = Arrangement.spacedBy(12.dp),
      verticalArrangement = Arrangement.spacedBy(if (largeText) 24.dp else 12.dp),
    ) { content(if (narrow || largeText) 2 else 1) }
  }
}

@Composable
internal fun BrowseMessage(
  title: String,
  bottomPadding: Dp,
  modifier: Modifier = Modifier,
  hint: String? = null,
  @DrawableRes icon: Int = R.drawable.ic_movie,
  action: String? = null,
  actionEnabled: Boolean = true,
  actionFocus: FocusRequester? = null,
  centered: Boolean = true,
  extraAction: (@Composable () -> Unit)? = null,
  onAction: () -> Unit = {},
) {
  BoxWithConstraints(modifier.fillMaxSize()) {
    Column(
      Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).heightIn(min = if (centered) maxHeight else 0.dp)
        .padding(start = 24.dp, end = 24.dp, top = if (centered) 16.dp else 48.dp, bottom = bottomPadding),
      horizontalAlignment = Alignment.CenterHorizontally,
      verticalArrangement = Arrangement.spacedBy(12.dp, if (centered) Alignment.CenterVertically else Alignment.Top),
    ) {
      Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.large) {
        Box(Modifier.size(64.dp), contentAlignment = Alignment.Center) {
          PilotIcon(icon, modifier = Modifier.size(28.dp), tint = LocalPilotColors.current.body)
        }
      }
      Text(title, Modifier.widthIn(max = 480.dp).semantics { heading() }, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
      if (hint != null) Text(hint, Modifier.widthIn(max = 480.dp), style = MaterialTheme.typography.bodyMedium,
        color = LocalPilotColors.current.metadata, textAlign = TextAlign.Center)
      if (action != null) Button(
        onClick = onAction, enabled = actionEnabled,
        modifier = (if (actionFocus == null) Modifier else Modifier.focusRequester(actionFocus)).heightIn(min = 48.dp),
        shape = MaterialTheme.shapes.medium,
        colors = ButtonDefaults.buttonColors(containerColor = LocalPilotColors.current.action, contentColor = MaterialTheme.colorScheme.onPrimary),
      ) { Text(action, textAlign = TextAlign.Center) }
      extraAction?.invoke()
    }
  }
}

@Composable
internal fun BrowseLoading(reducedMotion: Boolean, modifier: Modifier = Modifier, inline: Boolean = false) {
  val label = stringResource(R.string.loading)
  when {
    reducedMotion -> Box(modifier, contentAlignment = Alignment.Center) {
      Text(label, Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
    }
    inline -> LinearProgressIndicator(modifier.semantics { contentDescription = label })
    else -> Box(modifier, contentAlignment = Alignment.Center) {
      CircularProgressIndicator(Modifier.semantics { contentDescription = label })
    }
  }
}

@Composable
internal fun BrowseErrorBanner(message: String, retry: (() -> Unit)?, enabled: Boolean = true) {
  Surface(color = MaterialTheme.colorScheme.errorContainer) {
    Row(
      Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 4.dp)
        .semantics { liveRegion = LiveRegionMode.Polite },
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
      Text(message, Modifier.weight(1f), color = MaterialTheme.colorScheme.onErrorContainer, style = MaterialTheme.typography.bodySmall)
      if (retry != null) TextButton(onClick = retry, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
        colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onErrorContainer)) { Text(stringResource(R.string.retry)) }
    }
  }
}

@Composable
internal fun BrowseCollectionBody(
  modifier: Modifier = Modifier,
  footer: (@Composable ColumnScope.() -> Unit)?,
  content: @Composable (bottomPadding: Dp) -> Unit,
) {
  val dock = LocalBottomNavInset.current
  val density = LocalDensity.current
  var overlayHeight by remember { mutableIntStateOf(0) }
  // The list stays edge-to-edge while its last item can scroll clear of every fixed control.
  val footerInset = dock + 12.dp
  val bottomPadding = if (footer == null) dock + 16.dp else maxOf(footerInset, with(density) { overlayHeight.toDp() }) + 12.dp
  Box(modifier.fillMaxSize()) {
    content(bottomPadding)
    if (footer != null) Column(
      Modifier.align(Alignment.BottomCenter).fillMaxWidth().onSizeChanged { overlayHeight = it.height }.padding(bottom = footerInset),
      horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp), content = footer,
    )
  }
}

@Composable
internal fun rememberBrowseItemFocus(id: String, visible: MutableMap<String, FocusRequester>): FocusRequester {
  val focus = remember(id) { FocusRequester() }
  DisposableEffect(id, focus, visible) {
    visible[id] = focus
    onDispose { if (visible[id] === focus) visible.remove(id) }
  }
  return focus
}
