package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.BuildConfig
import io.github.hewel.jellypilot.R

@Composable
internal fun AccountSettings(state: AppUiState, open: (AccountPage) -> Unit) {
  BoxWithConstraints(Modifier.fillMaxSize()) {
    val viewportHeight = maxHeight
    Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).heightIn(min = viewportHeight)
      .padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(24.dp)) {
      SettingsSection(stringResource(R.string.account_playback_group)) {
        AccountLink(stringResource(R.string.playback_preferences), settings = true) { open(AccountPage.Playback) }
        AccountDivider()
        AccountLink(stringResource(R.string.subtitle_tracks), settings = true) { open(AccountPage.Subtitles) }
        AccountDivider()
        AccountLink(stringResource(R.string.watch_history), settings = true) { open(AccountPage.History) }
      }
      SettingsSection(stringResource(R.string.account_general_group)) {
        AccountLink(stringResource(R.string.appearance), value = stringResource(state.preferences.theme.title), settings = true) {
          open(AccountPage.Appearance)
        }
        AccountDivider()
        AccountLink(stringResource(R.string.storage), settings = true) { open(AccountPage.Storage) }
        AccountDivider()
        AccountLink(stringResource(R.string.diagnostics), settings = true) { open(AccountPage.Diagnostics) }
      }
      Spacer(Modifier.weight(1f))
      Text(stringResource(R.string.account_version, BuildConfig.VERSION_NAME), Modifier.fillMaxWidth().padding(bottom = 4.dp),
        style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata, textAlign = TextAlign.Center)
    }
  }
}

@Composable
internal fun SettingsSection(title: String, content: @Composable ColumnScope.() -> Unit) {
  Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    Text(title, Modifier.padding(horizontal = 4.dp).semantics { heading() }, style = MaterialTheme.typography.bodySmall,
      color = LocalPilotColors.current.metadata)
    AccountGroup(settings = true, content = content)
  }
}
