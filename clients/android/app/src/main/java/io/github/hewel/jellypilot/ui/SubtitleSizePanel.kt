package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hewel.jellypilot.R
import io.github.hewel.jellypilot.player.PlayerSnapshot
import io.github.hewel.jellypilot.player.PlayerStatus
import io.github.hewel.jellypilot.player.SubtitleTimingAvailability
import kotlin.math.roundToInt

private val PlayerSnapshot.canSizeSubtitles: Boolean
  get() = subtitleSizeAvailable && (status == PlayerStatus.READY || status == PlayerStatus.BUFFERING)

@Composable
internal fun SubtitleActions(snapshot: PlayerSnapshot, focus: Map<PlayerPanel, FocusRequester>, open: (PlayerPanel) -> Unit) {
  val timing = snapshot.subtitleTiming
  val canTime = timing.availability == SubtitleTimingAvailability.AVAILABLE && timing.context != null
  Row(Modifier.fillMaxWidth().drawBehind {
    drawLine(PilotPlayerTokens.subtle, Offset.Zero, Offset(size.width, 0f), 1.dp.toPx())
  }, verticalAlignment = Alignment.CenterVertically) {
    SubtitleAction(R.drawable.ic_subtitle_size, stringResource(R.string.subtitle_size_title),
      if (snapshot.canSizeSubtitles) stringResource(R.string.player_volume_percent, snapshot.subtitleSizePercent) else null,
      Modifier.weight(1f).testTag("subtitle-size-entry").focusRequester(focus.getValue(PlayerPanel.SubtitleSize)),
      open = { open(PlayerPanel.SubtitleSize) })
    VerticalDivider(Modifier.height(16.dp), color = PilotPlayerTokens.subtle)
    SubtitleAction(R.drawable.ic_subtitle_timing, stringResource(R.string.subtitle_timing_title),
      if (canTime) subtitleTimingValue(timing.offsetTenths) else null,
      Modifier.weight(1f).testTag("subtitle-timing-entry").focusRequester(focus.getValue(PlayerPanel.SubtitleTiming)),
      open = { open(PlayerPanel.SubtitleTiming) })
  }
}

@Composable
private fun SubtitleAction(icon: Int, title: String, value: String?, modifier: Modifier, open: () -> Unit) {
  val colors = PilotPlayerTokens
  Row(modifier.clip(MaterialTheme.shapes.medium).clickable(enabled = value != null, role = Role.Button, onClick = open)
    .heightIn(min = 48.dp).padding(horizontal = 4.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally)) {
    PilotIcon(icon, title, Modifier.size(if (icon == R.drawable.ic_subtitle_size) 25.dp else 21.dp),
      if (value == null) colors.phoneOff else colors.foreground)
    if (value != null) {
      Text(value, Modifier.weight(1f, fill = false),
        style = MaterialTheme.typography.titleSmall.copy(fontSize = 13.sp, fontFeatureSettings = "tnum"), color = colors.muted)
      PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(14.dp), tint = colors.muted)
    }
  }
}

@Composable
internal fun SubtitleSizeContent(snapshot: PlayerSnapshot, change: (Int) -> Unit, modifier: Modifier) {
  val size = snapshot.subtitleSizePercent
  val enabled = snapshot.canSizeSubtitles
  val colors = PilotPlayerTokens
  val value = stringResource(R.string.player_volume_percent, size)
  Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) {
    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), horizontalAlignment = Alignment.CenterHorizontally) {
      Box(Modifier.heightIn(min = 52.dp), contentAlignment = Alignment.Center) {
        Text(value, style = MaterialTheme.typography.headlineMedium.copy(fontFeatureSettings = "tnum"))
      }
      Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        SizeStep(false, enabled && size > 50) { change(size - 10) }
        PlayerSlider(size.toFloat(), change = { change(it.roundToInt()) }, finished = {}, range = 50f..200f,
          steps = 14, marker = 100f, enabled = enabled, label = stringResource(R.string.subtitle_size_title),
          modifier = Modifier.weight(1f).semantics { stateDescription = value }, activeColor = colors.active,
          inactiveColor = colors.track, thumbSize = 16.dp)
        SizeStep(true, enabled && size < 200) { change(size + 10) }
      }
      Row(Modifier.fillMaxWidth().padding(horizontal = 46.dp).heightIn(min = 36.dp), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(stringResource(R.string.player_volume_percent, 50), color = colors.muted, style = MaterialTheme.typography.bodySmall)
        Text(stringResource(R.string.player_volume_percent, 200), color = colors.muted, style = MaterialTheme.typography.bodySmall)
      }
      if (snapshot.subtitleSizeFailed || !enabled) {
        Text(stringResource(if (snapshot.subtitleSizeFailed) R.string.subtitle_size_failed else R.string.subtitle_size_unavailable),
          Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = colors.muted, style = MaterialTheme.typography.bodySmall)
      }
    }
    TextButton(onClick = { change(100) }, enabled = enabled && size != 100,
      colors = ButtonDefaults.textButtonColors(contentColor = colors.active, disabledContentColor = colors.phoneOff),
      modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
      PilotIcon(R.drawable.ic_refresh, stringResource(R.string.subtitle_size_reset), Modifier.size(22.dp), LocalContentColor.current)
    }
  }
}

@Composable
private fun SizeStep(increase: Boolean, enabled: Boolean, click: () -> Unit) {
  IconButton(onClick = click, enabled = enabled, modifier = Modifier.size(48.dp)) {
    PilotIcon(if (increase) R.drawable.ic_plus else R.drawable.ic_minus,
      stringResource(if (increase) R.string.subtitle_size_increase else R.string.subtitle_size_decrease),
      Modifier.size(36.dp).background(PilotPlayerTokens.subtle, CircleShape).padding(8.dp),
      if (enabled) PilotPlayerTokens.foreground else PilotPlayerTokens.phoneOff)
  }
}
