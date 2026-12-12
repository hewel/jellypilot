package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R
import kotlinx.coroutines.delay

@Composable
internal fun collectionItemLabel(title: String?, episodeCode: String?): String? = when {
  title == null -> null
  episodeCode == null -> title
  else -> stringResource(R.string.browse_title_episode, title, episodeCode)
}

@Composable
internal fun CollectionUndo(
  undo: ListUndoUi,
  message: String,
  onUndo: () -> Unit,
  dismiss: () -> Unit,
  subtitle: String? = null,
  enabled: Boolean = true,
) = CollectionNotice(
  undo.id, message, subtitle,
  onUndo = onUndo, dismiss = dismiss, enabled = enabled && !undo.busy, error = undo.error,
)

@Composable
internal fun CollectionNotice(
  id: Long,
  message: String,
  subtitle: String?,
  dismiss: () -> Unit,
  onUndo: (() -> Unit)? = null,
  enabled: Boolean = true,
  error: String? = null,
) = key(id) {
  val expires = error == null
  val backPreview = LocalBackPreview.current
  val touchExploration = rememberTouchExploration()
  val onDismiss by rememberUpdatedState(dismiss)
  var focused by remember { mutableStateOf(false) }
  var remaining by rememberSaveable { mutableLongStateOf(8_000L) }
  LaunchedEffect(focused, touchExploration, backPreview, enabled, expires) {
    if (!focused && !touchExploration && !backPreview && enabled && expires) {
      while (remaining > 0) {
        delay(250)
        remaining -= 250
      }
      onDismiss()
    }
  }
  Surface(
    modifier = Modifier.widthIn(max = 520.dp).fillMaxWidth().padding(horizontal = 16.dp)
      .semantics { liveRegion = LiveRegionMode.Polite }.onFocusChanged { focused = it.hasFocus }.focusGroup(),
    shape = MaterialTheme.shapes.medium, color = MaterialTheme.colorScheme.surfaceContainerHigh,
    shadowElevation = 6.dp,
  ) {
    val text: @Composable (Modifier) -> Unit = { modifier ->
      Column(modifier, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(message, style = MaterialTheme.typography.titleSmall)
        if (error != null) Text(error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        if (subtitle != null) Text(subtitle, color = LocalPilotColors.current.body,
          style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
      }
    }
    val close: @Composable () -> Unit = {
      IconButton(onClick = dismiss, enabled = enabled, modifier = Modifier.size(48.dp)) {
        PilotIcon(R.drawable.ic_x, stringResource(R.string.close), Modifier.size(18.dp))
      }
    }
    val undoButton: @Composable () -> Unit = {
      if (onUndo != null) TextButton(
        onClick = onUndo, enabled = enabled, modifier = Modifier.heightIn(min = 48.dp),
        contentPadding = PaddingValues(horizontal = 8.dp), colors = ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.secondary),
      ) { Text(stringResource(R.string.undo)) }
    }
    BoxWithConstraints(Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp)) {
      if (onUndo != null && LocalDensity.current.fontScale > 1.3f && maxWidth < 400.dp) {
        Column(horizontalAlignment = Alignment.End) {
          Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            text(Modifier.weight(1f))
            close()
          }
          undoButton()
        }
      } else Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        text(Modifier.weight(1f))
        undoButton()
        close()
      }
    }
  }
}
