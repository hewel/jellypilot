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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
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
  phone: Boolean = false,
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
  ), restoreRow = restoreRow, phone = phone)
}

/** The same content is hosted in a portrait sheet or a landscape side panel. */
@Composable
internal fun PlayerPanelContent(
  panel: PlayerPanel,
  snapshot: PlayerSnapshot,
  playback: PlaybackUi?,
  actions: PlayerPanelActions,
  restoreRow: PlayerPanel? = null,
  phone: Boolean = false,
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
    PlayerPanel.Audio -> if (phone) R.string.player_audio else R.string.audio_tracks
    PlayerPanel.Subtitles -> if (phone) R.string.player_subtitles else R.string.subtitle_tracks
    PlayerPanel.SubtitleSize -> R.string.subtitle_size_title
    PlayerPanel.SubtitleTiming -> R.string.subtitle_timing_title
    PlayerPanel.Queue -> if (phone) R.string.player_episodes else R.string.queue
    PlayerPanel.Video -> if (phone) R.string.player_video_details else R.string.video_options
    PlayerPanel.More -> R.string.player_playback_settings
    PlayerPanel.Speed -> R.string.player_playback_speed
    PlayerPanel.Picture -> if (phone) R.string.player_gestures_picture_title else R.string.player_picture
    PlayerPanel.PictureScale -> R.string.picture_scale
    PlayerPanel.GestureHelp -> R.string.player_gestures_title
  })
  val count = when (panel) {
    PlayerPanel.Audio -> pluralStringResource(R.plurals.player_audio_track_count, tracks.size, tracks.size)
    PlayerPanel.Subtitles -> if (phone && tracks.isNotEmpty() && tracks.none { it.isSelected }) stringResource(R.string.player_subtitles_disabled)
      else pluralStringResource(R.plurals.player_subtitle_track_count, tracks.size, tracks.size)
    PlayerPanel.Queue -> if (phone) playback?.let { ui ->
      ui.seasonNumber?.let { stringResource(R.string.player_season, ui.title, it) } ?: ui.title
    } else playback?.queue?.size?.let { pluralStringResource(R.plurals.items_count, it, it) }
    PlayerPanel.SubtitleSize, PlayerPanel.SubtitleTiming -> if (phone) currentSubtitleLabel(snapshot) else null
    else -> null
  }
  val listState = key(panel) {
    val initial = remember {
      if (phone && panel == PlayerPanel.Queue && playback != null)
        (playback.queue.indexOfFirst { it.id == playback.currentItemId } - 2).coerceAtLeast(0)
      else 0
    }
    rememberLazyListState(initial)
  }
  val rowFocus = remember { PlayerPanel.entries.associateWith { FocusRequester() } }
  LaunchedEffect(panel, restoreRow, phone) {
    if (panel == PlayerPanel.More && restoreRow != null) {
      val skipRow = if (playback?.autoSkipAvailable == true) 1 else 0
      val index = when (restoreRow) {
        PlayerPanel.Speed -> 1
        PlayerPanel.Picture -> 2
        PlayerPanel.Audio -> 3 + skipRow
        PlayerPanel.Video -> (if (phone) 3 else 4) + skipRow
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
  val remainingTracks by remember(listState) {
    derivedStateOf {
      val layout = listState.layoutInfo
      if (!listState.canScrollForward || layout.visibleItemsInfo.isEmpty()) 0
      else {
        val fullyVisibleEnd = layout.visibleItemsInfo.lastOrNull {
          it.offset + it.size <= layout.viewportEndOffset
        }?.index ?: (layout.visibleItemsInfo.first().index - 1)
        (layout.totalItemsCount - fullyVisibleEnd - 1).coerceAtLeast(0)
      }
    }
  }
  val wrapper = if (phone) Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 10.dp, bottom = 12.dp)
    else Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceContainer).padding(16.dp)
  Column(wrapper, verticalArrangement = Arrangement.spacedBy(if (phone) 8.dp else 4.dp)) {
    val remaining = if (phone || trackKind == null) 0 else remainingTracks.coerceAtMost(tracks.size)
    val caption = if (!phone && count != null && remaining > 0) {
      val rest = pluralStringResource(R.plurals.player_tracks_remaining, remaining, remaining)
      stringResource(R.string.player_panel_track_caption, count, rest)
    } else count
    PlayerPanelHeader(title, caption, actions, phone)
    if (phone && panel == PlayerPanel.Queue) EpisodeNavigation(playback, actions, phone = true)
    val body = Modifier.weight(1f, fill = !phone).fillMaxWidth()
    if (panel == PlayerPanel.SubtitleTiming) {
      SubtitleTimingContent(snapshot, actions.setSubtitleTiming, body, phone)
    } else if (panel == PlayerPanel.SubtitleSize) {
      SubtitleSizeContent(snapshot, actions.setSubtitleSize, body)
    } else LazyColumn(
      body.then(if (phone) Modifier.playerScrollIndicator(listState) else Modifier).then(
        if (trackKind != null || panel == PlayerPanel.Speed || panel == PlayerPanel.PictureScale) Modifier.selectableGroup() else Modifier),
      state = listState,
      contentPadding = if (phone && (trackKind != null || panel == PlayerPanel.Queue)) PaddingValues(end = 12.dp) else PaddingValues(0.dp),
      verticalArrangement = Arrangement.spacedBy(if (phone) 0.dp else 8.dp),
    ) {
      if (trackKind != null) {
        if (trackKind == TrackKind.SUBTITLE) item(key = "subtitles-off") {
          PlayerTrackRow(
            title = stringResource(R.string.subtitles_off),
            metadata = null,
            selected = tracks.none { it.isSelected },
            minimumHeight = if (phone) 56.dp else 52.dp,
            phone = phone,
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
              if (phone && track.isDefault) stringResource(R.string.player_track_default) else null)
              .filter { it.isNotBlank() }.joinToString(" · ").ifBlank { null },
            selected = track.isSelected,
            minimumHeight = if (phone) 56.dp else if (trackKind == TrackKind.AUDIO) 64.dp else 52.dp,
            phone = phone,
            select = { actions.selectTrack(trackKind, track.mpvId) },
          )
        }
      } else if (panel == PlayerPanel.Queue) {
        if (!phone) item(key = "episode-navigation") { EpisodeNavigation(playback, actions, phone = false) }
        items(playback?.queue.orEmpty(), key = { it.id }) { episode ->
          PlayerTrackRow(
            title = episode.title,
            metadata = listOfNotNull(episode.episodeCode, episode.metadata.takeIf { it.isNotBlank() },
              if (phone && playback?.currentItemId == episode.id) stringResource(R.string.player_current_episode) else null)
              .joinToString(" · ").ifBlank { null },
            selected = playback?.currentItemId == episode.id,
            minimumHeight = if (phone) 56.dp else 64.dp,
            phone = phone,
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
        item(key = "volume") { PlayerPanelVolume(snapshot, actions.setVolume, phone = phone) }
        item(key = "speed") {
          PlayerSettingsRow(stringResource(R.string.player_playback_speed),
            playerRateLabel(snapshot.speed),
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Speed)), inlineDetail = true,
            icon = if (phone) R.drawable.ic_player_speed else null,
            open = { actions.open(PlayerPanel.Speed) })
        }
        item(key = "picture") {
          PlayerSettingsRow(stringResource(if (phone) R.string.player_gestures_picture_title else R.string.player_picture), null,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Picture)),
            icon = if (phone) R.drawable.ic_adjustments else null,
            open = { actions.open(PlayerPanel.Picture) })
        }
        if (playback?.autoSkipAvailable == true) item(key = "auto-skip") {
          PlayerSettingToggle(R.drawable.ic_player_skip_forward, stringResource(R.string.player_auto_skip_full),
            stringResource(R.string.player_session_only), playback.autoSkipEnabled, actions.setAutoSkip, phone)
        }
        if (!phone) item(key = "audio") {
          val audio = snapshot.tracks.firstOrNull { it.kind == TrackKind.AUDIO && it.isSelected }
          val label = audio?.let { track ->
            track.title?.takeIf { it.isNotBlank() } ?: track.language?.let {
              ULocale.createCanonical(it.replace('-', '_')).getDisplayName(displayLocale)
            } ?: stringResource(R.string.player_track_number, track.mpvId)
          }
          PlayerSettingsRow(stringResource(R.string.audio_tracks),
            listOfNotNull(label, audio?.codec).joinToString(" · ").ifBlank { null },
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Audio)),
            enabled = snapshot.tracks.any { it.kind == TrackKind.AUDIO },
            open = { actions.open(PlayerPanel.Audio) })
        }
        item(key = "video") {
          PlayerSettingsRow(stringResource(R.string.player_video_details), null,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.Video)),
            icon = if (phone) R.drawable.ic_info_circle else null,
            open = { actions.open(PlayerPanel.Video) })
        }
      } else if (panel == PlayerPanel.Speed) {
        items(listOf(0.75, 1.0, 1.5, 2.0), key = { it }) { rate ->
          PlayerTrackRow(playerRateLabel(rate), null,
            selected = snapshot.speed == rate, minimumHeight = 48.dp, phone = phone, enabled = settingsReady) { actions.setSpeed(rate) }
        }
      } else if (panel == PlayerPanel.Picture) {
        item(key = "brightness") {
          val hint = stringResource(if (snapshot.pictureBrightnessAvailable) R.string.player_picture_only else R.string.player_picture_unavailable)
          PlayerLevel(R.drawable.ic_sun, stringResource(R.string.player_picture_brightness), snapshot.pictureBrightnessPercent,
            minimum = 20, enabled = settingsReady && snapshot.pictureBrightnessAvailable, hint = hint,
            phone = phone, change = actions.setPictureBrightness)
        }
        item(key = "picture-scale") {
          val framing = snapshot.pictureFraming
          val detail = if (framing.manual) stringResource(R.string.picture_scale_manual, (framing.zoom * 100).roundToInt())
            else stringResource(framing.mode.label())
          PlayerSettingsRow(stringResource(R.string.picture_scale), detail,
            Modifier.focusRequester(rowFocus.getValue(PlayerPanel.PictureScale)),
            inlineDetail = phone, icon = if (phone) R.drawable.ic_arrows_maximize else null,
            open = { actions.open(PlayerPanel.PictureScale) })
        }
        if (phone) {
          item(key = "player-gestures") {
            PlayerSettingToggle(R.drawable.ic_player_gestures, stringResource(R.string.player_gestures_title),
              stringResource(R.string.player_gestures_visible_controls), actions.gesturesEnabled, actions.setGesturesEnabled, phone)
          }
          item(key = "gesture-help") {
            PlayerSettingsRow(stringResource(R.string.player_gestures_view_help), null,
              Modifier.focusRequester(rowFocus.getValue(PlayerPanel.GestureHelp)),
              icon = R.drawable.ic_info_circle,
              open = { actions.open(PlayerPanel.GestureHelp) })
          }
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
            selected = !framing.manual && framing.mode == mode, minimumHeight = 56.dp, phone = phone,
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
          Row(Modifier.padding(horizontal = if (phone) 14.dp else 0.dp, vertical = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            if (phone) PilotIcon(R.drawable.ic_device_tv, modifier = Modifier.size(22.dp), tint = PilotPlayerTokens.phoneMeta)
            Text(resolution, style = if (phone) MaterialTheme.typography.titleMedium else MaterialTheme.typography.bodyLarge)
          }
        }
        item(key = "video-hint") {
          Text(stringResource(R.string.video_controls_hint), Modifier.padding(horizontal = if (phone) 14.dp else 0.dp, vertical = 8.dp),
            style = MaterialTheme.typography.bodySmall, color = if (phone) PilotPlayerTokens.muted else LocalPilotColors.current.metadata)
        }
        if (!phone) item(key = "volume") { PlayerPanelVolume(snapshot, actions.setVolume) }
      }
    }
    if (panel == PlayerPanel.Subtitles) {
      if (phone) SubtitleActions(snapshot, rowFocus, actions.open)
      else SubtitleTimingEntry(snapshot.subtitleTiming, Modifier.focusRequester(rowFocus.getValue(PlayerPanel.SubtitleTiming)),
        open = { actions.open(PlayerPanel.SubtitleTiming) })
    }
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
  minimumHeight: Dp,
  phone: Boolean = false,
  enabled: Boolean = true,
  select: () -> Unit,
) {
  Row(
    Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
      .background(when {
        !selected -> Color.Transparent
        phone -> PilotPlayerTokens.phonePanelSelected
        else -> MaterialTheme.colorScheme.primaryContainer
      })
      .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = select)
      .heightIn(min = minimumHeight).padding(horizontal = if (phone) 14.dp else 12.dp, vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(10.dp),
    verticalAlignment = Alignment.CenterVertically,
  ) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(if (phone) 3.dp else 0.dp)) {
      Text(title, style = if (!phone) MaterialTheme.typography.bodyLarge else playerRowStyle(selected),
        color = when {
          !enabled -> if (phone) PilotPlayerTokens.phoneOff else LocalPilotColors.current.metadata
          !phone -> MaterialTheme.colorScheme.onSurface
          selected -> PilotPlayerTokens.active
          else -> PilotPlayerTokens.foreground
        })
      metadata?.let {
        Text(it, style = MaterialTheme.typography.bodySmall,
          color = if (phone) PilotPlayerTokens.muted else LocalPilotColors.current.metadata)
      }
    }
    if (phone && selected) {
      PilotIcon(R.drawable.ic_check, modifier = Modifier.size(20.dp).background(PilotPlayerTokens.active, CircleShape)
        .padding(3.dp), tint = PilotPlayerTokens.onControl)
    } else if (selected) Icon(painterResource(R.drawable.ic_check), contentDescription = null,
      modifier = Modifier.size(24.dp), tint = MaterialTheme.colorScheme.secondary)
    else if (!phone) Spacer(Modifier.size(24.dp))
  }
}

@Composable
private fun PlayerPanelVolume(snapshot: PlayerSnapshot, change: (Int) -> Unit, phone: Boolean = false) {
  val label = stringResource(R.string.volume)
  if (phone) {
    val volume = if (snapshot.muted) 0 else snapshot.volumePercent
    PlayerLevel(if (volume == 0) R.drawable.ic_volume_muted else R.drawable.ic_volume_loud, label, volume,
      minimum = 0, enabled = snapshot.volumeAvailable, phone = true, change = change)
    return
  }
  Column {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically,
      horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      Text(label, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
      if (snapshot.volumeAvailable) Text(if (snapshot.muted || snapshot.volumePercent == 0) stringResource(R.string.gesture_muted)
        else stringResource(R.string.player_volume_percent, snapshot.volumePercent),
        style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
    }
    if (!snapshot.volumeAvailable) Text(stringResource(R.string.gesture_volume_unavailable),
      style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
    else Slider(snapshot.volumePercent.coerceIn(0, 100).toFloat(), { change(it.toInt()) },
      modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).semantics { contentDescription = label },
      valueRange = 0f..100f)
  }
}

@Composable
private fun PlayerSettingsRow(title: String, detail: String?, modifier: Modifier = Modifier,
  enabled: Boolean = true, inlineDetail: Boolean = false, icon: Int? = null, open: () -> Unit) {
  val phone = icon != null
  val muted = if (phone) PilotPlayerTokens.muted else LocalPilotColors.current.metadata
  Row(modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable(enabled = enabled, role = Role.Button, onClick = open)
    .heightIn(min = if (phone) 48.dp else 52.dp).padding(horizontal = if (phone) 14.dp else 0.dp, vertical = 4.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
    icon?.let { PilotIcon(it, modifier = Modifier.size(20.dp), tint = PilotPlayerTokens.phoneMeta) }
    val inline = inlineDetail && LocalDensity.current.fontScale <= 1.3f
    Column(Modifier.weight(1f)) {
      Text(title, style = if (phone) playerRowStyle() else MaterialTheme.typography.bodyMedium,
        color = if (enabled) MaterialTheme.colorScheme.onSurface else muted)
      if (!inline) detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = muted) }
    }
    if (inline) detail?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = muted) }
    PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(if (phone) 16.dp else 24.dp), tint = muted)
  }
}
