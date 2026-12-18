package io.github.hewel.jellypilot.ui

import android.content.pm.PackageManager
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.LazyGridState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R

@Composable
internal fun LibraryScreen(state: AppUiState, model: AppViewModel, grid: LazyGridState) {
  val dock = LocalBottomNavInset.current
  val reducedMotion = state.preferences.reducedMotion
  val filtered = state.libraryPlayed != PlayedFilter.All || state.libraryFavorites
  Column(Modifier.fillMaxSize()) {
    LibraryControls(state, model::selectLibrary, model::setLibrarySort, model::setLibraryFilters) { model.navigate(Destination.Search) }
    when {
      state.browser.status == BrowseUiStatus.Inactive && state.error != null -> BrowseMessage(
        stringResource(R.string.sdk_request_failed), dock + 16.dp, action = stringResource(R.string.retry), onAction = model::refresh,
      )
      state.browser.status == BrowseUiStatus.Inactive && state.busy -> BrowseLoading(reducedMotion, Modifier.fillMaxSize().padding(bottom = dock))
      state.browser.status == BrowseUiStatus.Inactive && state.libraries.isEmpty() -> BrowseMessage(
        stringResource(R.string.browse_no_libraries), dock + 16.dp, action = stringResource(R.string.retry), onAction = model::refresh,
      )
      else -> BrowserGrid(state.browser, model, grid, reducedMotion) { bottomPadding ->
        BrowseMessage(
          stringResource(R.string.no_results), bottomPadding,
          action = if (filtered) stringResource(R.string.browse_clear_filters) else null,
          onAction = { model.setLibraryFilters(PlayedFilter.All, false) },
        )
      }
    }
  }
}

@Composable
internal fun SearchScreen(state: AppUiState, model: AppViewModel, grid: LazyGridState) {
  val searchFocus = remember { FocusRequester() }
  val keyboard = LocalSoftwareKeyboardController.current
  val context = LocalContext.current
  val isTv = remember(context) { context.packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK) }
  val backPreview = LocalBackPreview.current
  var focusedOnce by rememberSaveable { mutableStateOf(false) }
  LaunchedEffect(backPreview, isTv) {
    if (!backPreview && !focusedOnce && !isTv) {
      searchFocus.requestFocus()
      focusedOnce = true
    }
  }
  val clear = {
    model.search("")
    searchFocus.requestFocus()
    keyboard?.show()
    Unit
  }
  val reducedMotion = state.preferences.reducedMotion
  Column(Modifier.fillMaxSize().imePadding()) {
    Row(
      Modifier.fillMaxWidth().padding(start = 12.dp, end = 16.dp, top = 4.dp, bottom = 12.dp),
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
      IconButton(onClick = model::back, modifier = Modifier.size(48.dp)) {
        PilotIcon(R.drawable.ic_chevron_left, stringResource(R.string.back), Modifier.size(18.dp))
      }
      SearchField(state.searchQuery, model::search, clear, { keyboard?.hide() }, Modifier.weight(1f).focusRequester(searchFocus))
    }
    val showResults = state.searchQuery.isNotBlank() && (state.browser.status == BrowseUiStatus.Ready || state.browser.totalCount > 0u)
    if (showResults) Row(
      Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
      Text(stringResource(R.string.browse_search_results, state.searchQuery), Modifier.weight(1f).semantics { heading() },
        style = MaterialTheme.typography.sectionHeading, maxLines = 2, overflow = TextOverflow.Ellipsis)
      val count = state.browser.totalCount.coerceAtMost(Int.MAX_VALUE.toUInt()).toInt()
      Text(pluralStringResource(R.plurals.items_count, count, count), color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
    }
    if (state.searchQuery.isBlank()) BrowseMessage(
      stringResource(R.string.search_empty), 16.dp, hint = stringResource(R.string.search_empty_hint),
      icon = R.drawable.ic_search, centered = false,
    ) else if (state.browser.status == BrowseUiStatus.Inactive) {
      if (state.error == null) BrowseLoading(reducedMotion, Modifier.fillMaxSize())
      else BrowseMessage(stringResource(R.string.sdk_request_failed), 16.dp, icon = R.drawable.ic_search,
        action = stringResource(R.string.retry), centered = false, onAction = model::refresh)
    } else BrowserGrid(state.browser, model, grid, reducedMotion, topPadding = 12.dp) { bottomPadding ->
      BrowseMessage(stringResource(R.string.search_no_results, state.searchQuery), bottomPadding,
        hint = stringResource(R.string.search_no_results_hint), icon = R.drawable.ic_search,
        action = stringResource(R.string.clear_query), centered = false, onAction = clear)
    }
  }
}

@Composable
private fun SearchField(value: String, onChange: (String) -> Unit, clear: () -> Unit, submit: () -> Unit, modifier: Modifier = Modifier) {
  val label = stringResource(R.string.query_hint)
  val interaction = remember { MutableInteractionSource() }
  val focused by interaction.collectIsFocusedAsState()
  val focusManager = LocalFocusManager.current
  val keyboard = LocalSoftwareKeyboardController.current
  val colors = MaterialTheme.colorScheme
  val shape = MaterialTheme.shapes.medium
  val style = MaterialTheme.typography.bodyLarge.copy(color = colors.onSurface)
  BasicTextField(
    value,
    onChange,
    modifier
      .onPreviewKeyEvent { event ->
        if (event.type == KeyEventType.KeyDown) {
          when (event.key) {
            Key.DirectionUp -> {
              keyboard?.hide()
              focusManager.moveFocus(FocusDirection.Up)
              true
            }
            Key.DirectionDown -> {
              keyboard?.hide()
              focusManager.moveFocus(FocusDirection.Down)
              true
            }
            else -> false
          }
        } else false
      }
      .semantics { contentDescription = label },
    singleLine = true,
    textStyle = style, cursorBrush = SolidColor(colors.primary), interactionSource = interaction,
    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search), keyboardActions = KeyboardActions(onSearch = { submit() }),
    decorationBox = { input ->
      Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).background(colors.surfaceContainerHigh, shape)
          .then(if (focused) Modifier.border(1.dp, colors.primary, shape) else Modifier)
          .padding(start = 12.dp, end = if (value.isEmpty()) 12.dp else 0.dp),
        verticalAlignment = Alignment.CenterVertically,
      ) {
        PilotIcon(R.drawable.ic_search, modifier = Modifier.size(18.dp), tint = LocalPilotColors.current.insetMetadata)
        Spacer(Modifier.width(8.dp))
        Box(Modifier.weight(1f).padding(vertical = 8.dp)) {
          if (value.isEmpty()) Text(label, color = LocalPilotColors.current.insetMetadata, style = style,
            maxLines = 1, overflow = TextOverflow.Ellipsis)
          input()
        }
        if (value.isNotEmpty()) IconButton(onClick = clear, modifier = Modifier.size(48.dp)) {
          PilotIcon(R.drawable.ic_x, stringResource(R.string.clear_query), Modifier.size(18.dp), tint = LocalPilotColors.current.body)
        }
      }
    },
  )
}
