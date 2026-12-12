package io.github.hewel.jellypilot.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import io.github.hewel.jellypilot.AppViewModel
import io.github.hewel.jellypilot.R

@Composable
internal fun AccountScreen(state: AppUiState, model: AppViewModel) {
  val page = state.accountPage
  val actions = AccountActions(
    model::openAccountPage, model::activate, model::disconnect, model::signOut, model::addAccount,
    model::updatePreferences, model::retryCleanup, model::retryWatchlistCleanup, model::retryConnectionCheck,
    model::openRemoteController, { model.navigate(Destination.Lists) },
  )
  Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
    val width = if (page == AccountPage.History) Modifier else Modifier.widthIn(max = 560.dp)
    Column(width.fillMaxSize()) {
      val root = page == AccountPage.Overview
      Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = if (root) 8.dp else 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        if (!root) IconButton(onClick = model::back, modifier = Modifier.size(48.dp)) {
          PilotIcon(R.drawable.ic_chevron_left, stringResource(R.string.back), tint = LocalPilotColors.current.metadata)
        }
        Text(stringResource(page.title), Modifier.weight(1f).semantics { heading() },
          style = if (root) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.sectionHeading)
      }
      when (page) {
        AccountPage.Overview -> AccountOverview(state, actions)
        AccountPage.Settings -> AccountSettings(state, model::openAccountPage)
        AccountPage.CurrentAccount -> CurrentAccount(state, actions)
        AccountPage.Connections -> AccountOverview(state, actions, connectionsOnly = true)
        AccountPage.Appearance -> AppearanceSettings(state.preferences, model::updatePreferences)
        AccountPage.Playback -> PlaybackSettings(state.preferences, model::updatePreferences)
        AccountPage.Subtitles -> SubtitleSettings(state.preferences, model::updatePreferences)
        AccountPage.Storage -> StorageSettings(model)
        AccountPage.Diagnostics -> Diagnostics(model)
        AccountPage.History -> HistoryScreen(state, model)
      }
    }
  }
}

@Composable
private fun SettingsBody(content: @Composable ColumnScope.() -> Unit) {
  Column(Modifier.fillMaxWidth().imePadding().verticalScroll(rememberScrollState()).padding(16.dp),
    verticalArrangement = Arrangement.spacedBy(20.dp), content = content)
}

@Composable
private fun AppearanceSettings(preferences: PreferencesUi, change: (PreferencesUi) -> Unit) {
  SettingsBody {
    ChoiceSetting(stringResource(R.string.theme), ThemePreference.entries, preferences.theme, { stringResource(it.title) }) {
      change(preferences.copy(theme = it))
    }
    ChoiceSetting(stringResource(R.string.language), LanguagePreference.entries, preferences.language, { stringResource(it.title) }) {
      change(preferences.copy(language = it))
    }
    AccountGroup(settings = true) {
      SettingToggle(stringResource(R.string.reduced_motion), preferences.reducedMotion, stringResource(R.string.reduced_motion_hint)) {
        change(preferences.copy(reducedMotion = it))
      }
    }
  }
}

@Composable
private fun PlaybackSettings(preferences: PreferencesUi, change: (PreferencesUi) -> Unit) {
  var targetName by rememberSaveable(preferences.targetName) { mutableStateOf(preferences.targetName) }
  SettingsBody {
    AccountGroup(settings = true) {
      SettingToggle(stringResource(R.string.auto_play_next), preferences.autoPlayNext) { change(preferences.copy(autoPlayNext = it)) }
      AccountDivider()
      SettingToggle(stringResource(R.string.original_audio), preferences.preferOriginalAudio) { change(preferences.copy(preferOriginalAudio = it)) }
      AccountDivider()
      SettingToggle(stringResource(R.string.remember_season_volume), preferences.rememberSeasonVolume) { change(preferences.copy(rememberSeasonVolume = it)) }
    }
    ChoiceSetting(stringResource(R.string.intro_mode), IntroPreference.entries, preferences.introMode, { stringResource(it.title) }) {
      change(preferences.copy(introMode = it))
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
      OutlinedTextField(targetName, { targetName = it }, Modifier.fillMaxWidth(), singleLine = true,
        label = { Text(stringResource(R.string.target_name)) }, supportingText = { Text(stringResource(R.string.target_name_hint)) })
      AccountPrimaryButton(stringResource(R.string.save), enabled = targetName.isNotBlank()) {
        change(preferences.copy(targetName = targetName.trim()))
      }
    }
  }
}

@Composable
private fun SubtitleSettings(preferences: PreferencesUi, change: (PreferencesUi) -> Unit) {
  var languages by rememberSaveable(preferences.preferredSubtitleLanguage) { mutableStateOf(preferences.preferredSubtitleLanguage) }
  SettingsBody {
    OutlinedTextField(languages, { languages = it }, Modifier.fillMaxWidth(), singleLine = true,
      label = { Text(stringResource(R.string.subtitle_language)) }, supportingText = { Text(stringResource(R.string.language_hint)) })
    AccountPrimaryButton(stringResource(R.string.save), enabled = true) {
      change(preferences.copy(preferredSubtitleLanguage = languages.trim()))
    }
  }
}

@Composable
private fun StorageSettings(model: AppViewModel) {
  SettingsBody {
    SettingsSection(stringResource(R.string.image_cache)) {
      Text(stringResource(R.string.image_cache_hint), Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium,
        color = LocalPilotColors.current.metadata)
      AccountDivider()
      AccountLink(stringResource(R.string.clear_cache), settings = true, accent = true, chevron = false, open = model::clearImageCache)
    }
  }
}

@Composable
private fun Diagnostics(model: AppViewModel) {
  SettingsBody {
    AccountGroup(settings = true) {
      Text(stringResource(R.string.diagnostics_hint), Modifier.padding(12.dp), style = MaterialTheme.typography.bodyMedium,
        color = LocalPilotColors.current.metadata)
      AccountDivider()
      AccountLink(stringResource(R.string.export_diagnostics), settings = true, accent = true, chevron = false, open = model::exportDiagnostics)
    }
    SettingsSection(stringResource(R.string.about)) {
      Text(stringResource(R.string.font_attribution), Modifier.padding(12.dp),
        style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
    }
  }
}

@Composable
internal fun SettingToggle(title: String, checked: Boolean, hint: String? = null, change: (Boolean) -> Unit) {
  Row(
    Modifier.fillMaxWidth().toggleable(checked, role = Role.Switch, onValueChange = change)
      .heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
  ) {
    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
      Text(title, style = MaterialTheme.typography.bodyMedium, color = LocalPilotColors.current.body)
      if (hint != null) Text(hint, style = MaterialTheme.typography.bodySmall, color = LocalPilotColors.current.metadata)
    }
    Switch(checked, onCheckedChange = null, colors = SwitchDefaults.colors(
      checkedThumbColor = MaterialTheme.colorScheme.onPrimary,
      checkedTrackColor = LocalPilotColors.current.action,
      uncheckedTrackColor = LocalPilotColors.current.switchOff,
      uncheckedBorderColor = LocalPilotColors.current.switchOff,
      uncheckedThumbColor = MaterialTheme.colorScheme.onPrimary,
    ))
  }
}

@Composable
private fun <T> ChoiceSetting(title: String, choices: List<T>, selected: T, label: @Composable (T) -> String, select: (T) -> Unit) {
  SettingsSection(title) {
    Column(Modifier.selectableGroup()) {
      choices.forEachIndexed { index, choice ->
        if (index > 0) AccountDivider()
        Row(
          Modifier.fillMaxWidth().selectable(selected == choice, role = Role.RadioButton, onClick = { select(choice) })
            .heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 8.dp),
          horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically,
        ) {
          RadioButton(selected == choice, onClick = null)
          Text(label(choice), style = MaterialTheme.typography.bodyMedium)
        }
      }
    }
  }
}
