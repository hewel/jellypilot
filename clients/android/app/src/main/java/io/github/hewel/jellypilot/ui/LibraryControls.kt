package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R

@Composable
internal fun LibraryControls(
  state: AppUiState,
  selectLibrary: (String) -> Unit,
  sort: (LibrarySort) -> Unit,
  filter: (PlayedFilter, Boolean) -> Unit,
  search: () -> Unit,
) {
  val phone = isPhoneBrowseLayout()
  var librariesOpen by remember { mutableStateOf(false) }
  var sortOpen by remember { mutableStateOf(false) }
  val density = LocalDensity.current
  val measurer = rememberTextMeasurer()
  val titleStyle = MaterialTheme.typography.headlineSmall
  val sortStyle = MaterialTheme.typography.bodySmall
  val name = state.libraries.firstOrNull { it.id == state.libraryId }?.title ?: stringResource(R.string.library)
  val canSwitchLibrary = state.libraries.size > 1
  val sortLabel = stringResource(state.librarySort.title)
  val browserReady = state.browser.generation != 0L
  val count = state.browser.totalCount.coerceAtMost(Int.MAX_VALUE.toUInt()).toInt()
  val title: @Composable (Modifier) -> Unit = { modifier ->
    Column(modifier) {
      if (canSwitchLibrary) Box {
        TextButton(
          onClick = { librariesOpen = true }, modifier = Modifier.heightIn(min = 48.dp).semantics { heading() },
          contentPadding = PaddingValues(0.dp),
          colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.onSurface),
        ) {
          Text(name, Modifier.weight(1f, fill = false), style = titleStyle)
          Spacer(Modifier.width(6.dp))
          PilotIcon(R.drawable.ic_chevron_down, modifier = Modifier.size(18.dp))
        }
        if (phone) {
          if (librariesOpen) PhoneChoiceSheet(stringResource(R.string.library), { librariesOpen = false }) {
            items(state.libraries, key = { it.id }) { library ->
              PhoneSheetChoiceRow(library.title, library.id == state.libraryId) {
                librariesOpen = false
                selectLibrary(library.id)
              }
            }
          }
        } else DropdownMenu(librariesOpen, { librariesOpen = false }) {
          state.libraries.forEach { library ->
            DropdownMenuItem(
              text = { Text(library.title) }, onClick = { librariesOpen = false; selectLibrary(library.id) },
              trailingIcon = { if (library.id == state.libraryId) PilotIcon(R.drawable.ic_check) },
            )
          }
        }
      } else Text(name, Modifier.semantics { heading() }, style = titleStyle)
      if (count > 0 || state.browser.status == BrowseUiStatus.Ready || state.browser.status == BrowseUiStatus.Empty) {
        val countLabel = if (state.libraryPlayed != PlayedFilter.All || state.libraryFavorites) R.plurals.filtered_count else R.plurals.items_count
        Text(pluralStringResource(countLabel, count, count), color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
      }
    }
  }
  val tools: @Composable RowScope.() -> Unit = {
    IconButton(
      onClick = search,
      modifier = Modifier.size(48.dp).background(MaterialTheme.colorScheme.surfaceContainerLow, MaterialTheme.shapes.medium),
    ) {
      PilotIcon(R.drawable.ic_search, stringResource(R.string.search), Modifier.size(18.dp))
    }
    Box {
      val sortAction = stringResource(R.string.sort_by)
      TextButton(
        onClick = { sortOpen = true }, enabled = browserReady,
        contentPadding = PaddingValues(horizontal = 4.dp),
        modifier = Modifier.heightIn(min = 48.dp).semantics { contentDescription = sortAction },
        colors = ButtonDefaults.textButtonColors(contentColor = LocalPilotColors.current.body),
      ) {
        Text(sortLabel, Modifier.weight(1f, fill = false), style = sortStyle)
        Spacer(Modifier.width(4.dp))
        PilotIcon(R.drawable.ic_sort_descending, modifier = Modifier.size(16.dp))
      }
      if (phone) {
        if (sortOpen) PhoneChoiceSheet(sortAction, { sortOpen = false }) {
          items(LibrarySort.entries) { value ->
            PhoneSheetChoiceRow(stringResource(value.title), value == state.librarySort) {
              sortOpen = false
              sort(value)
            }
          }
        }
      } else DropdownMenu(sortOpen, { sortOpen = false }) {
        LibrarySort.entries.forEach { value ->
          DropdownMenuItem(text = { Text(stringResource(value.title)) }, onClick = { sortOpen = false; sort(value) },
            trailingIcon = { if (value == state.librarySort) PilotIcon(R.drawable.ic_check) })
        }
      }
    }
  }
  Column(
    Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp),
    verticalArrangement = Arrangement.spacedBy(8.dp),
  ) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
      val titleWidth = with(density) { measurer.measure(name, titleStyle).size.width.toDp() }
      val titleMinimum = titleWidth.coerceAtMost(if (density.fontScale > 1.3f) 120.dp else 96.dp) +
        if (canSwitchLibrary) 24.dp else 0.dp
      val toolsWidth = with(density) { measurer.measure(sortLabel, sortStyle).size.width.toDp() } + 84.dp
      if (titleMinimum + toolsWidth > maxWidth) Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        title(Modifier.fillMaxWidth())
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
          horizontalArrangement = Arrangement.spacedBy(8.dp), content = tools)
      } else Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        title(Modifier.weight(1f))
        tools()
      }
    }
    LibraryFilters(state.libraryPlayed, state.libraryFavorites, browserReady, filter)
  }
}

@Composable
private fun LibraryFilters(played: PlayedFilter, favorites: Boolean, enabled: Boolean, change: (PlayedFilter, Boolean) -> Unit) {
  val density = LocalDensity.current
  val labels = PlayedFilter.entries.map { stringResource(it.title) }
  val favoriteLabel = stringResource(R.string.only_favorites)
  val style = MaterialTheme.typography.bodySmall
  val measurer = rememberTextMeasurer()
  val colors = MaterialTheme.colorScheme
  val pilot = LocalPilotColors.current
  val body = if (enabled) pilot.body else pilot.metadata
  val favoriteWidth = with(density) { measurer.measure(favoriteLabel, style).size.width.toDp() } + 56.dp
  val segmentWidth = with(density) {
    (labels.maxOf { measurer.measure(it, style).size.width }.toDp() + 8.dp).coerceAtLeast(48.dp)
  }
  val segments: @Composable (Modifier) -> Unit = { modifier ->
    Box(modifier, contentAlignment = Alignment.Center) {
      Box(Modifier.matchParentSize().padding(vertical = 6.dp).background(pilot.filterSurface, MaterialTheme.shapes.medium))
      Row(Modifier.fillMaxWidth().height(IntrinsicSize.Min).padding(horizontal = 4.dp).selectableGroup()) {
        PlayedFilter.entries.forEachIndexed { index, value ->
          val active = played == value
          Box(
            Modifier.weight(1f).fillMaxHeight().heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
              .selectable(active, enabled = enabled, role = Role.RadioButton) { change(value, favorites) },
            contentAlignment = Alignment.Center,
          ) {
            if (active) Box(Modifier.matchParentSize().padding(vertical = 10.dp)
              .background(colors.primaryContainer, MaterialTheme.shapes.small))
            Text(labels[index], Modifier.padding(horizontal = 4.dp, vertical = 14.dp), style = style,
              textAlign = TextAlign.Center, color = if (active && enabled) colors.secondary else body)
          }
        }
      }
    }
  }
  val favoriteSwitch: @Composable () -> Unit = {
    Row(
      Modifier.heightIn(min = 48.dp).clip(MaterialTheme.shapes.small)
        .toggleable(favorites, enabled = enabled, role = Role.Switch) { change(played, it) },
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
      PilotIcon(if (favorites) R.drawable.ic_heart_filled else R.drawable.ic_heart, modifier = Modifier.size(16.dp), tint = body)
      Text(favoriteLabel, Modifier.weight(1f, fill = false), style = style, color = body)
      Box(Modifier.width(28.dp).height(16.dp).background(if (favorites) pilot.action else pilot.switchOff, CircleShape)) {
        Box(Modifier.align(if (favorites) Alignment.CenterEnd else Alignment.CenterStart)
          .padding(2.dp).size(12.dp).background(colors.onPrimary, CircleShape))
      }
    }
  }
  BoxWithConstraints(Modifier.fillMaxWidth()) {
    if ((density.fontScale > 1.3f && maxWidth < 440.dp) || segmentWidth * 3 + 8.dp + favoriteWidth + 16.dp > maxWidth) {
      Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        segments(Modifier.fillMaxWidth())
        favoriteSwitch()
      }
    } else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
      segments(Modifier.weight(1f, fill = false).widthIn(max = 440.dp))
      favoriteSwitch()
    }
  }
}
