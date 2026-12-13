package io.github.hewel.jellypilot.ui

import android.icu.util.ULocale
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.withFrameNanos
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.PictureMode
import io.github.hewel.jellypilot.player.PlayerHost
import io.github.hewel.jellypilot.player.PlayerSnapshot
import io.github.hewel.jellypilot.player.PlayerStatus
import io.github.hewel.jellypilot.player.SubtitleTimingContext
import io.github.hewel.jellypilot.player.TrackKind
import java.text.NumberFormat
import kotlin.math.roundToInt

internal enum class PlayerPanel {
  Audio, Subtitles, SubtitleSize, SubtitleTiming, Queue, Video, More, Speed, Picture, PictureScale, GestureHelp;

  val isSubtitlePreview: Boolean get() = this == SubtitleSize || this == SubtitleTiming
}

internal data class PlayerPanelActions(
  val selectTrack: (TrackKind, Int) -> Unit,
  val selectEpisode: (MediaUi) -> Unit,
  val previousEpisode: () -> Unit,
  val nextEpisode: () -> Unit,
  val loadMoreEpisodes: () -> Unit,
  val setVolume: (Int) -> Unit,
  val close: () -> Unit,
  val open: (PlayerPanel) -> Unit = {},
  val back: (() -> Unit)? = null,
  val setAutoSkip: (Boolean) -> Unit = {},
  val setSpeed: (Double) -> Unit = {},
  val setPictureBrightness: (Int) -> Unit = {},
  val setPictureMode: (PictureMode) -> Unit = {},
  val gesturesEnabled: Boolean = true,
  val setGesturesEnabled: (Boolean) -> Unit = {},
  val setSubtitleTiming: (SubtitleTimingContext, Int) -> Boolean = { _, _ -> false },
  val setSubtitleSize: (Int) -> Unit = {},
)

@Composable
internal fun PlayerPanelContent(
  panel: PlayerPanel,
  snapshot: PlayerSnapshot,
  playback: PlaybackUi?,
  model: AppViewModel,
  close: () -> Unit,
  open: (PlayerPanel) -> Unit = {},
  back: (() -> Unit)? = null,
  restoreRow: PlayerPanel? = null,
) {
  val ui by model.state.collectAsStateWithLifecycle()
  PlayerPanelContent(panel, snapshot, playback, PlayerPanelActions(
    selectTrack = model::selectPlaybackTrack,
    selectEpisode = { model.playItem(it.id, it.played) },
    previousEpisode = { model.previousEpisode() },
    nextEpisode = { model.nextEpisode() },
    loadMoreEpisodes = { model.loadMorePlaybackEpisodes() },
    setVolume = model::setPlaybackVolume,
    close = close,
    open = open,
    back = back,
    setAutoSkip = model::setSessionAutoSkip,
    setSpeed = model.player::speed,
    setPictureBrightness = model.player::pictureBrightness,
    setPictureMode = { model.player.pictureMode(snapshot.generation, it) },
    gesturesEnabled = ui.preferences.playerGestures,
    setGesturesEnabled = model::setPlayerGestures,
    setSubtitleTiming = model.player::subtitleTiming,
    setSubtitleSize = { model.player.subtitleSize(snapshot.generation, it) },
  ), restoreRow = restoreRow)
}

/** The same content is hosted in a portrait sheet or a landscape side panel. */
@Composable
internal fun PlayerPanelContent(
  panel: PlayerPanel,
  snapshot: PlayerSnapshot,
  playback: PlaybackUi?,
  actions: PlayerPanelActions,
  restoreRow: PlayerPanel? = null,
) {
  val displayLocale = ULocale.forLocale(LocalConfiguration.current.locales[0])
  val trackKind = when (panel) {
    PlayerPanel.Audio -> TrackKind.AUDIO
    PlayerPanel.Subtitles -> TrackKind.SUBTITLE
    else -> null
  }
  val tracks = remember(snapshot.tracks, trackKind) {
    if (trackKind == null) emptyList() else snapshot.tracks.filter { it.kind == trackKind }
  }
  val settingsReady = snapshot.status == PlayerStatus.READY || snapshot.status == PlayerStatus.BUFFERING
  val title = stringResource(when (panel) {
    PlayerPanel.Audio -> R.string.player_audio
    PlayerPanel.Subtitles -> R.string.player_subtitles
    PlayerPanel.SubtitleSize -> R.string.subtitle_size_title
    PlayerPanel.SubtitleTiming -> R.string.subtitle_timing_title
    PlayerPanel.Queue -> R.string.player_episodes
    PlayerPanel.Video -> R.string.player_video_details
    PlayerPanel.More -> R.string.player_playback_settings
    PlayerPanel.Speed -> R.string.player_playback_speed
    PlayerPanel.Picture -> R.string.player_gestures_picture_title
    PlayerPanel.PictureScale -> R.string.picture_scale
    PlayerPanel.GestureHelp -> R.string.player_gestures_title
  })
  val caption = when (panel) {
    PlayerPanel.Audio -> pluralStringResource(R.plurals.player_audio_track_count, tracks.size, tracks.size)
    PlayerPanel.Subtitles -> if (tracks.isNotEmpty() && tracks.none { it.isSelected }) stringResource(R.string.player_subtitles_disabled)
      else pluralStringResource(R.plurals.player_subtitle_track_count, tracks.size, tracks.size)
    PlayerPanel.Queue -> playback?.let { ui ->
      ui.seasonNumber?.let { stringResource(R.string.player_season, ui.title, it) } ?: ui.title
    }
    PlayerPanel.SubtitleSize, PlayerPanel.SubtitleTiming -> currentSubtitleLabel(snapshot)
    else -> null
  }
  val listState = key(panel) {
    val initial = remember {
      if (panel == PlayerPanel.Queue && playback != null)
        (playback.queue.indexOfFirst { it.id == playback.currentItemId } - 2).coerceAtLeast(0)
      else 0
    }
    rememberLazyListState(initial)
  }
  val rowFocus = remember { PlayerPanel.entries.associateWith { FocusRequester() } }
  LaunchedEffect(panel, restoreRow) {
    if (panel == PlayerPanel.More && restoreRow != null) {
      val skipRow = if (playback?.autoSkipAvailable == true) 1 else 0
      val index = when (restoreRow) {
        PlayerPanel.Speed -> 1
        PlayerPanel.Picture -> 2
        PlayerPanel.Video -> 3 + skipRow
        else -> 0
      }
      listState.scrollToItem(index)
      withFrameNanos { }
      rowFocus[restoreRow]?.requestFocus()
    } else if (panel == PlayerPanel.Picture && restoreRow != null) {
      listState.scrollToItem(if (restoreRow == PlayerPanel.PictureScale) 1 else 3)
      withFrameNanos { }
      rowFocus.getValue(restoreRow).requestFocus()
    } else if (panel == PlayerPanel.Subtitles && restoreRow != null) {
      withFrameNanos { }
      rowFocus.getValue(restoreRow).requestFocus()
    }
  }
  val wrapper = Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 10.dp, bottom = 12.dp)
  Column(wrapper, verticalArrangement = Arrangement.spacedBy(8.dp)) {
    PlayerPanelHeader(title, caption, actions)
    if (panel == PlayerPanel.Queue) EpisodeNavigation(playback, actions)
    val body = Modifier.weight(1f, fill = false).fillMaxWidth()
    if (panel == PlayerPanel.SubtitleTiming) {
      SubtitleTimingContent(snapshot, actions.setSubtitleTiming, body)
    } else if (panel == PlayerPanel.SubtitleSize) {
      SubtitleSizeContent(snapshot, actions.setSubtitleSize, body)
    } else LazyColumn(
      body.playerScrollIndicator(listState).then(
        if (trackKind != null || panel == PlayerPanel.Speed || panel == PlayerPanel.PictureScale) Modifier.selectableGroup() else Modifier),
      state = listState,
      contentPadding = if (trackKind != null || panel == PlayerPanel.Queue) PaddingValues(end = 12.dp) else PaddingValues(0.dp),
    ) {
      if (trackKind != null) {
        if (trackKind == TrackKind.SUBTITLE) item(key = "subtitles-off") {
          PlayerTrackRow(
            title = stringResource(R.string.subtitles_off),
            metadata = null,
            selected = tracks.none { it.isSelected },
            select = { actions.selectTrack(TrackKind.SUBTITLE, PlayerHost.TRACK_ID_NONE) },
          )
        }
        items(tracks, key = { "${it.kind}:${it.mpvId}" }) { track ->
          val namedTitle = track.title?.trim()?.takeIf { it.isNotEmpty() }
          val language = remember(track.language, displayLocale) {
            track.language?.trim()?.takeIf { it.isNotEmpty() }?.let {
              ULocale.createCanonical(it.replace('-', '_')).getDisplayName(displayLocale).ifBlank { it }
            }
          }
          PlayerTrackRow(
            title = namedTitle ?: language ?: stringResource(R.string.player_track_number, track.mpvId),
            metadata = listOfNotNull(language.takeIf { namedTitle != null }, track.codec,
              if (track.isDefault) stringResource(R.string.player_track_default) else null)
              .filter { it.isNotBlank() }.joinToString(" · ").ifBlank { null },
            selected = track.isSelected,
            select = { actions.selectTrack(trackKind, track.mpvId) },
          )
        }
      } else if (panel == PlayerPanel.Queue) {
        items(playback?.queue.orEmpty(), key = { it.id }) { episode ->
          PlayerTrackRow(
            title = episode.title,
            metadata = listOfNotNull(episode.episodeCode, episode.metadata.takeIf { it.isNotBlank() },
              if (playback?.currentItemId == episode.id) stringResource(R.string.player_current_episode) else null)
              .joinToString(" · ").ifBlank { null },
            selected = playback?.currentItemId == episode.id,
          ) {
            actions.selectEpisode(episode)
            actions.close()
          }
        }
        if (playback?.queueHasMore == true) item(key = "more-episodes") {
          TextButton(onClick = actions.loadMoreEpisodes, enabled = !playback.queueLoading,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
            Text(stringResource(R.string.load_more))
          }
        }
      } else if (panel == PlayerPanel.More) {
        item(key = "volume") { PlayerPanelVolume(snapshot, actions.setVolume) }
        item(key = "speed") {
          PlayerSettingsRow(stringResource(R.string.player_playback_speed),
            playerRateLabel(snapshot.speed),
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Speed)),
            icon = R.drawable.ic_player_speed,
            open = { actions.open(PlayerPanel.Speed) })
        }
        item(key = "picture") {
          PlayerSettingsRow(stringResource(R.string.player_gestures_picture_title), null,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Picture)),
            icon = R.drawable.ic_adjustments,
            open = { actions.open(PlayerPanel.Picture) })
        }
        if (playback?.autoSkipAvailable == true) item(key = "auto-skip") {
          PlayerSettingToggle(R.drawable.ic_player_skip_forward, stringResource(R.string.player_auto_skip_full),
            stringResource(R.string.player_session_only), playback.autoSkipEnabled, actions.setAutoSkip)
        }
        item(key = "video") {
          PlayerSettingsRow(stringResource(R.string.player_video_details), null,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Video)),
            icon = R.drawable.ic_info_circle,
            open = { actions.open(PlayerPanel.Video) })
        }
      } else if (panel == PlayerPanel.Speed) {
        items(listOf(0.75, 1.0, 1.5, 2.0), key = { it }) { rate ->
          PlayerTrackRow(playerRateLabel(rate), null,
            selected = snapshot.speed == rate, minimumHeight = 48.dp, enabled = settingsReady) { actions.setSpeed(rate) }
        }
      } else if (panel == PlayerPanel.Picture) {
        item(key = "brightness") {
          val hint = stringResource(if (snapshot.pictureBrightnessAvailable) R.string.player_picture_only else R.string.player_picture_unavailable)
          PlayerLevel(R.drawable.ic_sun, stringResource(R.string.player_picture_brightness), snapshot.pictureBrightnessPercent,
            minimum = 20, enabled = settingsReady && snapshot.pictureBrightnessAvailable, hint = hint,
            change = actions.setPictureBrightness)
        }
        item(key = "picture-scale") {
          val framing = snapshot.pictureFraming
          val detail = if (framing.manual) stringResource(R.string.picture_scale_manual, (framing.zoom * 100).roundToInt())
            else stringResource(framing.mode.label())
          PlayerSettingsRow(stringResource(R.string.picture_scale), detail,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.PictureScale)),
            icon = R.drawable.ic_arrows_maximize,
            open = { actions.open(PlayerPanel.PictureScale) })
        }
        item(key = "player-gestures") {
          PlayerSettingToggle(R.drawable.ic_player_gestures, stringResource(R.string.player_gestures_title),
            stringResource(R.string.player_gestures_visible_controls), actions.gesturesEnabled, actions.setGesturesEnabled)
        }
        item(key = "gesture-help") {
          PlayerSettingsRow(stringResource(R.string.player_gestures_view_help), null,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.GestureHelp)),
            icon = R.drawable.ic_info_circle,
            open = { actions.open(PlayerPanel.GestureHelp) })
        }
      } else if (panel == PlayerPanel.PictureScale) {
        val framing = snapshot.pictureFraming
        if (framing.failed || framing.manual) item(key = "scale-status") {
          Text(stringResource(if (framing.failed) R.string.picture_scale_failed else R.string.picture_scale_reset),
            style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
        }
        items(PictureMode.entries, key = { it.name }) { mode ->
          val description = when (mode) {
            PictureMode.ORIGINAL -> R.string.picture_scale_original_detail
            PictureMode.SMART -> R.string.picture_scale_smart_detail
            PictureMode.FILL -> R.string.picture_scale_fill_detail
          }
          PlayerTrackRow(stringResource(mode.label()), stringResource(description),
            selected = !framing.manual && framing.mode == mode,
            enabled = settingsReady) { actions.setPictureMode(mode) }
        }
      } else if (panel == PlayerPanel.GestureHelp) {
        items(listOf(
          R.string.player_gestures_tap_title to R.string.player_gestures_tap_detail,
          R.string.player_gestures_double_tap_title to R.string.player_gestures_double_tap_detail,
          R.string.player_gestures_seek_title to R.string.player_gestures_seek_detail,
          R.string.player_gestures_brightness_title to R.string.player_gestures_brightness_detail,
          R.string.player_gestures_volume_title to R.string.player_gestures_volume_detail,
          R.string.player_gestures_hold_title to R.string.player_gestures_hold_detail,
          R.string.player_pinch_title to R.string.player_pinch_detail,
          R.string.player_lock to R.string.player_lock_help,
        ), key = { it.first }) { (heading, detail) ->
          PlayerGestureGuideRow(stringResource(heading), stringResource(detail))
        }
        item(key = "gesture-help-footnote") {
          Column(Modifier.padding(top = 4.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Text(stringResource(R.string.player_gestures_help_footnote),
              style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
          }
        }
      } else {
        item(key = "resolution") {
          val resolution = if (snapshot.videoWidth > 0 && snapshot.videoHeight > 0) {
            stringResource(R.string.video_resolution, snapshot.videoWidth, snapshot.videoHeight)
          } else stringResource(R.string.player_video_resolution_unknown)
          Row(Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            PilotIcon(R.drawable.ic_device_tv, modifier = Modifier.size(22.dp), tint = PilotPlayerTokens.phoneMeta)
            Text(resolution, style = MaterialTheme.typography.titleMedium)
          }
        }
        item(key = "video-hint") {
          Text(stringResource(R.string.video_controls_hint), Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall, color = PilotPlayerTokens.muted)
        }
      }
    }
    if (panel == PlayerPanel.Subtitles) SubtitleActions(snapshot, rowFocus, actions.open)
  }
}

@androidx.annotation.StringRes
private fun PictureMode.label(): Int = when (this) {
  PictureMode.ORIGINAL -> R.string.picture_scale_original
  PictureMode.SMART -> R.string.picture_scale_smart
  PictureMode.FILL -> R.string.picture_scale_fill
}

@Composable
private fun PlayerGestureGuideRow(heading: String, detail: String) {
  val description: @Composable (Modifier) -> Unit = { modifier ->
    Text(detail, modifier, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
  }
  if (LocalDensity.current.fontScale >= 1.3f) {
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
      Text(heading, style = MaterialTheme.typography.titleSmall)
      description(Modifier)
    }
  } else {
    Row(Modifier.fillMaxWidth().heightIn(min = 36.dp).padding(vertical = 4.dp),
      horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
      Text(heading, Modifier.weight(0.44f), style = MaterialTheme.typography.titleSmall.copy(fontSize = 13.sp))
      description(Modifier.weight(0.56f))
    }
  }
}

@Composable
private fun playerRateLabel(speed: Double): String {
  val locale = LocalConfiguration.current.locales[0]
  val number = remember(speed, locale) {
    NumberFormat.getNumberInstance(locale).apply { maximumFractionDigits = 2 }.format(speed)
  }
  return stringResource(R.string.player_speed_value, number)
}

@Composable
private fun PlayerTrackRow(
  title: String,
  metadata: String?,
  selected: Boolean,
  minimumHeight: Dp = 56.dp,
  enabled: Boolean = true,
  select: () -> Unit,
) {
  Row(
    Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
      .background(if (selected) PilotPlayerTokens.phonePanelSelected else Color.Transparent)
      .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = select)
      .heightIn(min = minimumHeight).padding(horizontal = 14.dp, vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
      Text(title, style = playerRowStyle(selected),
        color = when {
          !enabled -> PilotPlayerTokens.phoneOff
          selected -> PilotPlayerTokens.active
          else -> PilotPlayerTokens.foreground
        })
      metadata?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = PilotPlayerTokens.muted) }
    }
    if (selected) PilotIcon(R.drawable.ic_check, modifier = Modifier.size(18.dp), tint = PilotPlayerTokens.active)
  }
}

@Composable
private fun PlayerPanelVolume(snapshot: PlayerSnapshot, change: (Int) -> Unit) {
  val volume = if (snapshot.muted) 0 else snapshot.volumePercent
  PlayerLevel(if (volume == 0) R.drawable.ic_volume_muted else R.drawable.ic_volume_loud,
    stringResource(R.string.volume), volume, minimum = 0, enabled = snapshot.volumeAvailable, change = change)
}

@Composable
private fun PlayerSettingsRow(title: String, detail: String?, modifier: Modifier, icon: Int, open: () -> Unit) {
  val muted = PilotPlayerTokens.muted
  Row(modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button, onClick = open)
    .heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 4.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    PilotIcon(icon, modifier = Modifier.size(20.dp), tint = PilotPlayerTokens.phoneMeta)
    val inline = LocalDensity.current.fontScale <= 1.3f
    Column(Modifier.weight(1f)) {
      Text(title, style = playerRowStyle())
      if (!inline && detail != null) Text(detail, style = MaterialTheme.typography.bodySmall, color = muted)
    }
    if (inline && detail != null) Text(detail, style = MaterialTheme.typography.bodyMedium, color = muted)
    PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(16.dp), tint = muted)
  }
}
