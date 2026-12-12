@file:OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)

package io.github.hewel.jellypilot.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.ffi.PlaybackStartPosition
import io.github.hewel.jellypilot.ffi.RemoteControlCommand
import io.github.hewel.jellypilot.ffi.RemoteControlSnapshot
import io.github.hewel.jellypilot.ffi.RemoteControlTarget
import io.github.hewel.jellypilot.ffi.RemoteControlTargetKey
import io.github.hewel.jellypilot.ffi.RemoteControllerStatus
import kotlin.math.roundToInt

internal data class RemoteControllerUiState(
  val snapshot: RemoteControlSnapshot? = null,
  val loading: Boolean = false,
  val failed: Boolean = false,
  val commandFailed: Boolean = false,
  val accepted: Boolean = false,
  val pendingPlay: RemotePlayItem? = null,
  val serverName: String = "",
)

internal data class RemotePlayItem(val itemId: String, val title: String, val position: PlaybackStartPosition)
internal data class RemoteCatalogEpisode(val itemId: String, val code: String?, val title: String, val seriesTitle: String?)

/** A session only reports its item's title. Add catalog labels only for an exact, same-profile item. */
@Composable
internal fun AppUiState.remoteCatalogEpisode(): RemoteCatalogEpisode? {
  val snapshot = remoteController?.snapshot ?: return null
  if (snapshot.scope.profileKey != activeProfileKey) return null
  val itemId = snapshot.targets.firstOrNull { it.key == snapshot.selected }?.nowPlaying?.itemId ?: return null
  return remember(snapshot.scope, itemId, detail, detailPreview, selectedSeasonId, detailItems, featured, items, historyItems, listItems, browser.slots) {
    fun MediaUi?.matches() = this != null && itemType == "Episode" && id == itemId &&
      (artwork == null || artwork.scope == snapshot.scope)
    val child = detailPreview?.takeIf { it.ownerId == detail?.id && it.seasonId == selectedSeasonId }
      ?.item?.takeIf { it.matches() } ?: detailItems.firstOrNull { it.matches() }
      ?: detail?.playbackEpisode?.takeIf { it.matches() }
    val episode = child ?: detail?.takeIf { it.matches() }
      ?: featured.firstNotNullOfOrNull { it.playbackEpisode?.takeIf { candidate -> candidate.matches() } }
      ?: historyItems.firstOrNull { it.matches() } ?: listItems.firstOrNull { it.matches() }
      ?: items.firstOrNull { it.matches() } ?: browser.slots.firstOrNull { it.matches() }
    episode?.let {
      val series = it.seriesTitle ?: detail?.takeIf { it.itemType == "Series" && child != null }?.title
      RemoteCatalogEpisode(it.id, it.episodeCode, it.title, series)
    }
  }
}

@Composable
internal fun RemoteControlScreen(
  state: RemoteControllerUiState,
  onBack: () -> Unit,
  onRefresh: () -> Unit,
  onSelect: (RemoteControlTargetKey) -> Unit,
  onCommand: (ULong, RemoteControlTargetKey, RemoteControlCommand) -> Unit,
  onPlay: (ULong, RemoteControlTargetKey) -> Unit,
  catalogEpisode: RemoteCatalogEpisode? = null,
) {
  val snapshot = state.snapshot
  val loading = state.loading || snapshot?.status == RemoteControllerStatus.LOADING
  val failed = state.failed || snapshot?.status == RemoteControllerStatus.FAILED || snapshot?.error != null
  val ready = !loading && !failed && snapshot?.status == RemoteControllerStatus.READY
  val pending = snapshot?.commandPending == true
  val canRefresh = !loading && snapshot?.refreshing != true && !pending
  val reportedTarget = snapshot?.targets?.firstOrNull { it.key == snapshot.selected }
  var lastReport by remember(snapshot?.scope) { mutableStateOf<RemoteTargetReport?>(null) }
  SideEffect {
    if (ready) lastReport = reportedTarget?.let { RemoteTargetReport(it, catalogEpisode) }
  }
  // Discovery can clear all targets when a refresh fails. Only keep a read-only report for this scope.
  val selected = reportedTarget ?: lastReport?.target?.takeIf { failed }
  val episode = if (reportedTarget == null) lastReport?.episode else catalogEpisode
  var switching by rememberSaveable { mutableStateOf(false) }
  val choosing = selected == null || switching
  val back = { if (switching && selected != null) switching = false else onBack() }
  BackHandler(switching && selected != null, onBack = back)

  Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.TopCenter) {
    Column(Modifier.widthIn(max = 480.dp).fillMaxSize()) {
      Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = back, modifier = Modifier.size(48.dp)) {
          PilotIcon(R.drawable.ic_chevron_left, stringResource(R.string.back), modifier = Modifier.size(20.dp))
        }
        Text(stringResource(R.string.remote_control), Modifier.weight(1f).semantics { heading() },
          style = MaterialTheme.typography.sectionHeading)
        TextButton(onClick = onRefresh, enabled = canRefresh, modifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp),
          contentPadding = PaddingValues(horizontal = 4.dp)) { Text(stringResource(R.string.refresh)) }
      }
      key(choosing) {
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState())
          .padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 32.dp),
          verticalArrangement = Arrangement.spacedBy(20.dp)) {
          if (choosing) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
              Text(stringResource(R.string.remote_devices), Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
              if (state.serverName.isNotBlank()) Text(state.serverName, color = LocalPilotColors.current.metadata,
                style = MaterialTheme.typography.bodyMedium)
              Text(stringResource(R.string.remote_device_scope), color = LocalPilotColors.current.metadata,
                style = MaterialTheme.typography.bodyMedium)
            }
            when {
              loading -> RemoteStatus(R.string.remote_loading, R.string.remote_loading_hint)
              failed -> RemoteStatus(R.string.remote_load_failed, R.string.remote_retry_hint, error = true,
                action = R.string.retry, canRefresh = canRefresh, onRefresh = onRefresh)
              !ready -> RemoteStatus(R.string.remote_inactive)
              snapshot.targets.isEmpty() -> RemoteStatus(R.string.remote_empty, R.string.remote_empty_hint,
                action = R.string.refresh, canRefresh = canRefresh, onRefresh = onRefresh)
            }
            if (!snapshot?.targets.isNullOrEmpty()) {
              Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                snapshot.targets.forEach { target ->
                  RemoteTargetRow(target, selected?.key == target.key, ready && !pending) {
                    if (target.key != selected?.key) onSelect(target.key)
                    switching = false
                  }
                }
              }
              if (ready && state.pendingPlay == null) Text(stringResource(R.string.remote_choose_target),
                color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodySmall)
            }
          } else if (snapshot != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
              PilotIcon(R.drawable.ic_device_tv, modifier = Modifier.size(24.dp), tint = LocalPilotColors.current.metadata)
              Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(remoteDeviceName(selected), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge)
                if (state.serverName.isNotBlank()) Text(state.serverName, color = LocalPilotColors.current.metadata,
                  style = MaterialTheme.typography.bodySmall)
              }
              TextButton(onClick = { switching = true }, enabled = !pending,
                modifier = Modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp),
                contentPadding = PaddingValues(horizontal = 4.dp)) { Text(stringResource(R.string.remote_switch_device)) }
            }
            if (failed) RemoteStatus(R.string.remote_target_failed, R.string.remote_target_retry_hint, error = true,
              action = R.string.retry, canRefresh = canRefresh, onRefresh = onRefresh)
            else if (!ready) RemoteStatus(if (loading) R.string.remote_loading else R.string.remote_inactive)
          }
          state.pendingPlay?.let { item ->
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
              Text(item.title, style = MaterialTheme.typography.titleLarge)
              Text(when (val position = item.position) {
                PlaybackStartPosition.Beginning -> stringResource(R.string.play_from_start)
                PlaybackStartPosition.Resume -> stringResource(R.string.remote_resume_saved)
                is PlaybackStartPosition.At -> stringResource(R.string.remote_start_at, playbackClock(position.seconds))
              }, color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodyMedium)
              if (choosing || snapshot == null) {
                Text(stringResource(R.string.remote_choose_play_target), color = LocalPilotColors.current.metadata,
                  style = MaterialTheme.typography.bodyMedium)
              } else {
                Button(onClick = { onPlay(snapshot.generation, selected.key) },
                  enabled = ready && !pending && selected.capabilities.canPlayNow,
                  modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp), shape = MaterialTheme.shapes.medium,
                  colors = ButtonDefaults.buttonColors(containerColor = LocalPilotColors.current.action, contentColor = MaterialTheme.colorScheme.onPrimary)) {
                  Text(stringResource(R.string.remote_play_on, remoteDeviceName(selected)), textAlign = TextAlign.Center)
                }
                if (!selected.capabilities.canPlayNow) Text(stringResource(R.string.remote_play_unsupported),
                  color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodyMedium)
              }
            }
          }
          when {
            pending -> RemoteStatus(R.string.remote_command_pending)
            state.commandFailed -> RemoteStatus(R.string.remote_command_failed, error = true)
            state.accepted -> RemoteStatus(R.string.remote_command_accepted,
              R.string.remote_command_updating.takeIf { ready && snapshot.refreshing })
          }
          if (!choosing && snapshot != null) {
            RemoteTargetControls(snapshot.generation, selected, episode, current = ready, enabled = ready && !pending, onCommand = onCommand)
          }
        }
      }
    }
  }
}

@Composable
private fun RemoteStatus(title: Int, detail: Int? = null, error: Boolean = false, action: Int? = null,
  canRefresh: Boolean = false, onRefresh: () -> Unit = {}) {
  Column(Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
    verticalArrangement = Arrangement.spacedBy(4.dp)) {
    Text(stringResource(title), style = MaterialTheme.typography.titleSmall,
      color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface)
    detail?.let { Text(stringResource(it), color = LocalPilotColors.current.metadata, style = MaterialTheme.typography.bodyMedium) }
    action?.let {
      FilledTonalButton(onClick = onRefresh, enabled = canRefresh, modifier = Modifier.heightIn(min = 48.dp),
        shape = MaterialTheme.shapes.medium) { Text(stringResource(it)) }
    }
  }
}

@Composable
private fun remoteDeviceName(target: RemoteControlTarget) = target.deviceName.ifBlank { stringResource(R.string.remote_unknown_device) }

@Composable
private fun RemoteTargetRow(target: RemoteControlTarget, selected: Boolean, enabled: Boolean, onSelect: () -> Unit) {
  Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
    .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onSelect)
    .heightIn(min = 64.dp).padding(vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    Box(Modifier.width(40.dp), contentAlignment = Alignment.Center) {
      PilotIcon(R.drawable.ic_device_tv, modifier = Modifier.size(24.dp), tint = LocalPilotColors.current.metadata)
    }
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
      Text(remoteDeviceName(target), style = MaterialTheme.typography.titleMedium)
      val identity = listOfNotNull(target.clientName.takeIf { it.isNotBlank() }, target.userName?.takeIf { it.isNotBlank() })
      if (identity.isNotEmpty()) Text(identity.joinToString(" · "), style = MaterialTheme.typography.bodySmall,
        color = LocalPilotColors.current.metadata)
      Text(target.nowPlaying?.let { remoteMediaTitle(it.title) } ?: stringResource(R.string.remote_no_media),
        style = MaterialTheme.typography.bodyMedium, color = LocalPilotColors.current.body)
    }
    PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(20.dp), tint = LocalPilotColors.current.metadata)
  }
}

@Composable
private fun remoteMediaTitle(title: String) = title.ifBlank { stringResource(R.string.remote_unknown_media_title) }

@Composable
private fun RemoteTargetControls(
  generation: ULong,
  target: RemoteControlTarget,
  catalogEpisode: RemoteCatalogEpisode?,
  current: Boolean,
  enabled: Boolean,
  onCommand: (ULong, RemoteControlTargetKey, RemoteControlCommand) -> Unit,
) {
  val playing = target.nowPlaying
  val capabilities = target.capabilities
  val origin = RemoteCommandOrigin(generation, target.key, playing?.itemId)
  val volume = target.volume?.takeIf { it <= 100u }
  val position = playing?.positionSeconds?.takeIf { it.isFinite() && it >= 0.0 }
  val duration = playing?.durationSeconds?.takeIf { it.isFinite() && it.toFloat().let { value -> value.isFinite() && value > 0f } }
  Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
    if (playing != null) {
      val episode = catalogEpisode?.takeIf { it.itemId == playing.itemId }
      val status = when {
        !current -> R.string.remote_stale_state
        playing.paused == true -> R.string.remote_paused
        playing.paused == false -> R.string.remote_playing
        else -> R.string.remote_state_unknown
      }
      Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        RemoteMediaHeading(remoteMediaTitle(playing.title), episode)
        Text(stringResource(status), color = LocalPilotColors.current.body, style = MaterialTheme.typography.bodyMedium)
      }
      Column {
        if (position != null && duration != null) {
          RemoteControlSlider(origin, position.coerceAtMost(duration).toFloat(), 0f..duration.toFloat(),
            enabled && capabilities.canSeek, stringResource(R.string.seek),
            onCommit = { source, value -> onCommand(source.generation, source.key, RemoteControlCommand.Seek(value.toDouble())) }) { preview, dragging ->
            RemoteTimecodes(position.coerceAtMost(duration), duration)
            if (dragging) Text(stringResource(R.string.remote_seek_preview, playbackClock(preview.toDouble())),
              Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
          }
        } else {
          RemoteUnknownRail()
          RemoteTimecodes(position, duration)
        }
      }
    } else if (current) {
      RemoteStatus(R.string.remote_idle_device, R.string.remote_idle_hint)
    } else {
      RemoteStatus(R.string.remote_stale_state)
    }

    val pause = playing?.paused == false && capabilities.canPause
    val resume = playing?.paused == true && capabilities.canResume
    if (pause || resume || capabilities.canStop) {
      BoxWithConstraints(Modifier.fillMaxWidth()) {
        val stack = maxWidth < 320.dp || LocalDensity.current.fontScale >= 1.35f
        val primary: @Composable (Modifier) -> Unit = { modifier ->
          if (pause || resume) Button(onClick = {
            onCommand(generation, target.key, if (pause) RemoteControlCommand.Pause else RemoteControlCommand.Resume)
          }, enabled = enabled, modifier = modifier.heightIn(min = 56.dp), shape = MaterialTheme.shapes.medium,
            colors = ButtonDefaults.buttonColors(containerColor = LocalPilotColors.current.action, contentColor = MaterialTheme.colorScheme.onPrimary),
            contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)) {
            PilotIcon(if (pause) R.drawable.ic_player_pause else R.drawable.ic_player_play, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
            Text(stringResource(if (pause) R.string.pause else R.string.remote_resume), style = MaterialTheme.typography.titleMedium,
              textAlign = TextAlign.Center)
          }
        }
        val stop: @Composable (Modifier) -> Unit = { modifier ->
          if (capabilities.canStop) FilledTonalButton(onClick = { onCommand(generation, target.key, RemoteControlCommand.Stop) },
            enabled = enabled, modifier = modifier.heightIn(min = 56.dp), shape = MaterialTheme.shapes.medium,
            colors = ButtonDefaults.filledTonalButtonColors(containerColor = MaterialTheme.colorScheme.surfaceContainer,
              contentColor = MaterialTheme.colorScheme.onSurface), contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)) {
            Text(stringResource(R.string.remote_stop), style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
          }
        }
        if (stack || !(pause || resume) || !capabilities.canStop) {
          Column(verticalArrangement = Arrangement.spacedBy(12.dp)) { primary(Modifier.fillMaxWidth()); stop(Modifier.fillMaxWidth()) }
        } else {
          Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) { primary(Modifier.weight(1f)); stop(Modifier.weight(1f)) }
        }
      }
    }
    if (playing != null || target.volume != null || capabilities.canSetVolume) {
      val label = stringResource(R.string.remote_device_volume)
      Column {
        HorizontalDivider(Modifier.padding(bottom = 12.dp), color = MaterialTheme.colorScheme.outlineVariant)
        val heading: @Composable (String) -> Unit = { value ->
          Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Text(value, style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"), color = LocalPilotColors.current.metadata)
          }
        }
        if (volume != null) {
          RemoteControlSlider(origin, volume.toFloat(), 0f..100f, enabled && capabilities.canSetVolume,
            stringResource(R.string.volume),
            onCommit = { source, value -> onCommand(source.generation, source.key, RemoteControlCommand.SetVolume(value.roundToInt().toUInt())) },
            captionAbove = true) { preview, _ -> heading(stringResource(R.string.remote_volume_percent, preview.roundToInt())) }
        } else {
          heading("—")
          RemoteUnknownRail()
        }
      }
    }
    if (current && playing != null && playing.paused == null && position == null && duration == null && volume == null) {
      Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(stringResource(R.string.remote_device_no_report), style = MaterialTheme.typography.bodySmall,
          color = LocalPilotColors.current.metadata)
        if (capabilities.canStop) Text(stringResource(R.string.remote_stop_only), style = MaterialTheme.typography.bodySmall,
          color = LocalPilotColors.current.metadata)
      }
    }
  }
}

@Composable
private fun RemoteMediaHeading(title: String, episode: RemoteCatalogEpisode?) {
  val episodeTitle = episode?.title?.takeIf { it.isNotBlank() } ?: title
  val series = episode?.seriesTitle?.takeIf { it.isNotBlank() }
  val code = episode?.code?.takeIf { it.isNotBlank() }
  val metadataStyle = MaterialTheme.typography.bodyMedium
  val metadata = LocalPilotColors.current.metadata
  BoxWithConstraints(Modifier.fillMaxWidth()) {
    val stack = maxWidth < 320.dp || LocalDensity.current.fontScale >= 1.35f
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
      if (series != null) Text(series, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
      if (code != null && (stack || series == null)) Text(code, style = metadataStyle, color = metadata, softWrap = false)
      if (series == null) Text(episodeTitle, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
      else if (code == null || stack) Text(episodeTitle, style = metadataStyle, color = metadata)
      else Text("$code · $episodeTitle", style = metadataStyle, color = metadata)
    }
  }
}

@Composable
private fun RemoteTimecodes(position: Double?, duration: Double?) {
  val style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum")
  val elapsed = position?.let(::playbackClock) ?: "—"
  val total = duration?.let(::playbackClock) ?: "—"
  val spoken = stringResource(R.string.remote_position_of_duration, elapsed, total)
  Row(Modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = spoken }, horizontalArrangement = Arrangement.SpaceBetween) {
    Text(elapsed, Modifier.weight(1f), style = style, color = LocalPilotColors.current.body)
    Text(total, Modifier.weight(1f), style = style,
      color = LocalPilotColors.current.metadata, textAlign = TextAlign.End)
  }
}

@Composable
private fun RemoteUnknownRail() {
  Box(Modifier.fillMaxWidth().height(48.dp), contentAlignment = Alignment.Center) {
    HorizontalDivider(thickness = 4.dp, color = MaterialTheme.colorScheme.outlineVariant)
  }
}

private data class RemoteTargetReport(val target: RemoteControlTarget, val episode: RemoteCatalogEpisode?)
private data class RemoteCommandOrigin(val generation: ULong, val key: RemoteControlTargetKey, val itemId: String?)
private data class RemoteSliderDrag(val origin: RemoteCommandOrigin, val value: Float, val changed: Boolean = false,
  val released: Boolean = false, val cancelled: Boolean = false)

@Composable
private fun RemoteControlSlider(
  origin: RemoteCommandOrigin,
  value: Float,
  range: ClosedFloatingPointRange<Float>,
  enabled: Boolean,
  label: String,
  onCommit: (RemoteCommandOrigin, Float) -> Unit,
  captionAbove: Boolean = false,
  caption: @Composable (Float, Boolean) -> Unit,
) {
  // Polling cannot move a held preview. A real release is required even when Material ends a cancelled drag.
  var drag by remember { mutableStateOf<RemoteSliderDrag?>(null) }
  val currentOrigin by rememberUpdatedState(origin)
  val currentValue by rememberUpdatedState(value)
  val currentEnabled by rememberUpdatedState(enabled)
  LaunchedEffect(origin, enabled) {
    drag = drag?.let { if (!enabled || it.origin != origin) it.copy(cancelled = true) else it }
  }
  val candidate = drag?.takeIf { it.origin == origin && !it.cancelled && enabled }
  val preview = candidate?.value ?: value
  val previewing = candidate?.changed == true
  Column(Modifier.fillMaxWidth()) {
    if (captionAbove) caption(preview, previewing)
    PlayerSlider(preview.coerceIn(range), change = { next ->
      val capture = drag
      if (enabled && (capture == null || capture.origin == origin && !capture.cancelled)) {
        drag = capture?.copy(value = next, changed = true) ?: RemoteSliderDrag(origin, next, changed = true, released = true)
      }
    }, finished = {
      val capture = drag
      if (capture?.released == true) {
        drag = null
        if (enabled && !capture.cancelled && capture.changed && capture.origin == origin) {
          onCommit(capture.origin, capture.value.coerceIn(range))
        }
      } else if (capture != null) drag = capture.copy(cancelled = true)
    }, range = range, enabled = enabled, label = label, thumbSize = 16.dp,
      activeColor = MaterialTheme.colorScheme.secondary, inactiveColor = MaterialTheme.colorScheme.outlineVariant,
      thumbColor = MaterialTheme.colorScheme.onSurface,
      modifier = Modifier.fillMaxWidth().pointerInput(Unit) {
        var pointer: PointerId? = null
        try {
          awaitPointerEventScope {
            while (true) {
              val changes = awaitPointerEvent(PointerEventPass.Initial).changes
              if (pointer == null) {
                changes.firstOrNull { it.changedToDown() }?.let {
                  pointer = it.id
                  drag = RemoteSliderDrag(currentOrigin, currentValue, cancelled = !currentEnabled)
                }
              }
              val primary = changes.firstOrNull { it.id == pointer }
              if (changes.count { it.pressed } > 1) drag = drag?.copy(cancelled = true)
              if (primary != null && !primary.pressed) {
                pointer = null
                drag = drag?.let { if (primary.changedToUp()) it.copy(released = true) else null }
              }
            }
          }
        } finally { drag = null }
      })
    if (!captionAbove) caption(preview, previewing)
  }
}
