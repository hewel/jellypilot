package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.R

@Composable
internal fun AccountGroup(settings: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
  Surface(
    shape = MaterialTheme.shapes.medium,
    color = if (settings) LocalPilotColors.current.settingsSurface else LocalPilotColors.current.accountSurface,
    border = if (settings) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
  ) {
    Column(Modifier.fillMaxWidth(), content = content)
  }
}

@Composable
internal fun AccountDivider() = HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

@Composable
internal fun AccountLink(
  title: String,
  icon: Int? = null,
  modifier: Modifier = Modifier,
  subtitle: String? = null,
  value: String? = null,
  enabled: Boolean = true,
  settings: Boolean = false,
  accent: Boolean = false,
  destructive: Boolean = false,
  chevron: Boolean = true,
  centered: Boolean = false,
  open: () -> Unit,
) {
  val colors = MaterialTheme.colorScheme
  val palette = LocalPilotColors.current
  val titleColor = when {
    destructive -> colors.error
    accent -> colors.secondary
    settings -> colors.onSurface
    else -> palette.body
  }
  val alpha = if (enabled) 1f else 0.48f
  Row(
    modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = open)
      .heightIn(min = 48.dp).padding(horizontal = if (settings) 12.dp else 16.dp, vertical = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(12.dp),
  ) {
    icon?.let { PilotIcon(it, modifier = Modifier.size(20.dp), tint = (if (accent) titleColor else palette.metadata).copy(alpha = alpha)) }
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
      Text(title, Modifier.fillMaxWidth(),
        style = if (accent) MaterialTheme.typography.labelLarge else MaterialTheme.typography.bodyMedium,
        color = titleColor.copy(alpha = alpha), textAlign = if (centered) TextAlign.Center else TextAlign.Start)
      if (subtitle != null) Text(subtitle, style = MaterialTheme.typography.bodySmall, color = palette.metadata.copy(alpha = alpha))
    }
    if (value != null) Text(value, Modifier.widthIn(max = 120.dp), style = MaterialTheme.typography.bodySmall,
      color = palette.metadata, textAlign = TextAlign.End)
    if (chevron) PilotIcon(R.drawable.ic_chevron_right, modifier = Modifier.size(16.dp), tint = palette.metadata.copy(alpha = alpha))
  }
}

@Composable
internal fun AccountPrimaryButton(
  title: String,
  enabled: Boolean,
  showProgress: Boolean = false,
  onClick: () -> Unit,
) {
  Button(
    onClick, enabled = enabled, modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
    shape = MaterialTheme.shapes.medium,
    colors = ButtonDefaults.buttonColors(containerColor = LocalPilotColors.current.action),
  ) {
    if (showProgress) {
      CircularProgressIndicator(Modifier.size(16.dp), color = LocalContentColor.current, strokeWidth = 2.dp)
      Spacer(Modifier.width(8.dp))
    }
    Text(title, textAlign = TextAlign.Center)
  }
}
