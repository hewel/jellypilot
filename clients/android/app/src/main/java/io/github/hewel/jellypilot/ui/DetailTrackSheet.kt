@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import java.util.Locale

/** Options carry provider stream indexes, not the active player's mpv track IDs. */
@Composable
internal fun DetailTrackSheet(audio: Boolean, tracks: DetailTracksUi?, close: () -> Unit, retry: () -> Unit, select: (Int?) -> Unit) {
  val enlarged = LocalDensity.current.fontScale > 1.3f
  val options = if (audio) tracks?.audio.orEmpty() else tracks?.subtitles.orEmpty()
  ModalBottomSheet(
    onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp), containerColor = MaterialTheme.colorScheme.surfaceContainer,
    scrimColor = Color.Black.copy(alpha = 0.6f), dragHandle = {
      BottomSheetDefaults.DragHandle(width = 40.dp, height = 4.dp, color = LocalPilotColors.current.metadata)
    },
  ) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
      // Give large text more room without fixing any row to a height that could clip it.
      val contentHeight = if (enlarged) maxHeight * 0.9f else minOf(maxHeight * 0.9f, if (audio) 324.dp else 444.dp)
      Column(Modifier.fillMaxWidth().heightIn(max = contentHeight).padding(horizontal = 16.dp)) {
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
          Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(stringResource(if (audio) R.string.audio_tracks else R.string.subtitle_tracks),
              Modifier.semantics { heading() },
              style = if (LocalConfiguration.current.smallestScreenWidthDp < 600) LocalPilotSheetTitle.current
                else MaterialTheme.typography.titleMedium)
            if (tracks != null && !tracks.busy && tracks.error == null) Text(
              pluralStringResource(if (audio) R.plurals.player_audio_track_count else R.plurals.player_subtitle_track_count, options.size, options.size),
              style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.insetMetadata,
            )
          }
          IconButton(onClick = close) { PilotIcon(R.drawable.ic_x, stringResource(R.string.close)) }
        }
        when {
          tracks == null || tracks.busy -> Box(Modifier.fillMaxWidth().height(104.dp), contentAlignment = Alignment.Center) {
            CircularProgressIndicator()
          }
          tracks.error != null -> LazyColumn(Modifier.weight(1f, fill = false), contentPadding = PaddingValues(vertical = 12.dp)) {
            item { EmptyState(tracks.error, action = stringResource(R.string.retry), onAction = retry) }
          }
          else -> {
            val selection = if (audio) tracks.selectedAudio else tracks.selectedSubtitle
            val controls = if (audio) 1 else 2
            val list = key(tracks.targetId, audio) { rememberLazyListState() }
            LazyColumn(Modifier.weight(1f, fill = false).selectableGroup(), state = list,
              contentPadding = PaddingValues(top = 8.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
              if (!audio) item(key = "off") { DetailTrackRow(stringResource(R.string.subtitles_off), selection == -1) { select(-1) } }
              item(key = "preferences") {
                DetailTrackRow(stringResource(R.string.playback_preferences_default), selection == null) { select(null) }
              }
              items(options, key = { it.index }) { track ->
                val metadata = listOfNotNull(
                  track.language?.takeIf { it.isNotBlank() && !track.label.contains(it, ignoreCase = true) },
                  track.codec?.takeIf { it.isNotBlank() && !track.label.contains(it, ignoreCase = true) }?.uppercase(Locale.ROOT),
                  if (track.isDefault) stringResource(R.string.browse_track_default) else null,
                  if (track.isExternal) stringResource(R.string.browse_track_external) else null,
                ).joinToString(" · ")
                DetailTrackRow(track.label.ifBlank { stringResource(R.string.player_track_number, track.index) },
                  selection == track.index, metadata) { select(track.index) }
              }
              if (options.isEmpty()) item(key = "empty") {
                Text(stringResource(R.string.no_tracks), Modifier.padding(12.dp), color = LocalPilotColors.current.insetMetadata,
                  style = MaterialTheme.typography.bodyMedium)
              }
            }
            // Reserve the hint's space so it cannot repeatedly show/hide around the last row.
            if (options.size + controls > 4) {
              val remaining by remember(list, options.size, controls) { derivedStateOf {
                if (!list.canScrollForward) 0 else {
                  val layout = list.layoutInfo
                  val lastFullyVisible = layout.visibleItemsInfo.lastOrNull { it.offset + it.size <= layout.viewportEndOffset }?.index ?: -1
                  (options.size + controls - maxOf(controls, lastFullyVisible + 1)).coerceAtLeast(0)
                }
              } }
              Box(Modifier.fillMaxWidth().heightIn(min = 40.dp), contentAlignment = Alignment.Center) {
                if (remaining > 0) Text(pluralStringResource(R.plurals.player_tracks_remaining, remaining, remaining),
                  Modifier.padding(vertical = 8.dp), style = MaterialTheme.typography.bodySmall,
                  color = LocalPilotColors.current.insetMetadata, textAlign = TextAlign.Center)
              }
            }
          }
        }
      }
    }
  }
}

@Composable
private fun DetailTrackRow(label: String, selected: Boolean, metadata: String = "", select: () -> Unit) {
  val shape = MaterialTheme.shapes.small
  Row(
    Modifier.fillMaxWidth().heightIn(min = 56.dp).clip(shape)
      .background(if (selected) LocalPilotColors.current.trackSelection else Color.Transparent)
      .selectable(selected, role = Role.RadioButton, onClick = select)
      .padding(horizontal = 12.dp, vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
      Text(label, style = MaterialTheme.typography.bodyLarge.copy(lineHeight = 20.sp), color = MaterialTheme.colorScheme.onSurface)
      if (metadata.isNotBlank()) Text(metadata, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.insetMetadata)
    }
    Box(Modifier.width(24.dp), contentAlignment = Alignment.Center) {
      if (selected) PilotIcon(R.drawable.ic_check, tint = MaterialTheme.colorScheme.onSurface)
    }
  }
}
