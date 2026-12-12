package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import kotlin.math.roundToInt

@Composable
internal fun playerRowStyle(selected: Boolean = false) =
  (if (selected) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleSmall)
    .copy(fontSize = 15.sp, lineHeight = 20.sp)

@Composable
internal fun PlayerPanelHeader(title: String, caption: String?, actions: PlayerPanelActions, phone: Boolean) {
  val colors = PilotPlayerTokens
  Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
    actions.back?.let { back ->
      IconButton(onClick = back, modifier = Modifier.size(48.dp)) {
        PilotIcon(R.drawable.ic_chevron_left, stringResource(R.string.back), Modifier.size(20.dp), colors.foreground)
      }
    }
    val copy = Modifier.weight(1f).padding(start = if (phone && actions.back == null) 14.dp else 0.dp)
    val titleStyle = if (phone) MaterialTheme.typography.headlineSmall.copy(fontSize = 20.sp, lineHeight = 24.sp)
      else MaterialTheme.typography.titleLarge
    if (phone && LocalDensity.current.fontScale <= 1.3f) {
      Row(copy, horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.semantics { heading() }, style = titleStyle, maxLines = 1, overflow = TextOverflow.Ellipsis)
        caption?.let { Text(it, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall.copy(fontSize = 13.sp),
          color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis) }
      }
    } else Column(copy) {
      Text(title, Modifier.semantics { heading() }, style = titleStyle, maxLines = 2, overflow = TextOverflow.Ellipsis)
      caption?.let { Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis,
        color = if (phone) colors.muted else LocalPilotColors.current.metadata) }
    }
    IconButton(onClick = actions.close, modifier = Modifier.size(48.dp)) {
      PilotIcon(R.drawable.ic_x, stringResource(R.string.close), Modifier.size(20.dp), colors.foreground)
    }
  }
}

internal fun Modifier.playerScrollIndicator(state: LazyListState) = drawBehind {
  val scroll = state.scrollIndicatorState ?: return@drawBehind
  val distance = scroll.contentSize - scroll.viewportSize
  if (distance <= 0 || scroll.viewportSize <= 0) return@drawBehind
  val thumb = (size.height * scroll.viewportSize / scroll.contentSize).coerceIn(minOf(size.height, 18.dp.toPx()), size.height)
  val y = (size.height - thumb) * (scroll.scrollOffset.toFloat() / distance).coerceIn(0f, 1f)
  val width = 5.dp.toPx()
  drawRoundRect(PilotPlayerTokens.foreground.copy(alpha = 0.55f), Offset(size.width - width - 2.dp.toPx(), y),
    Size(width, thumb), CornerRadius(width / 2))
}

@Composable
internal fun EpisodeNavigation(playback: PlaybackUi?, actions: PlayerPanelActions, phone: Boolean) {
  val colors = if (phone) ButtonDefaults.textButtonColors(contentColor = PilotPlayerTokens.foreground,
    containerColor = PilotPlayerTokens.subtle, disabledContainerColor = PilotPlayerTokens.subtle,
    disabledContentColor = PilotPlayerTokens.phoneOff) else ButtonDefaults.textButtonColors()
  Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
    val button = Modifier.weight(1f).heightIn(min = 48.dp)
    TextButton(onClick = actions.previousEpisode, enabled = playback?.canPrevious == true,
      modifier = button, colors = colors, shape = MaterialTheme.shapes.medium) {
      val title = stringResource(R.string.previous_episode)
      if (phone) PilotIcon(R.drawable.ic_player_skip_back, title, Modifier.size(22.dp), LocalContentColor.current)
      else Text(title)
    }
    TextButton(onClick = actions.nextEpisode, enabled = playback?.canNext == true,
      modifier = button, colors = colors, shape = MaterialTheme.shapes.medium) {
      val title = stringResource(R.string.next_episode)
      if (phone) PilotIcon(R.drawable.ic_player_skip_forward, title, Modifier.size(22.dp), LocalContentColor.current)
      else Text(title)
    }
  }
}

@Composable
internal fun PlayerLevel(icon: Int, label: String, value: Int, minimum: Int, enabled: Boolean, phone: Boolean,
  hint: String? = null, change: (Int) -> Unit) {
  val colors = PilotPlayerTokens
  val volumeUnavailable = minimum == 0 && !enabled
  Column(Modifier.fillMaxWidth()) {
    Column(Modifier.padding(horizontal = if (phone) 14.dp else 0.dp)) {
      Row(Modifier.fillMaxWidth().heightIn(min = 26.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        if (phone) {
          PilotIcon(icon, modifier = Modifier.size(21.dp), tint = colors.phoneMeta)
          Spacer(Modifier.weight(1f))
        } else Text(label, Modifier.weight(1f), style = playerRowStyle())
        if (!volumeUnavailable) Text(stringResource(R.string.player_volume_percent, value), style = playerRowStyle())
      }
      if (volumeUnavailable) Text(stringResource(R.string.gesture_volume_unavailable),
        style = MaterialTheme.typography.bodySmall, color = colors.muted)
      else PlayerSlider(value.coerceIn(minimum, 100).toFloat(), change = { change(it.roundToInt()) }, finished = {},
        range = minimum.toFloat()..100f, enabled = enabled, label = label, modifier = Modifier.fillMaxWidth(),
        activeColor = if (phone) colors.active else colors.foreground, inactiveColor = colors.track)
      hint?.let { Text(it, Modifier.padding(bottom = 8.dp), style = MaterialTheme.typography.bodySmall, color = colors.muted) }
    }
    if (phone) HorizontalDivider(color = colors.subtle)
  }
}

@Composable
internal fun PlayerSettingToggle(icon: Int, title: String, detail: String, checked: Boolean, change: (Boolean) -> Unit, phone: Boolean) {
  val colors = PilotPlayerTokens
  Column {
    Row(Modifier.fillMaxWidth().clip(MaterialTheme.shapes.medium)
      .toggleable(checked, role = Role.Switch, onValueChange = change)
      .heightIn(min = 60.dp).padding(horizontal = if (phone) 14.dp else 0.dp, vertical = 4.dp),
      verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
      if (phone) PilotIcon(icon, modifier = Modifier.size(20.dp), tint = colors.phoneMeta)
      Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(title, style = if (phone) playerRowStyle() else MaterialTheme.typography.bodyMedium)
        Text(detail, style = MaterialTheme.typography.bodySmall, color = if (phone) colors.muted else LocalPilotColors.current.metadata)
      }
      if (phone) Box(Modifier.size(40.dp, 24.dp).background(if (checked) colors.active else colors.track, CircleShape).padding(3.dp),
        contentAlignment = if (checked) Alignment.CenterEnd else Alignment.CenterStart) {
        Box(Modifier.size(18.dp).background(if (checked) colors.onControl else colors.foreground, CircleShape))
      } else Switch(checked, onCheckedChange = null)
    }
    if (phone) HorizontalDivider(color = colors.subtle)
  }
}
